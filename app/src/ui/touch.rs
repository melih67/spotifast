//! Fingers: lists that glide on after a flick and bounce at their ends, rows that go sideways, swipes,
//! and sheets that follow the finger.
//!
//! egui knows one kind of dragging, which belongs to the widget that was pressed. A finger's intention
//! only shows once it moves: along a row, along the page, or a sheet away. So this follows the pointer
//! itself and gives the movement to the first view in its direction that asks for it.

use std::hash::Hash;

use eframe::egui::{
    self, Color32, Context, Event, Id, Order, PointerButton, Pos2, RawInput, Rect, ScrollArea, Ui, Vec2,
    scroll_area::{ScrollBarVisibility, State},
};

use super::phone;
use super::widgets::{rounding, spinner};

/// Movement after which it is clear where a finger goes
const DECIDED: f32 = 9.0;
/// Seconds of movement that make up the speed of a flick
const FLICK: f64 = 0.09;
/// How long a flick glides, the same as on iPhones
const GLIDE: f32 = 0.4995;
/// Stiffness of the bounce
const SPRING: f32 = 13.0;
/// How far to pull a list down to load it anew
const PULL: f32 = 74.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Axis {
    X,
    Y,
}

impl Axis {
    fn of(self, v: Vec2) -> f32 {
        if self == Axis::X { v.x } else { v.y }
    }
}

#[derive(Clone, Default)]
struct Finger {
    /// On the glass, or lifted in this frame
    down: bool,
    up: bool,
    origin: Pos2,
    at: Pos2,
    /// Since the last frame
    moved: Vec2,
    velocity: Vec2,
    axis: Option<Axis>,
    owner: Option<Id>,
    trail: Vec<(f64, Pos2)>,
    /// It stopped a gliding list, so it does not press what is under it
    caught: bool,
    /// Something glides
    gliding: bool,
    /// Another view lies over the one being drawn
    covered: bool,
}

impl Finger {
    fn press(&mut self, at: Pos2, time: f64) {
        *self = Self { down: true, origin: at, at, trail: vec![(time, at)], caught: self.gliding, ..Self::default() };
    }

    fn move_to(&mut self, at: Pos2, time: f64) {
        self.moved += at - self.at;
        self.at = at;
        self.trail.retain(|(t, _)| time - t < FLICK);
        self.trail.push((time, at));
        let way = at - self.origin;
        if self.axis.is_none() && way.length() > DECIDED {
            self.axis = Some(if way.x.abs() > way.y.abs() { Axis::X } else { Axis::Y });
        }
    }

    fn lift(&mut self, time: f64) {
        self.up = true;
        self.down = false;
        // A finger that rested before it was lifted does not flick.
        self.trail.retain(|(t, _)| time - t < FLICK);
        self.velocity = match (self.trail.first(), self.trail.last()) {
            (Some((from, a)), Some((to, b))) if to > from => (*b - *a) / ((time - from) as f32).max(0.012),
            _ => Vec2::ZERO,
        };
    }
}

fn finger() -> Id {
    Id::new("finger")
}

fn with<R>(ctx: &Context, f: impl FnOnce(&mut Finger) -> R) -> R {
    ctx.data_mut(|d| f(d.get_temp_mut_or_default::<Finger>(finger())))
}

/// Follow the pointer. Called with the input of every frame before egui sees it.
pub fn input(ctx: &Context, input: &mut RawInput) {
    let time = input.time.unwrap_or_else(|| ctx.input(|i| i.time));
    with(ctx, |f| {
        f.moved = Vec2::ZERO;
        if std::mem::take(&mut f.up) {
            *f = Finger { gliding: f.gliding, ..Finger::default() };
        }
        input.events.retain(|e| match e {
            Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, .. } => {
                f.press(*pos, time);
                !f.caught
            }
            Event::PointerButton { button: PointerButton::Primary, pressed: false, .. } if f.down => {
                f.lift(time);
                !f.caught
            }
            Event::PointerMoved(at) if f.down => {
                f.move_to(*at, time);
                true
            }
            Event::PointerGone if f.down => {
                f.lift(time);
                f.velocity = Vec2::ZERO;
                true
            }
            _ => true,
        });
        // Whatever still glides says so again while it is drawn.
        f.gliding = false;
    });
}

/// Views drawn from now on are under another one, which gets the fingers.
pub fn cover(ctx: &Context, covered: bool) {
    with(ctx, |f| f.covered = covered);
}

/// Whether there are fingers at all.
pub fn enabled() -> bool {
    phone::touch()
}

/// Whether a finger rests on the glass.
pub fn is_down(ctx: &Context) -> bool {
    with(ctx, |f| f.down)
}

#[derive(Clone, Copy, Debug)]
pub struct Drag {
    /// Along the axis since the last frame, and since the finger came down
    pub moved: f32,
    pub total: f32,
    /// Points per second when it is lifted
    pub speed: f32,
    pub up: bool,
}

/// The finger's movement along `axis`, if it began in `rect` and no other view has it.
pub fn drag(ui: &Ui, id: Id, rect: Rect, axis: Axis) -> Option<Drag> {
    drag_if(ui, id, rect, axis, |_| true)
}

/// The same for views that only want some movements; `wants` gets the distance so far.
pub fn drag_if(ui: &Ui, id: Id, rect: Rect, axis: Axis, wants: impl FnOnce(f32) -> bool) -> Option<Drag> {
    if !phone::touch() {
        return None;
    }
    let ctx = ui.ctx();
    let f = with(ctx, |f| (f.down || f.up).then(|| f.clone()))?;
    if f.axis != Some(axis) {
        return None;
    }
    let total = axis.of(f.at - f.origin);
    if f.owner != Some(id) {
        let mine = f.owner.is_none()
            && !f.covered
            && rect.intersect(ui.clip_rect()).contains(f.origin)
            && ctx.dragged_id().is_none()
            && ctx.layer_id_at(f.origin).is_none_or(|l| l == ui.layer_id() || l.order == Order::Background)
            && wants(total);
        if !mine {
            return None;
        }
        with(ctx, |f| f.owner = Some(id));
    }
    Some(Drag { moved: axis.of(f.moved), total, speed: axis.of(f.velocity), up: f.up })
}

fn step(ctx: &Context) -> f32 {
    ctx.input(|i| i.stable_dt).min(0.05)
}

/// A position on its way to a goal without overshooting, keeping its speed.
fn spring(at: f32, speed: f32, goal: f32, stiffness: f32, dt: f32) -> (f32, f32) {
    let a = at - goal;
    let b = speed + stiffness * a;
    let e = (-stiffness * dt).exp();
    (goal + (a + b * dt) * e, (speed - stiffness * b * dt) * e)
}

// ───────────── lists ─────────────

#[derive(Clone, Copy, Debug, Default)]
struct Motion {
    /// Points per second
    speed: f32,
    /// How far it is pulled beyond its end: negative before the start
    over: f32,
    /// Largest offset and visible length
    end: f32,
    view: f32,
    /// When it last moved, for the bar at its side
    moved: f64,
}

impl Motion {
    fn place(&mut self, at: f32) -> f32 {
        let offset = at.clamp(0.0, self.end);
        self.over = at - offset;
        offset
    }

    fn drag(&mut self, offset: f32, by: f32) -> f32 {
        self.speed = 0.0;
        // Beyond the end it follows less and less.
        let outwards = self.over != 0.0 && self.over.signum() == by.signum();
        let by = if outwards { by * 0.55 * (1.0 - self.over.abs() / self.view.max(1.0)).max(0.08) } else { by };
        self.place(offset + self.over + by)
    }

    fn glide(&mut self, offset: f32, dt: f32) -> f32 {
        if self.over != 0.0 {
            let before = self.over;
            (self.over, self.speed) = spring(self.over, self.speed, 0.0, SPRING, dt);
            if self.over.signum() != before.signum() || (self.over.abs() < 0.3 && self.speed.abs() < 12.0) {
                (self.over, self.speed) = (0.0, 0.0);
            }
            return offset;
        }
        let kept = (-dt / GLIDE).exp();
        let at = offset + self.speed * GLIDE * (1.0 - kept);
        self.speed = if self.speed.abs() < 7.0 { 0.0 } else { self.speed * kept };
        let offset = self.place(at);
        if self.over != 0.0 {
            // A fast list must not fly off the screen.
            self.speed = self.speed.clamp(-1800.0, 1800.0);
        }
        offset
    }

    fn rests(&self) -> bool {
        self.speed == 0.0 && self.over == 0.0
    }
}

pub struct Scroll {
    salt: Id,
    axis: Axis,
    refresh: Option<bool>,
    in_sheet: bool,
}

pub struct Scrolled {
    pub offset: f32,
    /// Pulled down far enough and let go
    pub refresh: bool,
}

/// A list that takes all the space there is.
pub fn scroll(salt: impl Hash) -> Scroll {
    Scroll { salt: Id::new(salt), axis: Axis::Y, refresh: None, in_sheet: false }
}

/// A row that goes sideways.
pub fn row(salt: impl Hash) -> Scroll {
    Scroll { salt: Id::new(salt), axis: Axis::X, refresh: None, in_sheet: false }
}

impl Scroll {
    /// Pulling it down loads it anew; `busy` while that happens.
    pub fn refresh(mut self, busy: bool) -> Self {
        self.refresh = Some(busy);
        self
    }

    /// From its beginning, pulling it down moves the sheet it is in instead.
    pub fn in_sheet(mut self) -> Self {
        self.in_sheet = true;
        self
    }

    pub fn show(self, ui: &mut Ui, add: impl FnOnce(&mut Ui)) -> Scrolled {
        self.show_viewport(ui, |ui, _| add(ui))
    }

    pub fn show_viewport(self, ui: &mut Ui, add: impl FnOnce(&mut Ui, Rect)) -> Scrolled {
        let touch = phone::touch();
        let d = if self.axis == Axis::X { 0 } else { 1 };
        let area = if d == 0 { ScrollArea::horizontal() } else { ScrollArea::vertical() };
        let mut area = area.id_salt(self.salt).auto_shrink([false, false]).drag_to_scroll(false);
        if touch {
            area = area.scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden);
        }
        // The same ID as `ScrollArea` makes of the salt.
        let id = ui.make_persistent_id(Id::new(self.salt));
        let ctx = ui.ctx().clone();
        let rect = ui.available_rect_before_wrap();
        let mut m = ctx.data(|d| d.get_temp::<Motion>(id)).unwrap_or_default();
        let mut refresh = false;
        if touch {
            let mut state = State::load(&ctx, id).unwrap_or_default();
            let now = ctx.input(|i| i.time);
            let begins = self.in_sheet && state.offset[d] <= 0.5;
            let held = drag_if(ui, id, rect, self.axis, |total| !begins || total < 0.0);
            let pressed = with(&ctx, |f| f.down && f.owner.is_none() && f.caught && rect.contains(f.origin));
            if let Some(f) = held {
                state.offset[d] = m.drag(state.offset[d], -f.moved);
                m.moved = now;
                if f.up {
                    refresh = m.over < -PULL && self.refresh == Some(false);
                    m.speed = -f.speed;
                    ctx.request_repaint();
                }
            } else if pressed {
                m.speed = 0.0;
            }
            if held.is_none_or(|f| f.up) && !m.rests() {
                state.offset[d] = m.glide(state.offset[d], step(&ctx));
                m.moved = now;
                if m.speed.abs() > 40.0 && m.over == 0.0 {
                    with(&ctx, |f| f.gliding = true);
                }
                ctx.request_repaint();
            }
            if held.is_some() || !m.rests() || m.over != 0.0 {
                // Beyond the ends on purpose: egui moves the content there and then corrects the offset.
                state.offset[d] += m.over;
                state.store(&ctx, id);
            }
        }
        if let Some(busy) = self.refresh.filter(|_| touch) {
            let pulled = (-m.over / PULL).clamp(0.0, 1.0);
            let k = ctx.animate_bool_with_time(id.with("busy"), busy, 0.2).max(pulled);
            if k > 0.05 {
                let color = ui.visuals().text_color().gamma_multiply(k * if pulled >= 1.0 { 1.0 } else { 0.55 });
                let at = Pos2::new(rect.center().x, rect.top() + 26.0 * k);
                // Above the content, which is drawn next.
                let p = ctx.layer_painter(egui::LayerId::new(Order::Middle, id.with("pull"))).with_clip_rect(rect);
                spinner(&p, at, 10.0, color);
            }
        }
        let out = area.show_viewport(ui, add);
        debug_assert_eq!(out.id, id);
        m.end = (out.content_size[d] - out.inner_rect.size()[d]).max(0.0);
        m.view = out.inner_rect.size()[d];
        let offset = out.state.offset[d];
        if touch && d == 1 && m.end > 0.0 {
            bar(ui, out.inner_rect, offset, &m);
        }
        ctx.data_mut(|d| d.insert_temp(id, m));
        Scrolled { offset, refresh }
    }
}

/// The thin bar that shows where in the list one is, while it moves.
fn bar(ui: &Ui, rect: Rect, offset: f32, m: &Motion) {
    let ctx = ui.ctx();
    let idle = (ctx.input(|i| i.time) - m.moved) as f32;
    let alpha = 1.0 - ((idle - 0.7) / 0.3).clamp(0.0, 1.0);
    if m.moved == 0.0 || alpha <= 0.0 {
        return;
    }
    if idle > 0.0 {
        let wait = if idle < 0.7 { 0.7 - idle } else { 0.0 };
        ctx.request_repaint_after(std::time::Duration::from_secs_f32(wait));
    }
    let track = rect.height() - 8.0;
    let length = (track * m.view / (m.view + m.end)).max(34.0);
    // It is squeezed when the list is pulled beyond its end.
    let length = (length - m.over.abs()).max(8.0);
    let at = (offset / m.end).clamp(0.0, 1.0) * (track - length);
    let r = Rect::from_min_size(Pos2::new(rect.right() - 5.0, rect.top() + 4.0 + at), Vec2::new(3.0, length));
    let color: Color32 = ui.visuals().text_color().gamma_multiply(0.45 * alpha);
    ui.painter().rect_filled(r, rounding(1.5), color);
}

// ───────────── sheets ─────────────

/// Something that slides in from the edge of the screen and can be dragged away again.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sheet {
    /// 0 while closed, 1 when open
    pub at: f32,
    speed: f32,
    held: bool,
}

impl Sheet {
    /// Move towards being `open` or not. Returns how open it is.
    pub fn step(&mut self, ctx: &Context, open: bool) -> f32 {
        if !std::mem::take(&mut self.held) {
            let goal = open as u8 as f32;
            if self.at != goal || self.speed != 0.0 {
                (self.at, self.speed) = spring(self.at, self.speed, goal, 21.0, step(ctx));
                if (self.at - goal).abs() < 0.0008 && self.speed.abs() < 0.05 {
                    (self.at, self.speed) = (goal, 0.0);
                }
                self.at = self.at.clamp(0.0, 1.0);
                ctx.request_repaint();
            }
        }
        self.at
    }

    /// Follow a finger that moves over `length` to open or close it completely. Positive movements
    /// open it. Once the finger is lifted, tells whether it should now be open.
    pub fn follow(&mut self, drag: Drag, length: f32) -> Option<bool> {
        self.at = (self.at + drag.moved / length).clamp(0.0, 1.0);
        self.held = true;
        self.speed = 0.0;
        drag.up.then(|| {
            self.speed = (drag.speed / length).clamp(-8.0, 8.0);
            match drag.speed {
                s if s > 350.0 => true,
                s if s < -350.0 => false,
                // A fifth of the way shows what is meant.
                _ if drag.total < 0.0 => self.at > 0.8,
                _ => self.at > 0.2,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn motion() -> Motion {
        Motion { end: 5000.0, view: 800.0, ..Default::default() }
    }

    #[test]
    fn a_flick_glides_the_same_way_at_any_frame_rate() {
        let run = |rate: f32| {
            let mut m = Motion { speed: 2400.0, ..motion() };
            let (mut offset, mut frames) = (100.0, 0);
            while !m.rests() {
                offset = m.glide(offset, 1.0 / rate);
                frames += 1;
                assert!(frames < 10_000);
            }
            (offset, frames as f32 / rate)
        };
        let ((a, long), (b, _)) = (run(120.0), run(60.0));
        assert!((a - b).abs() < 6.0, "{a} and {b}");
        // About a thousand points, over almost three seconds.
        assert!(a > 1200.0 && a < 1320.0, "{a}");
        assert!(long > 2.0 && long < 3.5, "{long}");
    }

    #[test]
    fn it_bounces_at_the_end_and_comes_back() {
        let mut m = Motion { speed: 4000.0, ..motion() };
        let (mut offset, mut furthest) = (4900.0, 0.0f32);
        for _ in 0..600 {
            offset = m.glide(offset, 1.0 / 120.0);
            furthest = furthest.max(m.over);
        }
        assert_eq!(offset, 5000.0);
        assert!(m.rests());
        assert!(furthest > 15.0 && furthest < 120.0, "{furthest}");
    }

    #[test]
    fn pulling_beyond_the_start_gets_harder() {
        let mut m = motion();
        let mut offset = 10.0;
        for _ in 0..30 {
            offset = m.drag(offset, -10.0);
        }
        assert_eq!(offset, 0.0);
        assert!(m.over < -80.0 && m.over > -200.0, "{}", m.over);
        // And it follows back at once.
        let over = m.over;
        m.drag(offset, 10.0);
        assert!((m.over - over - 10.0).abs() < 0.01);
    }

    #[test]
    fn only_a_moving_finger_flicks() {
        let at = |y: f32| Pos2::new(50.0, y);
        let mut f = Finger::default();
        f.press(at(500.0), 0.0);
        for i in 1..=10 {
            f.move_to(at(500.0 - 12.0 * i as f32), i as f64 / 120.0);
        }
        assert_eq!(f.axis, Some(Axis::Y));
        let mut rested = f.clone();
        f.lift(11.0 / 120.0);
        assert!(f.velocity.y < -1000.0 && f.velocity.y > -1600.0, "{:?}", f.velocity);
        rested.lift(0.5);
        assert_eq!(rested.velocity, Vec2::ZERO);
    }

    #[test]
    fn sheets_close_by_distance_or_by_speed() {
        let open = Sheet { at: 1.0, ..Default::default() };
        let let_go = |total: f32, speed: f32| {
            let mut s = open;
            s.follow(Drag { moved: total, total, speed, up: true }, 800.0)
        };
        assert_eq!(let_go(-100.0, 0.0), Some(true));
        assert_eq!(let_go(-240.0, 0.0), Some(false));
        assert_eq!(let_go(-60.0, -900.0), Some(false));
        assert_eq!(let_go(-400.0, 900.0), Some(true));
    }
}

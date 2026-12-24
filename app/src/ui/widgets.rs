//! Painted building blocks shared by every view. All of them take explicit rectangles, report
//! themselves to assistive technology, and get their colours from the theme.

use std::hash::Hash;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontSelection, Id, Mesh, Painter, Pos2, Rect, Response, Sense,
    Shape, Stroke, StrokeKind, TextEdit, Ui, Vec2, WidgetInfo, WidgetType,
    epaint::{RectShape, Shadow},
};
use egui_phosphor::regular as icon;

use super::text::{self, Weight, line};
use crate::images;
use crate::theme::{Theme, mix};

pub fn rounding(r: f32) -> CornerRadius {
    CornerRadius::same(r.round() as u8)
}

pub fn fade(c: Color32, alpha: f32) -> Color32 {
    c.gamma_multiply(alpha.clamp(0.0, 1.0))
}

/// Smoothed 0..1 hover amount.
pub fn hover_t(ui: &Ui, resp: &Response) -> f32 {
    ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered() || resp.has_focus(), 0.1)
}

pub fn labelled(resp: Response, kind: WidgetType, label: &str) -> Response {
    resp.widget_info(|| WidgetInfo::labeled(kind, true, label));
    resp
}

/// An invisible clickable area with a pointer cursor and an accessible name.
pub fn hit(ui: &Ui, rect: Rect, id: impl Hash, label: &str) -> Response {
    let resp = ui.interact(rect, ui.id().with(id), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    keep_in_view(ui, &resp);
    labelled(resp, WidgetType::Button, label)
}

/// Scroll along when a TV remote moves on, far enough that the next thing below exists too.
pub fn keep_in_view(ui: &Ui, resp: &Response) {
    if !crate::os::is_tv() || !resp.has_focus() {
        return;
    }
    // `gained_focus` misses changes made with the arrows.
    let seen = Id::new("tv_seen");
    if ui.data(|d| d.get_temp(seen)) != Some(resp.id) {
        ui.data_mut(|d| d.insert_temp(seen, resp.id));
        let r = resp.rect;
        let view = Rect::from_min_max(r.min - Vec2::new(0.0, 110.0), r.max + Vec2::new(0.0, 200.0));
        ui.scroll_to_rect(view, None);
    }
}

pub fn glyph(p: &Painter, center: Pos2, icon: &str, size: f32, color: Color32, fill: bool) {
    p.text(center, Align2::CENTER_CENTER, icon, text::icon_font(size, fill), color);
}

#[derive(Clone, Copy)]
pub struct IconButton<'a> {
    pub icon: &'a str,
    pub label: &'a str,
    pub size: f32,
    pub color: Color32,
    pub fill: bool,
    pub enabled: bool,
}

impl<'a> IconButton<'a> {
    pub fn new(icon: &'a str, label: &'a str, color: Color32) -> Self {
        Self { icon, label, size: 20.0, color, fill: false, enabled: true }
    }

    pub fn size(mut self, s: f32) -> Self {
        self.size = s;
        self
    }

    /// Accent-coloured and filled when `on`.
    pub fn on(mut self, on: bool, accent: Color32) -> Self {
        if on {
            self.color = accent;
            self.fill = true;
        }
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn show(self, ui: &Ui, center: Pos2, id: impl Hash, t: &Theme) -> Response {
        let rect = Rect::from_center_size(center, Vec2::splat(self.size + 14.0));
        if !self.enabled {
            glyph(ui.painter(), center, self.icon, self.size, fade(t.faint, 0.6), self.fill);
            return ui.interact(rect, ui.id().with(id), Sense::hover());
        }
        let resp = hit(ui, rect, id, self.label);
        let h = hover_t(ui, &resp);
        if h > 0.0 {
            ui.painter().circle_filled(center, rect.width() * 0.5, fade(t.text, 0.08 * h));
        }
        let color = if self.fill && self.color == t.accent { self.color } else { mix(self.color, t.text, h) };
        let size = if resp.is_pointer_button_down_on() { self.size * 0.93 } else { self.size };
        glyph(ui.painter(), center, self.icon, size, color, self.fill);
        tooltip(resp, self.label, t)
    }
}

pub fn tooltip(resp: Response, label: &str, t: &Theme) -> Response {
    let t = *t;
    let label = label.to_string();
    resp.on_hover_ui(move |ui| {
        let l = line(&label, 12.0, Weight::Medium, t.text);
        let w = l.width(ui.painter());
        let (r, _) = ui.allocate_exact_size(Vec2::new(w, 14.0), Sense::hover());
        l.left(ui.painter(), r.left_center());
    })
}

/// The round accent-coloured play/pause button.
pub fn play_button(ui: &Ui, center: Pos2, diameter: f32, playing: bool, id: impl Hash, colors: (Color32, Color32)) -> Response {
    let rect = Rect::from_center_size(center, Vec2::splat(diameter));
    let resp = hit(ui, rect, id, if playing { "Pause" } else { "Play" });
    let h = hover_t(ui, &resp);
    let scale = if resp.is_pointer_button_down_on() { 0.96 } else { 1.0 + 0.04 * h };
    let p = ui.painter();
    p.circle_filled(center, diameter * 0.5 * scale, mix(colors.0, Color32::WHITE, 0.1 * h));
    glyph(p, center, if playing { icon::PAUSE } else { icon::PLAY }, diameter * 0.44, colors.1, true);
    resp
}

pub fn button(ui: &Ui, right_center: Pos2, label: &str, primary: bool, t: &Theme) -> Response {
    let l = line(label, 13.0, Weight::Semi, if primary { t.on_accent } else { t.text });
    let w = l.width(ui.painter()) + 32.0;
    let rect = Rect::from_min_size(Pos2::new(right_center.x - w, right_center.y - 17.0), Vec2::new(w, 34.0));
    let resp = hit(ui, rect, ("button", label), label);
    let h = hover_t(ui, &resp);
    let bg = if primary { mix(t.accent, Color32::WHITE, 0.12 * h) } else { mix(t.hover, t.text, 0.08 * h) };
    ui.painter().rect_filled(rect, rounding(17.0), bg);
    l.center(ui.painter(), rect.center());
    resp
}

/// A selectable pill. Returns the response and the right edge.
pub fn chip(ui: &Ui, left_center: Pos2, label: &str, selected: bool, t: &Theme) -> Response {
    let l = line(label, 12.5, Weight::Medium, if selected { t.base } else { t.text });
    let w = l.width(ui.painter()) + 24.0;
    let rect = Rect::from_min_size(Pos2::new(left_center.x, left_center.y - 15.0), Vec2::new(w, 30.0));
    let resp = hit(ui, rect, ("chip", label), label);
    let h = hover_t(ui, &resp);
    let bg = if selected { t.text } else { mix(t.raised, t.hover, h) };
    ui.painter().rect_filled(rect, rounding(15.0), bg);
    l.center(ui.painter(), rect.center());
    resp
}

/// Lay out chips in a row; returns the clicked index.
pub fn chips(ui: &Ui, left_center: Pos2, labels: &[&str], selected: usize, t: &Theme) -> Option<usize> {
    let mut x = left_center.x;
    let mut clicked = None;
    for (i, label) in labels.iter().enumerate() {
        let r = chip(ui, Pos2::new(x, left_center.y), label, i == selected, t);
        if r.clicked() {
            clicked = Some(i);
        }
        x = r.rect.right() + 8.0;
    }
    clicked
}

pub fn segmented(ui: &Ui, right_center: Pos2, labels: &[&str], selected: usize, id: &str, t: &Theme) -> Option<usize> {
    let widths: Vec<f32> =
        labels.iter().map(|l| line(l, 12.5, Weight::Medium, t.text).width(ui.painter()) + 24.0).collect();
    let total: f32 = widths.iter().sum::<f32>() + 6.0;
    let rect = Rect::from_min_size(Pos2::new(right_center.x - total, right_center.y - 17.0), Vec2::new(total, 34.0));
    ui.painter().rect_filled(rect, rounding(9.0), t.hover);
    let mut x = rect.left() + 3.0;
    let mut clicked = None;
    for (i, label) in labels.iter().enumerate() {
        let r = Rect::from_min_size(Pos2::new(x, rect.top() + 3.0), Vec2::new(widths[i], 28.0));
        let resp = hit(ui, r, (id, i), label);
        if i == selected {
            ui.painter().rect_filled(r, rounding(7.0), if t.dark { mix(t.hover, t.text, 0.14) } else { t.surface });
        }
        let c = if i == selected { t.text } else { mix(t.sub, t.text, hover_t(ui, &resp)) };
        line(label, 12.5, Weight::Medium, c).center(ui.painter(), r.center());
        if resp.clicked() && i != selected {
            clicked = Some(i);
        }
        x += widths[i];
    }
    clicked
}

pub fn toggle(ui: &Ui, right_center: Pos2, on: bool, label: &str, t: &Theme) -> bool {
    let rect = Rect::from_min_size(Pos2::new(right_center.x - 42.0, right_center.y - 12.0), Vec2::new(42.0, 24.0));
    let resp = ui.interact(rect, ui.id().with(("toggle", label)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, label));
    let k = ui.ctx().animate_bool_with_time(resp.id.with("on"), on, 0.14);
    let p = ui.painter();
    p.rect_filled(rect, rounding(12.0), mix(mix(t.line, t.text, 0.18), t.accent, k));
    let x = egui::lerp(rect.left() + 12.0..=rect.right() - 12.0, k);
    p.circle_filled(Pos2::new(x, rect.center().y), 9.0, if on { t.on_accent } else { Color32::WHITE });
    resp.clicked()
}

pub struct SliderOut {
    pub resp: Response,
    /// New value while dragging or on click
    pub value: Option<f32>,
}

/// A thin horizontal slider for values in 0..1.
pub fn slider(ui: &Ui, rect: Rect, id: impl Hash, value: f32, label: &str, t: &Theme) -> SliderOut {
    let area = rect.expand2(Vec2::new(4.0, 0.0));
    let resp =
        ui.interact(area, ui.id().with(id), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| WidgetInfo::slider(true, value as f64, label));
    let dragging = resp.dragged() || resp.is_pointer_button_down_on();
    let new = resp
        .interact_pointer_pos()
        .filter(|_| dragging || resp.clicked() || resp.drag_stopped())
        .map(|pos| ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0));
    let shown = new.unwrap_or(value).clamp(0.0, 1.0);
    let h = ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered() || dragging, 0.1);
    let (y, half) = (rect.center().y, 2.0 + 0.5 * h);
    let bar = Rect::from_min_max(Pos2::new(rect.left(), y - half), Pos2::new(rect.right(), y + half));
    let p = ui.painter();
    p.rect_filled(bar, rounding(3.0), mix(t.line, t.text, 0.12));
    let x = rect.left() + rect.width() * shown;
    if shown > 0.0 {
        let filled = Rect::from_min_max(bar.min, Pos2::new(x.max(bar.left() + half * 2.0), bar.bottom()));
        p.rect_filled(filled, rounding(3.0), mix(t.text, t.accent, h));
    }
    if h > 0.0 {
        p.circle_filled(Pos2::new(x, y), 6.0 * h, t.text);
    }
    SliderOut { resp, value: new }
}

pub struct Field<'a> {
    pub icon: &'a str,
    pub hint: &'a str,
    pub size: f32,
    pub bg: Color32,
}

/// A single-line text field with a leading icon and a clear button.
/// Where the id of the last edited text field is kept.
pub fn editing() -> Id {
    Id::new("editing")
}

pub fn text_field(ui: &mut Ui, rect: Rect, id: Id, value: &mut String, f: Field, t: &Theme) -> Response {
    let focused = ui.memory(|m| m.has_focus(id));
    if focused {
        ui.data_mut(|d| d.insert_temp(editing(), id));
    }
    let hovered = ui.rect_contains_pointer(rect);
    let r = rounding((rect.height() * 0.5).min(20.0));
    ui.painter().rect_filled(rect, r, mix(f.bg, t.text, if hovered || focused { 0.04 } else { 0.0 }));
    if focused {
        ui.painter().rect_stroke(rect, r, Stroke::new(1.5_f32, fade(t.text, 0.75)), StrokeKind::Inside);
    }
    let mut left = rect.left() + 14.0;
    if !f.icon.is_empty() {
        let c = if focused { t.text } else { t.sub };
        glyph(ui.painter(), Pos2::new(rect.left() + 20.0, rect.center().y), f.icon, f.size + 3.0, c, false);
        left = rect.left() + 38.0;
    }
    let clear = !value.is_empty();
    let right = rect.right() - if clear { 34.0 } else { 14.0 };
    let h = f.size * 1.5;
    let inner = Rect::from_min_max(Pos2::new(left, rect.center().y - h * 0.5), Pos2::new(right, rect.center().y + h * 0.5));
    // Clicking the padding focuses the field too.
    if ui.interact(rect, id.with("frame"), Sense::CLICK).on_hover_cursor(CursorIcon::Text).clicked() {
        ui.memory_mut(|m| m.request_focus(id));
    }
    let edit = TextEdit::singleline(value)
        .id(id)
        .frame(false)
        .margin(egui::Margin::ZERO)
        .hint_text(egui::RichText::new(f.hint).color(t.sub))
        .font(FontSelection::FontId(text::font(f.size, Weight::Regular)))
        .text_color(t.text)
        .vertical_align(egui::Align::Center)
        .desired_width(inner.width());
    // A child, because `Ui::put` would move the parent's layout cursor.
    let mut resp = ui.new_child(egui::UiBuilder::new().max_rect(inner)).put(inner, edit);
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    ui.ctx().accesskit_node_builder(id, |node| node.set_label(f.hint));
    if focused && crate::os::is_tv() {
        // Otherwise a TV remote could not leave the field again: the arrows would only move the cursor.
        let keep = egui::EventFilter { horizontal_arrows: !value.is_empty(), ..Default::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, keep));
    }
    if clear {
        let b = IconButton::new(icon::X, "Clear", t.sub).size(14.0);
        if b.show(ui, Pos2::new(rect.right() - 20.0, rect.center().y), id.with("clear"), t).clicked() {
            value.clear();
            resp.mark_changed();
            ui.memory_mut(|m| m.request_focus(id));
        }
    }
    resp
}

// ───────────── artwork ─────────────

#[derive(Clone, Copy, PartialEq)]
pub enum CoverShape {
    Rounded(f32),
    Circle,
}

/// Artwork with a themed placeholder; `liked` draws the Liked Songs cover instead.
pub fn cover(ui: &Ui, rect: Rect, url: Option<&str>, shape: CoverShape, liked: bool, t: &Theme) {
    let p = ui.painter();
    let r = match shape {
        CoverShape::Rounded(r) => rounding(r),
        CoverShape::Circle => rounding(rect.width() * 0.5),
    };
    if liked {
        // A two-stop gradient would lose the rounded corners, so this one stays flat.
        p.rect_filled(rect, r, t.accent);
        glyph(p, rect.center(), icon::HEART, rect.width() * 0.46, t.on_accent, true);
        return;
    }
    let art = url.filter(|u| !u.is_empty()).and_then(|u| images::get(ui.ctx(), u, rect.width()));
    let opacity = art.as_ref().map(|a| a.opacity(ui.ctx())).unwrap_or(0.0);
    if opacity < 1.0 {
        p.rect_filled(rect, r, mix(t.raised, t.hover, 0.5));
        if url.is_none() {
            let g = if shape == CoverShape::Circle { icon::USER } else { icon::MUSIC_NOTES };
            glyph(p, rect.center(), g, rect.width() * 0.4, t.faint, false);
        }
    }
    if let Some(art) = art {
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let shape = RectShape::filled(rect, r, Color32::from_white_alpha((opacity * 255.0) as u8))
            .with_texture(art.texture.id(), uv);
        p.add(shape);
    }
}

pub fn shadow(p: &Painter, rect: Rect, radius: f32, blur: u8, alpha: u8) {
    let s = Shadow { offset: [0, (blur / 3) as i8], blur, spread: 0, color: Color32::from_black_alpha(alpha) };
    p.add(s.as_shape(rect, rounding(radius)));
}

pub fn gradient_v(p: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(rect.left_top(), top);
    m.colored_vertex(rect.right_top(), top);
    m.colored_vertex(rect.right_bottom(), bottom);
    m.colored_vertex(rect.left_bottom(), bottom);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(Shape::mesh(m));
}

/// A long, eased fade from `top` into the surface colour below it. A plain two-stop gradient
/// shows a visible edge where it ends.
pub fn wash(p: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    const STEPS: usize = 16;
    for i in 0..STEPS {
        let ease = |k: usize| {
            let x = k as f32 / STEPS as f32;
            1.0 - (1.0 - x) * (1.0 - x)
        };
        let y = |k: usize| rect.top() + rect.height() * k as f32 / STEPS as f32;
        let r = Rect::from_min_max(Pos2::new(rect.left(), y(i)), Pos2::new(rect.right(), y(i + 1)));
        gradient_v(p, r, mix(top, bottom, ease(i)), mix(top, bottom, ease(i + 1)));
    }
}

/// Cover the corners of `rect` with `color`, giving already painted content rounded corners.
pub fn round_corners(p: &Painter, rect: Rect, r: f32, color: Color32) {
    const N: usize = 14;
    let corners = [
        (rect.left_top(), Vec2::new(1.0, 1.0)),
        (rect.right_top(), Vec2::new(-1.0, 1.0)),
        (rect.right_bottom(), Vec2::new(-1.0, -1.0)),
        (rect.left_bottom(), Vec2::new(1.0, -1.0)),
    ];
    let feather = 1.0 / p.ctx().pixels_per_point();
    for (corner, dir) in corners {
        let c = corner + dir * r;
        let mut m = Mesh::default();
        m.colored_vertex(corner, color);
        for i in 0..=N {
            let a = std::f32::consts::FRAC_PI_2 * i as f32 / N as f32;
            let n = Vec2::new(-dir.x * a.cos(), -dir.y * a.sin());
            m.colored_vertex(c + n * (r + feather * 0.5), color);
            m.colored_vertex(c + n * (r - feather * 0.5), Color32::TRANSPARENT);
        }
        for i in 0..N as u32 {
            let (a, b) = (1 + i * 2, 3 + i * 2);
            m.add_triangle(0, a, b);
            m.add_triangle(a, a + 1, b);
            m.add_triangle(a + 1, b + 1, b);
        }
        p.add(Shape::mesh(m));
    }
}

/// Three bars that move while music plays.
pub fn equalizer(p: &Painter, center: Pos2, color: Color32, playing: bool) {
    let time = p.ctx().input(|i| i.time) as f32;
    for i in 0..4 {
        let k = i as f32;
        let level = if playing {
            0.35 + 0.65 * ((time * (5.2 + k * 1.3) + k * 1.9).sin() * 0.5 + 0.5)
        } else {
            0.22
        };
        let x = center.x - 7.0 + k * 4.0;
        let h = 13.0 * level;
        let r = Rect::from_min_max(Pos2::new(x, center.y + 6.5 - h), Pos2::new(x + 2.6, center.y + 6.5));
        p.rect_filled(r, rounding(1.0), color);
    }
}

pub fn spinner(p: &Painter, center: Pos2, radius: f32, color: Color32) {
    let time = p.ctx().input(|i| i.time) as f32;
    let points: Vec<Pos2> = (0..=20)
        .map(|i| {
            let a = time * 5.0 + i as f32 / 20.0 * 4.2;
            center + Vec2::new(a.cos(), a.sin()) * radius
        })
        .collect();
    p.add(Shape::line(points, Stroke::new((radius * 0.18).max(1.6), color)));
    p.ctx().request_repaint_after(std::time::Duration::from_millis(16));
}

/// Centred icon, headline and explanation for empty and error states.
pub fn message(ui: &Ui, center: Pos2, icon: &str, title: &str, detail: &str, t: &Theme) {
    let p = ui.painter();
    glyph(p, center - Vec2::new(0.0, 46.0), icon, 40.0, t.faint, false);
    line(title, 18.0, Weight::Semi, t.text).center(p, center);
    line(detail, 13.5, Weight::Regular, t.sub).max((ui.max_rect().width() - 32.0).min(520.0)).center(p, center + Vec2::new(0.0, 26.0));
}

/// A text link: brightens and underlines on hover. Returns the response.
pub fn link(ui: &Ui, left: Pos2, l: text::Line, id: impl Hash, hover: Color32) -> Response {
    let w = l.width(ui.painter());
    let rect = Rect::from_min_size(Pos2::new(left.x, left.y - l.size * 0.7), Vec2::new(w, l.size * 1.4));
    let resp = ui.interact(rect, ui.id().with(id), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    keep_in_view(ui, &resp);
    let resp = labelled(resp, WidgetType::Link, l.text);
    let l = if resp.hovered() { text::Line { color: hover, ..l } } else { l };
    l.left(ui.painter(), left);
    if resp.hovered() {
        let y = left.y + l.size * 0.55;
        ui.painter().hline(rect.x_range(), y, Stroke::new(1.0_f32, hover));
    }
    resp
}

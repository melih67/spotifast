//! The web view that Spotify's player lives in. See `webplayer.rs`. Everything here runs on the main thread,
//! like the UI, and talks to UIKit and WebKit with the argument types from their headers.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{ClassType, DeclaredClass, class, declare_class, msg_send, msg_send_id, mutability, sel};
use objc2_foundation::{CGPoint, CGRect, CGSize, MainThreadMarker, NSString};

use crate::webplayer::{HOME, REPORTER, SIGN_IN, State, heard, set, state};

#[link(name = "WebKit", kind = "framework")]
unsafe extern "C" {}
#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {}

type Object = Retained<NSObject>;

#[derive(Default)]
struct Page {
    web: Option<Object>,
    /// The sheet it is shown in while the user signs in
    sheet: Option<Object>,
}

thread_local! {
    static PAGE: RefCell<Page> = RefCell::default();
    /// When the app itself last loaded the player
    static LOADED: Cell<Option<Instant>> = const { Cell::new(None) };
}

declare_class!(
    struct Watcher;

    // SAFETY: a plain object without state of its own.
    unsafe impl ClassType for Watcher {
        type Super = NSObject;
        type Mutability = mutability::InteriorMutable;
        const NAME: &'static str = "SpotifastWebWatcher";
    }

    impl DeclaredClass for Watcher {}

    unsafe impl Watcher {
        #[method(userContentController:didReceiveScriptMessage:)]
        fn message(&self, _controller: &NSObject, message: &NSObject) {
            // SAFETY: the script only ever posts strings.
            let body: Option<Retained<NSString>> = unsafe { msg_send_id![message, body] };
            if body.is_some_and(|b| heard(&b.to_string())) && shown() {
                close();
            }
            super::wake();
        }

        #[method(webView:decidePolicyForNavigationAction:preferences:decisionHandler:)]
        fn decide(&self, _web: &NSObject, action: &NSObject, wishes: &NSObject, answer: &block2::Block<dyn Fn(isize, *mut NSObject)>) {
            const CANCEL: isize = 0;
            const ALLOW: isize = 1;
            const MOBILE: isize = 1;
            const DESKTOP: isize = 2;
            // SAFETY: getters of WKNavigationAction, NSURLRequest and NSURL.
            let (scheme, host, main) = unsafe {
                let request: Object = msg_send_id![action, request];
                let url: Option<Object> = msg_send_id![&request, URL];
                let text = |s: Option<Retained<NSString>>| s.map(|s| s.to_string()).unwrap_or_default();
                let frame: Option<Object> = msg_send_id![action, targetFrame];
                let main = frame.is_none_or(|f| msg_send![&f, isMainFrame]);
                match url {
                    Some(url) => (text(msg_send_id![&url, scheme]), text(msg_send_id![&url, host]), main),
                    None => Default::default(),
                }
            };
            let mut policy = ALLOW;
            if main {
                let player = host == "open.spotify.com";
                // Only the version for computers and tablets of Spotify's page has the player in it.
                let _: () = unsafe { msg_send![wishes, setPreferredContentMode: if player { DESKTOP } else { MOBILE }] };
                // iOS would hand the way back from signing in to the Spotify app, if there is one.
                let ours = LOADED.get().is_some_and(|t| t.elapsed() < Duration::from_secs(10));
                if player && !ours {
                    policy = CANCEL;
                    load(HOME);
                    close();
                } else if !matches!(scheme.as_str(), "https" | "about") {
                    policy = CANCEL;
                }
            }
            answer.call((policy, wishes as *const NSObject as *mut NSObject));
        }

        // Pages that want a window of their own, like signing in with Google or Apple, get this one.
        #[method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:)]
        fn window(&self, web: &NSObject, _config: &NSObject, action: &NSObject, _features: &NSObject) -> Option<Object> {
            // SAFETY: loads the request of the action that was passed in.
            unsafe {
                let request: Object = msg_send_id![action, request];
                let _: Option<Object> = msg_send_id![web, loadRequest: &*request];
            }
            None
        }

        #[method(webView:didFailProvisionalNavigation:withError:)]
        fn failed(&self, _web: &NSObject, _navigation: Option<&NSObject>, error: &NSObject) {
            const CANCELLED: isize = -999;
            const REPLACED: isize = 102;
            let code: isize = unsafe { msg_send![error, code] };
            if code != CANCELLED && code != REPLACED {
                log::warn!("web player: loading failed ({code})");
                set(State::Failed("Spotify's player could not be loaded. Check your connection".into()));
                super::wake();
            }
        }

        #[method(webViewWebContentProcessDidTerminate:)]
        fn ended(&self, _web: &NSObject) {
            log::warn!("web player: iOS stopped it");
            load(HOME);
        }

        #[method(cancel)]
        fn cancel(&self) {
            close();
        }

        #[method(presentationControllerDidDismiss:)]
        fn dismissed(&self, _controller: &NSObject) {
            PAGE.with_borrow_mut(|p| p.sheet = None);
            hide();
            super::wake();
        }
    }
);

unsafe impl NSObjectProtocol for Watcher {}

fn web() -> Option<Object> {
    PAGE.with_borrow(|p| p.web.clone())
}

fn window() -> Option<Object> {
    // SAFETY: a getter of UIView.
    super::view().and_then(|v| unsafe { msg_send_id![v, window] })
}

fn load(address: &str) {
    let Some(web) = web() else { return };
    if address == HOME {
        LOADED.set(Some(Instant::now()));
        set(State::Loading);
    }
    // SAFETY: addresses come from this app or from Spotify's sign-in and are checked by NSURL.
    unsafe {
        let url: Option<Object> = msg_send_id![class!(NSURL), URLWithString: &*NSString::from_str(address)];
        let Some(url) = url else { return };
        let request: Object = msg_send_id![class!(NSURLRequest), requestWithURL: &*url];
        let _: Option<Object> = msg_send_id![&web, loadRequest: &*request];
    }
}

/// Make the web view, behind everything else in the window. Pages that are in no window stand still.
fn create() -> bool {
    if web().is_some() {
        return true;
    }
    if MainThreadMarker::new().is_none() || window().is_none() {
        return false;
    }
    thread_local! {
        // The web view does not keep it alive.
        static WATCHER: Retained<Watcher> = unsafe { msg_send_id![Watcher::class(), new] };
    }
    // SAFETY: documented initialisers and setters.
    let web = WATCHER.with(|watcher| unsafe {
        let audio: Object = msg_send_id![class!(AVAudioSession), sharedInstance];
        let nothing: *mut *mut NSObject = std::ptr::null_mut();
        // Goes on when the phone is locked or muted by its switch, as music apps do.
        let ok: bool = msg_send![&audio, setCategory: &*NSString::from_str("AVAudioSessionCategoryPlayback"), error: nothing];
        if !ok {
            log::warn!("web player: iOS refused the kind of sound");
        }

        let config: Object = msg_send_id![class!(WKWebViewConfiguration), new];
        let _: () = msg_send![&config, setAllowsInlineMediaPlayback: true];
        // Songs are started from the app's own buttons, not by touching the page.
        let _: () = msg_send![&config, setMediaTypesRequiringUserActionForPlayback: 0usize];
        // What Safari adds; without it pages cannot tell which browser engine this is.
        let device: Object = msg_send_id![class!(UIDevice), currentDevice];
        let ios: Retained<NSString> = msg_send_id![&device, systemVersion];
        let name = NSString::from_str(&format!("Version/{ios} Safari/605.1.15"));
        let _: () = msg_send![&config, setApplicationNameForUserAgent: &*name];
        let controller: Object = msg_send_id![&config, userContentController];
        let script: Object = msg_send_id![
            msg_send_id![class!(WKUserScript), alloc],
            initWithSource: &*NSString::from_str(REPORTER),
            injectionTime: 0isize,
            forMainFrameOnly: true
        ];
        let _: () = msg_send![&controller, addUserScript: &*script];
        let _: () = msg_send![&controller, addScriptMessageHandler: &**watcher, name: &*NSString::from_str("spotifast")];
        let web: Object = msg_send_id![
            msg_send_id![class!(WKWebView), alloc],
            initWithFrame: AWAY,
            configuration: &*config
        ];
        let _: () = msg_send![&web, setNavigationDelegate: &**watcher];
        let _: () = msg_send![&web, setUIDelegate: &**watcher];
        web
    });
    PAGE.with_borrow_mut(|p| p.web = Some(web));
    hide();
    true
}

const AWAY: CGRect = CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 1100.0, height: 800.0 } };

/// Put the page behind the app, where it goes on.
fn hide() {
    let (Some(web), Some(window)) = (web(), window()) else { return };
    // SAFETY: moves a view of ours within our window.
    unsafe {
        let _: () = msg_send![&web, setUserInteractionEnabled: false];
        let _: () = msg_send![&web, setAutoresizingMask: 0usize];
        let _: () = msg_send![&window, insertSubview: &*web, atIndex: 0isize];
        let _: () = msg_send![&web, setFrame: AWAY];
    }
}

/// Start the player, if it is not running.
pub fn open() {
    if create() && matches!(state(), State::Off | State::Failed(_)) {
        load(HOME);
    }
}

pub fn restart() {
    if create() {
        load(HOME);
    }
}

/// Whether the page is on screen.
pub fn shown() -> bool {
    PAGE.with_borrow(|p| p.sheet.is_some())
}

/// Show one of Spotify's pages in a sheet; an empty address means signing in. False if that is impossible.
pub fn show(address: &str) -> bool {
    if shown() || !create() {
        return shown();
    }
    let (Some(web), Some(window)) = (web(), window()) else { return false };
    load(if address.is_empty() { SIGN_IN } else { address });
    // SAFETY: documented UIKit on the main thread.
    let sheet = unsafe {
        let watcher: Option<Object> = msg_send_id![&web, navigationDelegate];
        let root: Option<Object> = msg_send_id![&window, rootViewController];
        let (Some(root), Some(watcher)) = (root, watcher) else { return false };
        let page: Object = msg_send_id![class!(UIViewController), new];
        let view: Object = msg_send_id![&page, view];
        let bounds: CGRect = msg_send![&view, bounds];
        let _: () = msg_send![&web, setFrame: bounds];
        const WIDTH_AND_HEIGHT: usize = 2 | 16;
        let _: () = msg_send![&web, setAutoresizingMask: WIDTH_AND_HEIGHT];
        let _: () = msg_send![&web, setUserInteractionEnabled: true];
        let _: () = msg_send![&view, addSubview: &*web];
        const CANCEL: isize = 1;
        let button: Object = msg_send_id![
            msg_send_id![class!(UIBarButtonItem), alloc],
            initWithBarButtonSystemItem: CANCEL,
            target: &*watcher,
            action: sel!(cancel)
        ];
        let bar: Object = msg_send_id![&page, navigationItem];
        let _: () = msg_send![&bar, setTitle: &*NSString::from_str("Spotify")];
        let _: () = msg_send![&bar, setLeftBarButtonItem: &*button];
        let sheet: Object =
            msg_send_id![msg_send_id![class!(UINavigationController), alloc], initWithRootViewController: &*page];
        // Pulling the sheet down also closes it.
        let presentation: Option<Object> = msg_send_id![&sheet, presentationController];
        if let Some(presentation) = presentation {
            let _: () = msg_send![&presentation, setDelegate: &*watcher];
        }
        let done: *const block2::Block<dyn Fn()> = std::ptr::null();
        let _: () = msg_send![&root, presentViewController: &*sheet, animated: true, completion: done];
        sheet
    };
    PAGE.with_borrow_mut(|p| p.sheet = Some(sheet));
    true
}

/// Take the page off the screen again. It goes on behind the app.
pub fn close() {
    let Some(sheet) = PAGE.with_borrow_mut(|p| p.sheet.take()) else { return };
    let done: *const block2::Block<dyn Fn()> = std::ptr::null();
    // SAFETY: the sheet was presented by `show`.
    let _: () = unsafe { msg_send![&sheet, dismissViewControllerAnimated: true, completion: done] };
    hide();
    super::wake();
}

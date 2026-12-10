//! The web as a device: a page in Chrome, driven over the DevTools Protocol. A flow's `url:`
//! is its app: `launchApp` opens it in a fresh tab (`clearState` first forgets what the site
//! stored), `stopApp` closes the tab.

use crate::chrome::Browser;
use crate::device::{Device, Key, LaunchOptions, Lift, Settled};
use crate::screen::{Element, Rect, ScreenTree};
use std::sync::Arc;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub struct WebDevice {
    browser: Browser,
    /// The tab the flow drives, once it has launched: the newest of the tabs it opened.
    page: Option<Page>,
    /// How the last navigation went (see `Navigation`).
    last_navigation: Option<Navigation>,
    /// The tabs under it, oldest first: the flow comes back to the last when the page closes.
    under: Vec<Page>,
    /// A dialog the page has open (it answers nothing else until it closes).
    dialog: Option<Dialog>,
    /// The last screen read from a page: what shows under a dialog.
    last: Option<ScreenTree>,
    /// The tabs there before, and those virtuoso opened: any other a page opened.
    known: std::collections::HashSet<String>,
    /// Each other-origin frame's context for reading it, by frame id.
    worlds: std::collections::HashMap<String, i64>,
    /// The viewport a setOrientation asked for, for the tabs opened after it too.
    viewport: Option<(i32, i32)>,
    /// The phone every tab emulates (`--emulate`), if any.
    phone: Option<Phone>,
    /// Chrome on an Android device: the adb link it is reached through.
    android: Option<AndroidLink>,
    /// A drag target's swipe goes in batched sends, each followed by a wait for the page to
    /// handle it (see `swipe`); else one event at a time, a frame after each group (Chrome on
    /// an Android device).
    batched_drags: bool,
    /// As the last screen read had it: where the visible part of the page is in the page, and
    /// whether a field being typed into has the focus.
    view: (f64, f64, bool),
    /// A scroll's drag brings the tracker's state and the screen with its wait for the frames:
    /// the settle and the next read take them, while nothing else has been sent to Chrome
    /// since (the round trip it was had in).
    ahead: Option<Ahead>,
    /// A recording running: frames from Chrome's screencast, made a video when it stops.
    recording: Option<Recording>,
    /// The last action typed (a key, text or an erase), and the step after it types too: its
    /// settle waits for the work the typing started, not for quiet (see `settle`).
    typed: bool,
    next_types: bool,
    /// The last action was a tap (a click, or clicks): with a lookup next, its settle waits for
    /// the work the tap started, not for quiet (see `settle`).
    tapped: bool,
    /// A blank tab for the next page to take: the one a Chrome virtuoso launched starts with,
    /// then one opened before the flow's tabs close (see `stop_app`).
    spare: Option<String>,
    /// Chrome was launched by virtuoso (not attached to): its tabs are all the flow's.
    launched: bool,
    /// The flow's tabs open in a browser context of their own (a Chrome virtuoso launched, on a
    /// system `flow_contexts` names).
    contexts: bool,
    /// That context (as Playwright and e2e run a test): made by the first page, kept by a plain
    /// launch, dropped for a new one by a clearState launch; it goes with the browser.
    context: Option<String>,
    /// The permissions the flow set (see `set_permission`).
    granted: Vec<Value>,
    /// A Chrome virtuoso launched (a new profile) that no page has been to yet: no site has
    /// stored anything in it.
    been_nowhere: bool,
    /// The next step starts with a lookup: a settle brings the screen it held still on back.
    next_reads: bool,
    /// The round trip the last screen read handed out was the settle's still screen at: while
    /// nothing has gone to Chrome since, a tap on it needs no read to check it.
    settled_read: Option<u64>,
    /// The last read (`last`): how many waits on Chrome there had been, and when. A look
    /// straight after it, with nothing sent since, is that read (see `screen`).
    read_at: Option<(u64, Instant)>,
    /// A tab the page opened on Firefox, still on the blank document it starts with (its session,
    /// and when it opened): not still until its page has loaded (see `opened_tab_loading`).
    opening: Option<(String, Instant)>,
    /// A Firefox virtuoso launched: where, and whether headless (a stuck one is started afresh).
    firefox: Option<(PathBuf, bool)>,
    /// A wait's last look (`screen_after_change`): the round trip it was, the page's change
    /// count as it was read, and whether the page had changed since the look before.
    watch: Option<(u64, u64, bool)>,
    /// How the last Launch app went, and whether its `launch:` line is still to be printed
    /// (until its settle is seen, the next launch, or the close).
    launch_split: Option<LaunchSplit>,
    launch_untold: bool,
    /// Whether the first input after a navigation waits until the page takes input (see
    /// `confirm_input_delivery`), and whether that is still to be done for the page open.
    confirm_input: bool,
    unconfirmed: bool,
    /// Whether a scroll's drag can leave the page moving (Chrome on a phone kept one flinging
    /// after the drag), so what it found is waited for still first (see `scroll_still`): on a
    /// device, or switched on (`wait_out_scrolls`).
    wait_scrolls: bool,
    /// The page's count of scrolls as the screen was read after a scroll's drag, while that
    /// drag's page is still to be seen still.
    scroll_base: Option<f64>,
    /// A desktop Chrome's settles go as Chrome's on a device do (see `settle_as_on_a_device`).
    as_device: bool,
    /// The text and the id the next step waits to see (see `settle_hint`).
    expects: Option<String>,
    expects_id: Option<String>,
    /// Whether the screen has been read since the last launch: until then the last read is of
    /// the page before, and tells nothing of what this one showed.
    read_since_launch: bool,
}

/// What a scroll's drag brought back with it: as of round trip `at`.
struct Ahead {
    at: u64,
    state: Option<Value>,
    screen: Option<Value>,
    /// The screen a settle held still on (not a scroll's landing): a tap on it needs no check.
    settled: bool,
}

struct Recording {
    path: std::path::PathBuf,
    frames: std::path::PathBuf,
    count: u32,
    started: Instant,
}

/// Whether a Chrome virtuoso launched runs the flow in a browser context of its own, on this
/// system (`std::env::consts::OS`). On Windows, a new profile's first page waited ~730 ms for
/// its cookie store to load from disk (round 4's trace), and a context's store is in memory: a
/// flow ran 763 ms sooner there (12 of 12 paired runs). On Linux the same was slower on every
/// measure (#109), and macOS was not measured: both keep the profile's default context.
pub fn flow_contexts(os: &str) -> bool {
    os == "windows"
}

/// A flow's permission name as the browser's (`None`: the web has no such permission).
pub fn permission_name(name: &str) -> Option<&'static str> {
    Some(match name.to_ascii_lowercase().as_str() {
        "location" | "geolocation" => "geolocation",
        "camera" => "camera",
        "microphone" | "audio" => "microphone",
        "notifications" => "notifications",
        "clipboard" => "clipboard-read",
        "midi" => "midi",
        _ => return None,
    })
}

struct Page {
    target: String,
    session: String,
}

/// A browser dialog: `alert`, `confirm`, `prompt` (or a leave-page check).
struct Dialog {
    kind: String,
    message: String,
    /// A prompt's answer as typed so far.
    typed: String,
}

impl Dialog {
    /// Its buttons, left to right, with whether each accepts it.
    fn buttons(&self) -> Vec<(&'static str, bool)> {
        if self.kind == "alert" { vec![("OK", true)] } else { vec![("Cancel", false), ("OK", true)] }
    }
}

/// Where a dialog's parts are on a `w` x `h` screen: its box, its message, its prompt field,
/// and its buttons in `buttons` order. Drawn as Chrome centres it, near enough to tap.
fn dialog_layout(w: i32, h: i32, buttons: usize) -> (Rect, Rect, Rect, Vec<Rect>) {
    let (bw, bh) = (360.min(w - 16).max(120), 180);
    let (left, top) = ((w - bw) / 2, (h - bh) / 3);
    let boxr = Rect { left, top, right: left + bw, bottom: top + bh };
    let message = Rect { left: left + 16, top: top + 16, right: left + bw - 16, bottom: top + 64 };
    let field = Rect { left: left + 16, top: top + 72, right: left + bw - 16, bottom: top + 108 };
    let buttons = (0..buttons)
        .map(|i| {
            let right = left + bw - 16 - (buttons - 1 - i) as i32 * 96;
            Rect { left: right - 88, top: top + bh - 52, right, bottom: top + bh - 16 }
        })
        .collect();
    (boxr, message, field, buttons)
}

/// How many times a navigation that was aborted (see `navigate`) is tried in all.
const NAVIGATE_TRIES: u32 = 3;

/// How many times a navigation the machine had no socket for (see `navigate_again`) is tried
/// in all, and the wait before its second try (doubled before each try after).
const SOCKET_TRIES: u32 = 5;
const SOCKET_BACKOFF: Duration = Duration::from_millis(100);

/// Whether a navigation Chrome answered with `error` on its `tries`th try goes again, and after
/// how long: an aborted one at once, while it has tries left. One the machine had no socket for
/// (Windows, many pages in, briefly out of socket buffers, ports or handles: a connection's
/// WSAENOBUFS, WSAEADDRINUSE or a resource limit) after a wait that doubles each try, while it
/// has tries left. Any other error (a bad URL, a refused connection) not at all.
fn navigate_again(error: &str, tries: u32) -> Option<Duration> {
    match error {
        "net::ERR_ABORTED" if tries < NAVIGATE_TRIES => Some(Duration::ZERO),
        "net::ERR_NO_BUFFER_SPACE" | "net::ERR_INSUFFICIENT_RESOURCES" | "net::ERR_ADDRESS_IN_USE" if tries < SOCKET_TRIES => Some(SOCKET_BACKOFF * 2u32.pow(tries - 1)),
        _ => None,
    }
}

/// How long a page has to load before `launchApp` gives up on it.
const LOAD_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a Firefox tab has to have a document in it before a navigation there gives up.
const TAB_READY_TIMEOUT: Duration = Duration::from_secs(5);

/// Whether Firefox refused a call on a tab because the tab had no document in it yet. Firefox
/// waits 100 ms for one, then says "DiscardedBrowsingContextError: BrowsingContext does no longer
/// exist" though the tab is there: on a busy machine a new tab's content process can take
/// seconds to start. (A tab really gone is "not found" by its id.)
pub fn tab_not_ready(error: &str) -> bool {
    error.contains("DiscardedBrowsingContextError: BrowsingContext does no longer exist")
}

/// Whether a call on a Firefox tab failed only because the tab was between documents: the one
/// it went to gone before it answered (its frame's actor destroyed), or the next not yet there.
fn between_documents(error: &str) -> bool {
    tab_not_ready(error) || error.contains("destroyed before query")
}

/// `call` made until the tab it is on is ready for it (see `tab_not_ready`), a pause between
/// tries, until `wait` is up: its answer.
pub fn when_tab_ready<T>(wait: Duration, pause: Duration, mut call: impl FnMut() -> Result<T>) -> Result<T> {
    let start = Instant::now();
    loop {
        match call() {
            Err(e) if tab_not_ready(&e.to_string()) => {
                if start.elapsed() >= wait {
                    return Err(e.context(format!("the tab was still not ready after {:?}", start.elapsed())));
                }
                std::thread::sleep(pause);
            }
            r => return r,
        }
    }
}

/// Whether `e`, a launch's failure, says the browser is stuck: a new tab that never had a
/// document in it, a tab whose own browser is gone from under it, or a call never answered.
/// (A stuck Firefox on a Windows runner was met each of these ways.)
pub fn browser_stuck(e: &anyhow::Error) -> bool {
    e.chain().map(|c| c.to_string()).any(|m| tab_not_ready(&m) || m.contains("browser is null") || (m.starts_with("Chrome did not answer ") && m.contains(" within ")))
}

/// `launch(false)`'s answer, or, should the browser be stuck (see `browser_stuck`), once more
/// `launch(true)`'s: the launch again in a browser started afresh. Once at most: stuck again,
/// it says so.
pub fn with_one_restart<T>(mut launch: impl FnMut(bool) -> Result<T>) -> Result<T> {
    match launch(false) {
        Err(e) if browser_stuck(&e) => launch(true).map_err(|e| if browser_stuck(&e) { e.context("the browser was stuck again after a restart: a new tab of its had no document in it either") } else { e }),
        r => r,
    }
}

/// What a launch tells of a stuck browser it restarted. A launch that keeps what the site
/// stored (no clearState) goes on without it: said so, loudly.
pub fn restart_notice(clear_state: bool) -> String {
    let notice = "the browser was stuck: restarted";
    if clear_state {
        notice.to_string()
    } else {
        format!("WARNING: {notice} in a fresh profile, without the cookies and storage the flow's sites had kept (this launch keeps them, no clearState)")
    }
}

/// A Firefox's start, made once more should it be stuck from its start (see `browser_stuck`:
/// seen on Windows runners, its session's subscribe never answered). The stuck one is gone
/// by then: its failed start dropped it, its processes stopped, ahead of the second start.
fn start_firefox<B>(mut start: impl FnMut() -> Result<B>) -> Result<B> {
    with_one_restart(|again| {
        if again {
            eprintln!("the browser was stuck at its start: started afresh");
        }
        start()
    })
}

/// `scheme://host[:port]` of a URL, what a site's storage is kept under.
pub fn origin(url: &str) -> Result<String> {
    let (scheme, rest) = url.split_once("://").ok_or_else(|| anyhow!("not a URL: {url}"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host.is_empty() {
        bail!("not a URL: {url}");
    }
    Ok(format!("{scheme}://{host}"))
}

impl WebDevice {
    /// A Chrome of its own, headless or not.
    pub fn launch(path: &Path, headless: bool) -> Result<WebDevice> {
        WebDevice::on(Browser::launch(path, headless)?, true)
    }

    /// A Firefox of its own, headless or not, driven over WebDriver BiDi.
    pub fn launch_firefox(path: &Path, headless: bool) -> Result<WebDevice> {
        WebDevice::launch_firefox_as(path, headless, None)
    }

    /// A Firefox of its own as `phone` if any: launched with the phone's touch (the whole
    /// browser's, set at its start), and every tab given the phone's screen and user agent.
    pub fn launch_firefox_as(path: &Path, headless: bool, phone: Option<Phone>) -> Result<WebDevice> {
        let mut d = start_firefox(|| WebDevice::on_launched_firefox(Browser::firefox_unsubscribed(path, headless, phone.as_ref())?))?;
        d.firefox = Some((path.to_path_buf(), headless));
        if let Some(p) = phone {
            d.emulate(p)?;
        }
        crate::phases::Steps::run().mark("device ready");
        Ok(d)
    }

    /// The Firefox virtuoso launched, stopped and started afresh: no tab of the old one is kept,
    /// nor anything a site stored (a new profile). A phone it was emulating is the new one's
    /// from its start (its touch is set at launch); the permissions the flow set are set again.
    #[doc(hidden)]
    pub fn restart_browser(&mut self) -> Result<()> {
        let Some((path, headless)) = self.firefox.clone() else { bail!("only a Firefox virtuoso launched is restarted") };
        // The stuck one stopped first: its processes would hold back the new one's start.
        self.browser.end_firefox();
        let mut fresh = WebDevice::launch_firefox_as(&path, headless, self.phone.take())?;
        // What the flow set on the device, kept for the new browser's tabs.
        (fresh.viewport, fresh.batched_drags, fresh.next_types, fresh.next_reads) = (self.viewport, self.batched_drags, self.next_types, self.next_reads);
        (fresh.confirm_input, fresh.wait_scrolls) = (self.confirm_input, self.wait_scrolls);
        for p in &self.granted {
            fresh.browser.cdp.call(None, "Browser.setPermission", p.clone())?;
        }
        fresh.granted = std::mem::take(&mut self.granted);
        *self = fresh;
        Ok(())
    }

    /// Safari on the Mac, through safaridriver, driven over WebDriver classic.
    pub fn launch_safari() -> Result<WebDevice> {
        WebDevice::on(Browser::safari()?, true)
    }

    /// A Chrome of its own, emulating `phone` if any. Headless, its window is the phone's size:
    /// a desktop's behind a phone's screen is drawn for nothing (the page sees the phone either
    /// way). A window to watch keeps a desktop's, the phone's screen in it.
    pub fn launch_as(path: &Path, headless: bool, phone: Option<Phone>) -> Result<WebDevice> {
        let window = phone.as_ref().filter(|_| headless).map_or(crate::chrome::DESKTOP_WINDOW, |p| (p.width, p.height));
        let mut d = WebDevice::on(Browser::launch_sized(path, headless, window)?, true)?;
        if let Some(p) = phone {
            d.emulate(p)?;
        }
        Ok(d)
    }

    /// Tabs opened from now on are told of (Target.targetCreated): those already there are not
    /// a page's. A Chrome virtuoso `launched` starts on a blank tab of its own, kept for the
    /// first page; another's tabs are left alone.
    fn on(browser: Browser, launched: bool) -> Result<WebDevice> {
        WebDevice::on_after(browser, launched, None)
    }

    /// `on`, its calls sent after `first` if any, in the same batch.
    fn on_after(mut browser: Browser, launched: bool, first: Option<(&str, Value)>) -> Result<WebDevice> {
        // Together, one wait: the news of tabs turned on, then the tabs there (the last call's
        // answer). Those there are known before any news of them is read.
        let calls: Vec<(&str, Value)> = first.into_iter().chain([("Target.setDiscoverTargets", json!({"discover": true})), ("Target.getTargets", json!({}))]).collect();
        let targets = match browser.cdp.calls(None, &calls, &|_| false)? {
            crate::chrome::Answer::Reply(v) | crate::chrome::Answer::Stopped(v) => v,
        };
        let infos = targets["targetInfos"].as_array().map(Vec::as_slice).unwrap_or_default();
        let known = infos.iter().filter_map(|t| t["targetId"].as_str().map(String::from)).collect();
        // (Not Firefox's: on a slow machine it discards its first tab's context early, and a
        // page opened there was gone. A tab of the flow's own is opened instead.)
        let spare = infos.iter().find(|t| launched && !browser.is_firefox() && t["type"] == "page" && t["url"] == "about:blank").and_then(|t| t["targetId"].as_str().map(String::from));
        // A context per flow is Chrome's (see `flow_contexts`): Firefox's first page stall was
        // never measured, nor its contexts driven, and WebDriver classic (Safari) has none.
        let contexts = launched && !browser.is_webdriver() && flow_contexts(std::env::consts::OS);
        Ok(WebDevice { browser, page: None, last_navigation: None, under: Vec::new(), dialog: None, last: None, known, worlds: Default::default(), viewport: None, phone: None, android: None, view: (0.0, 0.0, false), ahead: None, recording: None, typed: false, next_types: false, tapped: false, spare, launched, contexts, context: None, granted: Vec::new(), been_nowhere: launched, batched_drags: true, next_reads: false, settled_read: None, read_at: None, watch: None, launch_split: None, launch_untold: false, confirm_input: false, unconfirmed: false, opening: None, firefox: None, wait_scrolls: false, scroll_base: None, as_device: false, expects: None, expects_id: None, read_since_launch: false })
    }

    /// A Firefox virtuoso launched, its events not yet subscribed (`Browser::firefox_unsubscribed`):
    /// subscribed together with `on`'s calls, one wait where there were two. The tabs listed are
    /// the same: the start-up tab is there before the session is made. The news the subscription
    /// replays of it is read after they are known (kept for the next pump), so it is passed over.
    pub(crate) fn on_launched_firefox(browser: Browser) -> Result<WebDevice> {
        let d = WebDevice::on_after(browser, true, Some(crate::chrome::subscribe_call()))?;
        crate::phases::Steps::run().mark("bidi subscribed");
        Ok(d)
    }

    /// A device on a browser virtuoso launched, as it is (a unit test's scripted one).
    #[cfg(test)]
    pub(crate) fn on_browser(browser: Browser) -> Result<WebDevice> {
        WebDevice::on(browser, true)
    }

    /// Whether a drag target's swipe goes in batched sends (the default off an Android device).
    #[doc(hidden)]
    pub fn set_batched_drags(&mut self, on: bool) {
        self.batched_drags = on;
    }

    /// Whether what a scroll's drag found is waited for still first, as on a device (see
    /// `scroll_still`), for a desktop page. (Not inlined into the tests that call it: its lines
    /// count as theirs.)
    #[doc(hidden)]
    #[inline(never)]
    pub fn wait_out_scrolls(&mut self, on: bool) {
        self.wait_scrolls = on;
    }

    /// Whether a desktop Chrome's settles go as Chrome's on a device do (its quiet, a tap's), for
    /// a desktop page. (Not inlined into the tests that call it: its lines count as theirs.)
    #[doc(hidden)]
    #[inline(never)]
    pub fn settle_as_on_a_device(&mut self, on: bool) {
        self.as_device = on;
    }

    /// The Chrome already running at `ws_url`.
    pub fn attach(ws_url: &str) -> Result<WebDevice> {
        WebDevice::on(Browser::attach(ws_url)?, false)
    }

    /// A DevTools call on the page: its result.
    pub fn devtools(&mut self, method: &str, params: Value) -> Result<Value> {
        self.page_call(method, params)
    }

    /// `expression`'s value in the page (awaited when it is a promise).
    pub fn evaluate(&mut self, expression: &str) -> Result<Value> {
        if self.dialog.is_some() {
            bail!("the page has a dialog open: it runs no script until the dialog is answered");
        }
        let r = self.page_call("Runtime.evaluate", json!({"expression": expression, "returnByValue": true, "awaitPromise": true}))?;
        evaluated(r)
    }

    /// `method` on the page's session. A dialog the page opens meanwhile ends the wait (the
    /// page answers nothing until it closes): kept for the screen, and the call's answer is null.
    fn page_call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.page_calls(&[(method, params)])
    }

    /// Whether the flow's tabs open in a browser context of their own, in a Chrome virtuoso
    /// launched (by default on the systems `flow_contexts` names), before its first launch: the
    /// tests run that way on every system. Never a Firefox's or a Safari's (see `on`).
    pub fn use_flow_contexts(&mut self, on: bool) {
        self.contexts = self.launched && on && !self.browser.is_webdriver();
    }

    /// Calls on the page sent at once (see `Cdp::calls`): the last one's result.
    /// How many times this device has waited on Chrome: each call, or batch of calls, is one.
    pub fn round_trips(&self) -> u64 {
        self.browser.cdp.waits
    }

    /// A call on the page sent with no wait for its answer (see `Cdp::post`).
    fn page_post(&mut self, method: &str, params: Value) -> Result<()> {
        self.pump()?;
        let session = self.page.as_ref().map(|p| p.session.clone()).ok_or_else(|| anyhow!("no page is open: launchApp first"))?;
        self.browser.cdp.post(Some(&session), method, params)
    }

    fn page_calls(&mut self, calls: &[(&str, Value)]) -> Result<Value> {
        self.pump()?;
        let session = self.page.as_ref().map(|p| p.session.clone()).ok_or_else(|| anyhow!("no page is open: launchApp first"))?;
        let opening = |e: &Value| e["method"] == "Page.javascriptDialogOpening" && e["sessionId"] == session.as_str();
        let answer = self.browser.cdp.calls(Some(&session), calls, &opening)?;
        match answer {
            crate::chrome::Answer::Reply(v) => Ok(v),
            crate::chrome::Answer::Stopped(e) => {
                self.on_event(&e)?;
                Ok(Value::Null)
            }
        }
    }

    /// The events read so far: dialogs opening and closing, tabs opening and closing.
    fn pump(&mut self) -> Result<()> {
        while let Some(e) = self.browser.cdp.queued_event() {
            // A dialog come or gone, another tab the page: the last read is no longer of it.
            let was = (self.dialog.is_some(), self.page.as_ref().map(|p| p.target.clone()));
            self.on_event(&e)?;
            if was != (self.dialog.is_some(), self.page.as_ref().map(|p| p.target.clone())) {
                self.read_at = None;
            }
        }
        Ok(())
    }

    fn on_event(&mut self, e: &Value) -> Result<()> {
        let session = self.page.as_ref().map(|p| p.session.as_str()).unwrap_or_default();
        let p = &e["params"];
        match e["method"].as_str().unwrap_or_default() {
            "Page.javascriptDialogOpening" if e["sessionId"] == session => {
                self.dialog = Some(Dialog {
                    kind: p["type"].as_str().unwrap_or("alert").to_string(),
                    message: p["message"].as_str().unwrap_or_default().to_string(),
                    typed: String::new(),
                });
            }
            "Page.javascriptDialogClosed" if e["sessionId"] == session => self.dialog = None,
            "Page.screencastFrame" => {
                if let Some(r) = &mut self.recording {
                    r.count += 1;
                    let _ = std::fs::write(r.frames.join(format!("{:06}.jpg", r.count)), crate::websocket::base64_decode(p["data"].as_str().unwrap_or_default()));
                }
                let s = e["sessionId"].as_str().map(String::from);
                self.browser.cdp.call(s.as_deref(), "Page.screencastFrameAck", json!({"sessionId": p["sessionId"]}))?;
            }
            // A tab a page opened (a link to a new tab, window.open): the page from now on, with
            // the tracker for its next documents and, should it have begun, its first.
            "Target.targetCreated" if p["targetInfo"]["type"] == "page" && self.page.is_some() => {
                let target = p["targetInfo"]["targetId"].as_str().unwrap_or_default().to_string();
                if !self.known.insert(target.clone()) {
                    return Ok(());
                }
                let session = self.browser.cdp.call(None, "Target.attachToTarget", json!({"targetId": target, "flatten": true}))?["sessionId"].as_str().unwrap_or_default().to_string();
                // Its events, the tracker (for its next documents, and its first should it have
                // begun) and its screen together: one wait (Chrome takes them in order).
                let tracker = tracker_js(self.browser.is_firefox());
                let mut calls = vec![
                    ("Page.enable", json!({})),
                    ("Page.addScriptToEvaluateOnNewDocument", json!({"source": tracker})),
                    ("Runtime.evaluate", json!({"expression": tracker})),
                ];
                calls.extend(self.screen_calls());
                match self.browser.cdp.calls(Some(session.as_str()), &calls, &|_| false) {
                    // Safari lists a new tab before it can be switched to (its transport has
                    // told of one gone): not ready yet, its page waited for below, the tracker
                    // going in at its load.
                    Err(e) if self.browser.is_safari() && e.to_string().contains("no such window") => {}
                    r => {
                        r?;
                    }
                }
                // Firefox tells of the tab while it is still on its blank first document, its
                // page not yet answered: a read there is of nothing. Safari tells not what the
                // tab holds: its page is waited for too (its transport tells of the load).
                if (self.browser.is_firefox() && p["targetInfo"]["url"] == "about:blank") || self.browser.is_safari() {
                    self.opening = Some((session.clone(), Instant::now()));
                }
                if let Some(old) = self.page.replace(Page { target, session }) {
                    self.under.push(old);
                }
                self.dialog = None;
            }
            // The opened tab's page has loaded: the tracker made sure of in it (its preload
            // script can have come after the page began).
            "Page.loadEventFired" if self.opening.as_ref().is_some_and(|(s, _)| e["sessionId"] == s.as_str()) => {
                let (session, _) = self.opening.take().expect("opening");
                // Not under a dialog (the page runs no script until it is answered); one the page
                // opens meanwhile ends the wait, kept for the screen. A failure fails no step: the
                // page gone on to another document has the tracker from its preload script.
                if self.dialog.is_none() {
                    let opening = |e: &Value| e["method"] == "Page.javascriptDialogOpening" && e["sessionId"] == session.as_str();
                    let tracker = json!({"expression": tracker_js(self.browser.is_firefox())});
                    if let Ok(crate::chrome::Answer::Stopped(e)) = self.browser.cdp.call_until(Some(&session), "Runtime.evaluate", tracker, &opening) {
                        self.on_event(&e)?;
                    }
                }
            }
            "Target.detachedFromTarget" | "Target.targetDestroyed" => {
                let gone = p["targetId"].as_str().or_else(|| p["sessionId"].as_str()).unwrap_or_default();
                if self.opening.as_ref().is_some_and(|(s, _)| s == gone) {
                    self.opening = None;
                }
                if self.page.as_ref().is_some_and(|pg| pg.target == gone || pg.session == gone) {
                    self.page = self.under.pop();
                    self.dialog = None;
                    // Safari's Back in a tab the page opened closes it and comes back to the
                    // opener itself (that tab's history has a step back to it): the opener's mark
                    // for the tab has done its job, as when Back closes the tab here. A failure
                    // fails nothing (an opener under a dialog runs no script).
                    if self.browser.is_safari() && self.page.is_some() {
                        let _ = self.evaluate(CLEAR_OPENED);
                    }
                } else {
                    self.under.retain(|pg| pg.target != gone && pg.session != gone);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Into a screen read (`v`), the frames from another origin it could not read: each read in a
    /// context of its own in that frame, placed after its frame's node, one level deeper, where
    /// the frame is on screen.
    fn add_other_origin_frames(&mut self, v: &mut Value) -> Result<()> {
        let mut xo: Vec<(usize, String, i64, i64)> = v["xo"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| Some((f[0].as_u64()? as usize, f[1].as_str()?.to_string(), f[2].as_i64()?, f[3].as_i64()?)))
            .collect();
        if xo.is_empty() {
            return Ok(());
        }
        let tree = self.page_call("Page.getFrameTree", json!({}))?;
        let mut frames = Vec::new();
        fn collect(t: &Value, out: &mut Vec<(String, String)>) {
            if let (Some(id), Some(url)) = (t["frame"]["id"].as_str(), t["frame"]["url"].as_str()) {
                out.push((id.to_string(), url.to_string()));
            }
            for c in t["childFrames"].as_array().into_iter().flatten() {
                collect(c, out);
            }
        }
        collect(&tree["frameTree"], &mut frames);
        // From the last, so each insertion leaves the earlier indexes where they are.
        xo.sort_by_key(|f| std::cmp::Reverse(f.0));
        for (index, url, left, top) in xo {
            let Some(i) = frames.iter().position(|(_, u)| *u == url) else { continue };
            let (frame, _) = frames.remove(i);
            let Some(read) = self.read_frame(&frame)? else { continue };
            let nodes = v["nodes"].as_array_mut().expect("nodes");
            let depth = nodes.get(index).and_then(|n| n[0].as_i64()).unwrap_or(0) + 1;
            let moved: Vec<Value> = read["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|n| {
                    let mut n = n.clone();
                    n[0] = json!(n[0].as_i64().unwrap_or(0) + depth);
                    for (k, off) in [(1, left), (2, top), (3, left), (4, top)] {
                        n[k] = json!(n[k].as_i64().unwrap_or(0) + off);
                    }
                    n
                })
                .collect();
            nodes.splice(index + 1..index + 1, moved);
        }
        Ok(())
    }

    /// The screen script's answer from inside `frame`, in a context of virtuoso's own there
    /// (made again once should the frame have navigated since); `None` when it cannot be read.
    fn read_frame(&mut self, frame: &str) -> Result<Option<Value>> {
        for fresh in [false, true] {
            let ctx = match self.worlds.get(frame) {
                Some(c) if !fresh => *c,
                _ => {
                    let w = self.page_call("Page.createIsolatedWorld", json!({"frameId": frame, "worldName": "virtuoso"}))?;
                    let Some(c) = w["executionContextId"].as_i64() else { return Ok(None) };
                    self.worlds.insert(frame.to_string(), c);
                    c
                }
            };
            let r = self.page_call("Runtime.evaluate", json!({"expression": SCREEN_JS, "contextId": ctx, "returnByValue": true}));
            if let Ok(r) = r {
                if r.get("exceptionDetails").is_none() && r["result"]["value"].is_object() {
                    return Ok(Some(r["result"]["value"].clone()));
                }
            }
        }
        Ok(None)
    }

    /// Back after `n` frames, with the tracker's state and the screen as they then are, for
    /// the settle and the next read to take (`ahead`): one wait where those were three.
    fn land(&mut self, n: u32) -> Result<()> {
        let mut v = self.evaluate(&land_expression(n, screen_js(self.browser.is_firefox())))?;
        let mut take = |k: &str| v.as_object_mut().and_then(|o| o.remove(k));
        let state = take("state").unwrap_or(Value::Null);
        let scrolls = take("scrolls").and_then(|v| v.as_f64());
        let screen = take("screen");
        let screen = screen.map(|s| self.or_read_whole(s)).transpose()?.map(screen_read).filter(Value::is_object);
        let at = self.round_trips();
        self.ahead = Some(Ahead { at, state: Some(state), screen, settled: false });
        if self.wait_scrolls || self.android.is_some() {
            self.scroll_base = scrolls;
        }
        Ok(())
    }

    /// The page's wait until it is still (or `up_to`), or, given a `hint` (see `settle_hint`),
    /// until what the next step waits for shows on a page idle and changed: the tracker's state
    /// then, whether it ended on the hint, and, once still with a lookup next, the screen kept
    /// for that lookup (`ahead`). Null when the page cannot answer (no tracker yet, a
    /// navigation under way).
    fn wait_in_page(&mut self, quiet: Duration, up_to: Duration, hint: &str) -> (Value, bool) {
        let screen = self.next_reads.then(|| screen_js(self.browser.is_firefox()));
        let mut v = match self.evaluate(&until_expression(quiet, up_to, hint, screen)) {
            Ok(v) if v.is_object() => v,
            _ => return (Value::Null, false),
        };
        let mut take = |k: &str| v.as_object_mut().and_then(|o| o.remove(k));
        let state = take("state").unwrap_or(Value::Null);
        let hit = take("hit").and_then(|h| h.as_bool()).unwrap_or(false);
        let screen = take("screen").and_then(|s| self.or_read_whole(s).ok());
        // A screen had before the quiet was up is the lookup's, not one a tap goes on unchecked.
        if let Some(screen) = screen.map(screen_read).filter(Value::is_object) {
            self.ahead = Some(Ahead { at: self.round_trips(), state: None, screen: Some(screen), settled: !hit });
        }
        (state, hit)
    }

    /// A read's screen as the page gave it; a Firefox page's without the screen read it was given
    /// (`whole_if_missing`), read now with the whole script.
    fn or_read_whole(&mut self, screen: Value) -> Result<Value> {
        if !whole_if_missing(&screen) {
            return Ok(screen);
        }
        let mut r = self.page_call("Runtime.evaluate", json!({"expression": *SCREEN_AS_JSON, "returnByValue": true}))?;
        Ok(r.pointer_mut("/result/value").map(Value::take).unwrap_or(Value::Null))
    }

    /// What `ahead` holds of `pick`, while nothing has been sent to Chrome since it was had.
    fn take_ahead(&mut self, pick: fn(&mut Ahead) -> Option<Value>) -> Option<Value> {
        let at = self.round_trips();
        let a = self.ahead.as_mut().filter(|a| a.at == at)?;
        pick(a)
    }

    /// When what is at a point takes pointer drags itself (touch-action: none, its own or of
    /// something it is in), where a finger's drag scrolls nothing: how old its page is.
    fn takes_drags(&mut self, (x, y): (i32, i32)) -> Result<Option<Duration>> {
        let js = format!("(() => {{ for (let e = document.elementFromPoint({x}, {y}); e; e = e.parentElement) if (getComputedStyle(e).touchAction === 'none') return performance.now(); return null; }})()");
        Ok(self.evaluate(&js)?.as_f64().map(|ms| Duration::from_secs_f64(ms.max(0.0) / 1000.0)))
    }

    /// Back after `n` frames: what an input set going (a scroll) has landed.
    fn frames(&mut self, n: u32) -> Result<()> {
        let wait = (0..n).fold("r()".to_string(), |inner, _| format!("requestAnimationFrame(() => {inner})"));
        self.evaluate(&format!("new Promise(r => {wait})"))?;
        Ok(())
    }

    /// Before the first input after a navigation (with `confirm_input`): back once the page takes
    /// input. Chrome on the emulator dropped every input for up to 4 s after a load, the page
    /// visible, focused, hydrated and painted all the while (web-android-bench 46082418803), and
    /// a flow's first taps and keys did nothing. A mouse move to the input's own point (screen
    /// terms: placed as a mouse tap there is) goes until the page has seen one, again every
    /// INPUT_LOOK, at most INPUT_CAP; a pixel aside each other time, so each is a move. A tap
    /// moves there itself: the page sees nothing it would not have.
    ///
    /// The moves are seen by the page's own window: over a frame they go to the frame's
    /// document, and the check waited out its cap (web-android-bench 46087583020: iframe_form's
    /// first tap, 5.2 s). Over a frame it moves at the page's corner, as a key's check does.
    ///
    /// Whether it waited (the page had not taken the first move): what was found before may
    /// have moved meanwhile (stale_dom's list rebuilds each second, and the tap went to a decoy).
    fn confirm_input(&mut self, (x, y): (i32, i32)) -> Result<bool> {
        if !std::mem::take(&mut self.unconfirmed) || self.dialog.is_some() {
            return Ok(false);
        }
        // A mouse event is placed in the page's terms on a device (see `taps`), the screen's on
        // the desktop; the page's own terms for the frame check.
        let (dx, dy) = if self.android.is_some() { (self.view.0, self.view.1) } else { (0.0, 0.0) };
        let (cx, cy) = (x as f64 + dx, y as f64 + dy);
        let seen = format!(
            "(() => {{ if (window.__virtuosoMoved === undefined) {{ window.__virtuosoMoved = 0; addEventListener('mousemove', () => {{ window.__virtuosoMoved++; }}, true); }} const e = document.elementFromPoint({cx}, {cy}); return [window.__virtuosoMoved, !!e && /^(IFRAME|FRAME|OBJECT|EMBED)$/.test(e.tagName)]; }})()"
        );
        let r = self.evaluate(&seen)?;
        let before = r[0].as_i64().unwrap_or(0);
        let (x, y) = if r[1] == json!(true) { KEYS_CHECKED_AT } else { (x, y) };
        let look = format!(
            "new Promise(r => {{ const end = performance.now() + {}; const look = () => window.__virtuosoMoved > {before} || performance.now() > end ? r(window.__virtuosoMoved > {before}) : setTimeout(look, 5); look(); }})",
            INPUT_LOOK.as_millis()
        );
        let deadline = Instant::now() + INPUT_CAP;
        let mut n = 0u32;
        loop {
            let px = x as f64 + dx + (n % 2) as f64;
            self.page_call("Input.dispatchMouseEvent", json!({"type": "mouseMoved", "x": px, "y": y as f64 + dy, "button": "none"}))?;
            if self.evaluate(&look)? == json!(true) || Instant::now() >= deadline {
                return Ok(n > 0);
            }
            n += 1;
        }
    }

    /// Every dialog the page has open dismissed, as it opens them (a few at most).
    fn dismiss_dialogs(&mut self) -> Result<()> {
        for _ in 0..5 {
            self.pump()?;
            if self.dialog.is_none() {
                break;
            }
            self.answer_dialog(false)?;
        }
        Ok(())
    }

    /// The dialog's answer: accepted or not, with a prompt's text.
    fn answer_dialog(&mut self, accept: bool) -> Result<()> {
        let Some(d) = self.dialog.take() else { return Ok(()) };
        let session = self.page.as_ref().map(|p| p.session.clone()).unwrap_or_default();
        self.browser.cdp.call(Some(&session), "Page.handleJavaScriptDialog", json!({"accept": accept, "promptText": d.typed}))?;
        Ok(())
    }

    /// The screen while a dialog is open: the page as last read, and the dialog over it.
    fn screen_with_dialog(&self) -> ScreenTree {
        let d = self.dialog.as_ref().expect("a dialog");
        let (w, h) = self.last.as_ref().map(|t| (t.width, t.height)).unwrap_or((1280, 800));
        let mut elements: Vec<Element> = self.last.as_ref().map(|t| t.elements.iter().cloned().collect()).unwrap_or_default();
        let buttons = d.buttons();
        let (boxr, message, field, rects) = dialog_layout(w, h, buttons.len());
        let package: Arc<str> = elements.first().map(|e| e.package.clone()).unwrap_or_else(|| Arc::from(""));
        let at = |depth, bounds, text: &str, class: &str, flags| Element { depth, window: 1, bounds, text: text.to_string(), class: Arc::from(class), flags, package: package.clone(), ..Default::default() };
        use crate::screen::{CLICKABLE, EDITABLE, ENABLED, FOCUSED, VISIBLE};
        elements.push(at(0, boxr, "", "dialog", ENABLED | VISIBLE));
        elements.push(at(1, message, &d.message, "p", ENABLED | VISIBLE));
        if d.kind == "prompt" {
            elements.push(at(1, field, &d.typed, "input", CLICKABLE | ENABLED | VISIBLE | EDITABLE | FOCUSED));
        }
        for ((label, _), r) in buttons.iter().zip(rects) {
            elements.push(at(1, r, label, "button", CLICKABLE | ENABLED | VISIBLE));
        }
        ScreenTree::new(elements, w, h)
    }

    /// A fresh tab, attached to with a session of its own, its page events on. Where flows run in
    /// a context of their own (see `flow_contexts`), in that context (made now, the first time),
    /// the blank tab Chrome started with left open in the default one; elsewhere the tab a
    /// launched Chrome started with, the first time. Back with when it was attached to.
    fn open_page(&mut self) -> Result<Instant> {
        let target = match self.flow_context()? {
            Some(context) => self.browser.cdp.call(None, "Target.createTarget", json!({"url": "about:blank", "browserContextId": context}))?["targetId"].as_str().unwrap_or_default().to_string(),
            None => match self.spare.take() {
                Some(t) => t,
                None => self.browser.cdp.call(None, "Target.createTarget", json!({"url": "about:blank"}))?["targetId"].as_str().unwrap_or_default().to_string(),
            },
        };
        self.known.insert(target.clone());
        if self.browser.is_firefox() {
            // Made in the background (in the foreground, made beside a first tab Firefox had
            // discarded, it failed): brought to the front, or its frames are held back.
            // (A tab just made can be not yet ready to: tried again shortly, a few times.)
            for _ in 0..5 {
                if self.browser.cdp.call(None, "browsingContext.activate", json!({"context": target})).is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let session = self.browser.cdp.call(None, "Target.attachToTarget", json!({"targetId": target, "flatten": true}))?["sessionId"].as_str().unwrap_or_default().to_string();
        let attached = Instant::now();
        self.page = Some(Page { target, session });
        // Its events, the tracker and its screen together: one wait (Chrome takes them in order).
        let mut calls = vec![("Page.enable", json!({})), ("Page.addScriptToEvaluateOnNewDocument", json!({"source": tracker_js(self.browser.is_firefox())}))];
        calls.extend(self.screen_calls());
        self.page_calls(&calls)?;
        Ok(attached)
    }

    /// The flow's browser context where flows run in one (a Chrome virtuoso launched, on a system
    /// `flow_contexts` names), made the first time it is needed (a page, a permission), with the
    /// permissions the flow set so far given to it (a clearState launch's new context keeps
    /// them, as clearing a site's data does); none elsewhere.
    fn flow_context(&mut self) -> Result<Option<String>> {
        if !self.contexts {
            return Ok(None);
        }
        if let Some(c) = &self.context {
            return Ok(Some(c.clone()));
        }
        let c = self.browser.cdp.call(None, "Target.createBrowserContext", json!({}))?["browserContextId"].as_str().unwrap_or_default().to_string();
        self.context = Some(c.clone());
        for mut p in self.granted.clone() {
            p["browserContextId"] = json!(c);
            self.browser.cdp.call(None, "Browser.setPermission", p)?;
        }
        Ok(Some(c))
    }

    /// A permission set for the flow's sites (`Browser.setPermission`'s parameters), in its
    /// context when it has one, and kept for a context made after.
    /// And kept for a browser started afresh (see `restart_browser`): the last one set for each
    /// permission and site.
    fn set_permission(&mut self, params: Value) -> Result<()> {
        let mut call = params.clone();
        if let Some(c) = self.flow_context()? {
            call["browserContextId"] = json!(c);
        }
        self.granted.retain(|g| g["permission"] != params["permission"] || g["origin"] != params["origin"]);
        self.granted.push(params);
        self.browser.cdp.call(None, "Browser.setPermission", call)?;
        Ok(())
    }

    /// The screen every tab is given (see `screen_calls`).
    fn screen_calls(&self) -> Vec<(&'static str, Value)> {
        screen_calls(self.phone.as_ref(), self.viewport, self.browser.is_firefox())
    }

    /// Whether the first input after each navigation first makes sure the page takes input: a
    /// pointer move to its point, sent again until the page has seen one. On for Chrome on an
    /// Android device.
    pub fn confirm_input_delivery(&mut self, on: bool) {
        self.confirm_input = on;
    }

    /// Every tab from now on (and the one open) emulates `phone`.
    pub fn emulate(&mut self, phone: Phone) -> Result<()> {
        self.phone = Some(phone);
        if self.page.is_some() {
            let screen = self.screen_calls();
            self.page_calls(&screen)?;
        }
        Ok(())
    }

    /// `launchApp` in this browser as it is.
    fn launch_once(&mut self, app: &str, opts: &LaunchOptions) -> Result<()> {
        // A launch before whose settle went unseen is told now.
        self.tell_launch();
        let began = Instant::now();
        // On a device, a page this machine serves is reached through an adb reverse of its port.
        if let (Some(link), Some(port)) = (&mut self.android, local_port(app)) {
            link.reverse(port)?;
        }
        let mut attached = None;
        if opts.stop_app || self.page.is_none() {
            self.stop_app(app)?;
            // clearState in a context a page has been to: dropped, and the page opened in a new
            // one, where no site has stored anything.
            if opts.clear_state && !self.been_nowhere {
                if let Some(c) = self.context.take() {
                    self.browser.cdp.call(None, "Target.disposeBrowserContext", json!({"browserContextId": c}))?;
                    self.been_nowhere = true;
                }
            }
            attached = Some(self.open_page()?);
            crate::phases::Steps::run().mark("tab opened");
            if opts.clear_state {
                self.clear_state(app)?;
            }
        }
        let navigating = Instant::now();
        self.navigate(app)?;
        crate::phases::Steps::run().mark("navigation loaded");
        // `navigate` keeps its navigation's times as it goes.
        let navigation = self.last_navigation.clone().expect("the navigation's times");
        let (attach, setup) = (attached.map(|a| a - began), attached.map(|a| navigating - a));
        self.launch_split = Some(LaunchSplit { attach, setup, navigation, settle: None });
        self.launch_untold = true;
        self.read_since_launch = false;
        Ok(())
    }

    /// The page goes to `url`; back once it has loaded. A navigation aborted (net::ERR_ABORTED:
    /// on a slow machine the tab Chrome started with can still be loading its own blank page,
    /// which cuts the flow's short) goes again, up to NAVIGATE_TRIES in all; one the machine had
    /// no socket for goes again after a short wait (see `navigate_again`). A place on the
    /// document already open (its URL but for the fragment) loads nothing: there at once. A
    /// dialog the page opens as it loads holds its load until answered: back with it open.
    fn navigate(&mut self, url: &str) -> Result<()> {
        // A Firefox tab can have no document in it yet (a busy machine's new tab, its content
        // process still starting): Firefox refuses the navigation before making it, and it is
        // asked for again in the same tab once there is one. (A fresh tab instead waits on a
        // process of its own: seen on a busy Windows runner, tab after tab.)
        when_tab_ready(TAB_READY_TIMEOUT, Duration::from_millis(50), || self.navigate_once(url))
    }

    fn navigate_once(&mut self, url: &str) -> Result<()> {
        self.been_nowhere = false;
        self.unconfirmed = self.confirm_input;
        let start = Instant::now();
        let r = self.navigate_timed(url, start);
        if let Some(n) = &self.last_navigation {
            if start.elapsed() >= SLOW_NAVIGATION {
                eprintln!("slow navigation: {}", n.describe(url));
            }
        }
        r
    }

    /// The navigation `navigate` makes, its times kept in `last_navigation` as they go.
    fn navigate_timed(&mut self, url: &str, start: Instant) -> Result<()> {
        self.last_navigation = Some(Navigation { tries: 0, answered: Duration::ZERO, loaded: None });
        let mut tries = 0;
        loop {
            tries += 1;
            let r = self.page_call("Page.navigate", json!({"url": url}))?;
            if let Some(n) = &mut self.last_navigation {
                (n.tries, n.answered) = (tries, start.elapsed());
            }
            match r.get("errorText").and_then(Value::as_str) {
                Some(e) => match navigate_again(e, tries) {
                    Some(wait) => std::thread::sleep(wait),
                    None => bail!("could not open {url}: {e}"),
                },
                None if r.get("loaderId").is_none() => return Ok(()),
                None => break,
            }
        }
        let session = self.page.as_ref().map(|p| p.session.clone()).unwrap_or_default();
        let deadline = Instant::now() + LOAD_TIMEOUT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.browser.cdp.next_event(left)? {
                Some(e) if e["method"] == "Page.loadEventFired" && e["sessionId"] == session.as_str() => {
                    if let Some(n) = &mut self.last_navigation {
                        n.loaded = Some(start.elapsed() - n.answered);
                    }
                    return Ok(());
                }
                Some(e) => {
                    self.on_event(&e)?;
                    if self.dialog.is_some() {
                        return Ok(());
                    }
                }
                None => bail!("{url} did not finish loading within {LOAD_TIMEOUT:?}"),
            }
        }
    }
}

/// A navigation that took this long or more is told of on the error output, its times split.
const SLOW_NAVIGATION: Duration = Duration::from_millis(1500);

/// How long a check that the page takes input waits for it to see a move before sending another,
/// and the longest the check goes on (then the input goes as it would have).
const INPUT_LOOK: Duration = Duration::from_millis(50);
const INPUT_CAP: Duration = Duration::from_secs(5);

/// Where a key that is the first input after a navigation checks the page takes input: a key
/// has no point of its own, and the page's corner is the least likely to hover anything.
const KEYS_CHECKED_AT: (i32, i32) = (0, 0);

/// How a page's navigation went: how many times it was asked for (an aborted one is asked
/// again), how long Chrome took to answer the last ask (it answers once the response has
/// begun), and how long the page then took to load (none while it has not, or a dialog held it).
#[derive(Debug, Clone, PartialEq)]
pub struct Navigation {
    pub tries: u32,
    pub answered: Duration,
    pub loaded: Option<Duration>,
}

/// A duration in milliseconds to a tenth.
fn ms_text(d: Duration) -> String {
    format!("{:.1} ms", d.as_secs_f64() * 1000.0)
}

impl Navigation {
    /// e.g. "http://x/ answered in 12.0 ms (1 try), loaded 340.5 ms after".
    pub fn describe(&self, url: &str) -> String {
        let loaded = self.loaded.map(|d| format!("loaded {} after", ms_text(d))).unwrap_or_else(|| "not loaded".to_string());
        format!("{url} answered in {} ({}), {loaded}", ms_text(self.answered), self.tries_text())
    }

    fn tries_text(&self) -> String {
        if self.tries == 1 { "1 try".to_string() } else { format!("{} tries", self.tries) }
    }
}

/// How a Launch app went, phase by phase, for the `launch:` line every launch prints on the
/// error output (the `phases:` line covers only the time outside the flows).
#[derive(Debug, Clone, PartialEq)]
pub struct LaunchSplit {
    /// From the launch's start until its tab was attached to (the flow's old tabs closed, a
    /// blank one made or the spare taken); none when the page open was kept (stopApp: false).
    pub attach: Option<Duration>,
    /// From then until the navigation was asked for: the page's events, the tracker and its
    /// screen, and its storage cleared (clearState); none when the page open was kept.
    pub setup: Option<Duration>,
    /// The navigation: when Chrome answered it, and when the page then loaded.
    pub navigation: Navigation,
    /// The tracker's idle check after the load (see web_tracker.js): how long it took, and
    /// whether it ended at its cap rather than on three quick pings. None until a settle or a
    /// read has seen it.
    pub settle: Option<(Duration, bool)>,
}

impl LaunchSplit {
    /// e.g. "launch: attach 3.1 ms, set-up 2.0 ms, navigate answered 40.2 ms (1 try), load
    /// 120.0 ms, settle 1.4 ms (quiet)".
    pub fn line(&self) -> String {
        let or_none = |d: Option<Duration>| d.map(ms_text).unwrap_or_else(|| "none".to_string());
        let n = &self.navigation;
        let load = n.loaded.map(ms_text).unwrap_or_else(|| "not fired".to_string());
        let settle = match self.settle {
            Some((d, capped)) => format!("{} ({})", ms_text(d), if capped { "capped" } else { "quiet" }),
            None => "unseen".to_string(),
        };
        format!("launch: attach {}, set-up {}, navigate answered {} ({}), load {load}, settle {settle}", or_none(self.attach), or_none(self.setup), ms_text(n.answered), n.tries_text())
    }
}

/// A screen read that also brings the tracker's idle check (how long it took, capped or not),
/// while a launch's settle is still to be seen.
static SCREEN_WITH_IDLE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| with_idle(&SCREEN_AS_JSON));

/// Firefox's (see `screen_js`).
static FIREFOX_SCREEN_WITH_IDLE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| with_idle(SCREEN_GIVEN));

fn with_idle(screen: &str) -> String {
    format!("[{screen}, window.__virtuoso ? [__virtuoso.idleTook, __virtuoso.idleCapped] : null]")
}

/// The screen read with the idle check, Firefox's or Chrome's.
fn screen_with_idle(firefox: bool) -> &'static str {
    if firefox {
        FIREFOX_SCREEN_WITH_IDLE.as_str()
    } else {
        SCREEN_WITH_IDLE.as_str()
    }
}

impl WebDevice {
    /// How the last navigation went.
    pub fn last_navigation(&self) -> Option<&Navigation> {
        self.last_navigation.as_ref()
    }

    /// How the last Launch app went (see `LaunchSplit`).
    pub fn last_launch(&self) -> Option<&LaunchSplit> {
        self.launch_split.as_ref()
    }

    /// The tracker's idle check as a state or a read had it (`[took, capped]` from index `at`):
    /// the launch waiting for it is told.
    fn see_idle(&mut self, v: &Value, at: usize) {
        let (Some(took), Some(l)) = (v.get(at).and_then(Value::as_f64), self.launch_split.as_mut()) else { return };
        let capped = v.get(at + 1).and_then(Value::as_bool).unwrap_or(false);
        l.settle = Some((Duration::from_secs_f64(took.max(0.0) / 1000.0), capped));
        self.tell_launch();
    }

    /// The last launch's line, once (its settle unseen, should it still be).
    fn tell_launch(&mut self) {
        let untold = std::mem::take(&mut self.launch_untold);
        if let (true, Some(l)) = (untold, &self.launch_split) { eprintln!("{}", l.line()) }
    }
}

/// The script that reads the screen in the page (see its own comment).
/// Compacted by build.rs (no comment lines, no indentation): bytes the binary's budget counts.
const SCREEN_JS: &str = include_str!(concat!(env!("OUT_DIR"), "/web_screen.js"));

/// The screen read as one JSON string: Chrome passes a string through whole, where it turns an
/// object into protocol values field by field (a 4 200-node page read in 21 ms, not 27).
static SCREEN_AS_JSON: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| format!("JSON.stringify({SCREEN_JS})"));

/// A screen read as the page sent it: its JSON string parsed (an object as it is). A string
/// that is no read is none.
pub fn screen_read(v: Value) -> Value {
    match v {
        Value::String(s) => serde_json::from_str(&s).unwrap_or(Value::Null),
        v => v,
    }
}

/// What a settle reads, installed in every page before its own scripts (see its own comment).
const TRACKER_JS: &str = include_str!(concat!(env!("OUT_DIR"), "/web_tracker.js"));

/// Firefox's tracker: Chrome's, then the screen read defined for the page's reads to call by name
/// (`SCREEN_GIVEN`). Defined outside the tracker's closure, it sees the page's globals as a read
/// sent whole does; and it is defined once a document, not run.
static FIREFOX_TRACKER_JS: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| format!("{TRACKER_JS}\nif (window.__virtuoso && !__virtuoso.screenJson) __virtuoso.screenJson = () => {};", *SCREEN_AS_JSON));

/// The tracker a page is given: Firefox's carries the screen read.
fn tracker_js(firefox: bool) -> &'static str {
    if firefox {
        FIREFOX_TRACKER_JS.as_str()
    } else {
        TRACKER_JS
    }
}

/// Firefox: a read calls the screen read the page was given (`FIREFOX_TRACKER_JS`) by name. Sent
/// whole, its 8.5 KB were parsed, passed on to the page's process and compiled there afresh at
/// every read (Chrome keeps what it compiled: #31 measured 0.1 ms or less there). 0 where the page
/// has it not (a document the tracker never reached, a page that took it away): that page is then
/// read whole.
const SCREEN_GIVEN: &str = "(window.__virtuoso && __virtuoso.screenJson ? __virtuoso.screenJson() : 0)";

/// A screen read's expression: Firefox's calls the one the page was given, Chrome's is sent whole.
fn screen_js(firefox: bool) -> &'static str {
    if firefox {
        SCREEN_GIVEN
    } else {
        SCREEN_AS_JSON.as_str()
    }
}

/// Whether a read came back as `SCREEN_GIVEN`'s 0: a page without the read it was given.
fn whole_if_missing(v: &Value) -> bool {
    v.as_f64() == Some(0.0)
}

/// How often a settle looks at a busy page (in the page itself: no round trip), and for a
/// tracker not there yet.
const SETTLE_POLL: Duration = Duration::from_millis(10);

/// How long a tab a page opened has to load its page before a settle reads it as it is (the
/// tracker's own wait for a tab the page opens).
const OPENED_WAIT: Duration = Duration::from_secs(5);

/// Clears the tracker's mark for a tab the page opened (see web_tracker.js), once that tab has
/// been taken up and closed. A page with no tracker is left as it is.
const CLEAR_OPENED: &str = "window.__virtuoso && (window.__virtuoso.opened = 0), 0";

/// What Chrome keeps of a finger's drag before it scrolls (measured: a 300 px drag moved an
/// emulated phone's list 285 px).
const TOUCH_SLOP: i32 = 15;

/// Where each of the finger drags from `from` ends that together scroll a page on a `size`
/// screen as far as one drag to `to` would: a drag has to fit on the screen, so a longer one is
/// several from the same point, each as long (to 4 px from the edge at most), and each goes on
/// by the slop Chrome keeps of its first pixels, or the page moves that much short. An end is
/// held a pixel inside the screen.
pub fn finger_drag_ends(from: (i32, i32), to: (i32, i32), size: (i32, i32)) -> Vec<(i32, i32)> {
    let (w, h) = size;
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let room = |p: i32, d: i32, size: i32| if d < 0 { p - 4 } else { size - 4 - p };
    let fits = (room(from.0, dx, w).max(1), room(from.1, dy, h).max(1));
    let n = ((dx.abs() + fits.0 - 1) / fits.0).max((dy.abs() + fits.1 - 1) / fits.1).max(1);
    (0..n)
        .map(|i| {
            let part = |d: i32| d * (i + 1) / n - d * i / n;
            let (px, py) = (part(dx), part(dy));
            let slop = |d: i32| if d == 0 { 0 } else { d.signum() * TOUCH_SLOP };
            let end = (from.0 + px + slop(px), from.1 + py + slop(py));
            (end.0.clamp(1, w.saturating_sub(1).max(1)), end.1.clamp(1, h.saturating_sub(1).max(1)))
        })
        .collect()
}

/// How far one of `finger_drag_ends`' drags from `p` moves a page along an axis `size` long,
/// toward its start (`d` below 0, the finger moving up or left) or its end: as far as the drag's
/// end can go before it is held a pixel inside the screen, less the slop. `None`: no room.
pub fn drag_reach(p: i32, d: i32, size: i32) -> Option<i32> {
    let reach = if d < 0 { p - 1 } else { size - 1 - p } - TOUCH_SLOP;
    (reach > 0).then_some(reach)
}

/// How long after a read a look with nothing sent to Chrome since is still that read: the time
/// one step takes to follow another, not a wait's.
const SAME_LOOK: Duration = Duration::from_millis(30);

/// The most quiet a settle waits for on the web: the tracker sees requests, short timers and
/// animations itself, where a phone app needs longer to be sure its accessibility events
/// stopped. A desktop Chrome shows an action's work at once: 30 ms. (A ticker the action starts
/// is work pending until its next tick, not quiet between ticks: at 50, before the tracker knew
/// an action's intervals, a page changing every 50 ms looked still.) Chrome on a device (an
/// emulator's, slower by far) keeps 100.
pub fn web_quiet(on_device: bool) -> Duration {
    Duration::from_millis(if on_device { 100 } else { 10 })
}

/// The longest a page a scroll's drag left moving is waited for still: a fling Chrome keeps
/// going is over well within it.
const SCROLL_STILL_CAP: Duration = Duration::from_millis(1500);

/// How long without a scroll a page a drag left moving is taken to be still: longer than a busy
/// emulator's dropped frames (a few at 16 ms), short beside the tap it holds back.
const SCROLL_STILL_FOR: Duration = Duration::from_millis(150);

/// How many frames a scroll's drag waits before the screen is read: one in a desktop Chrome,
/// where the scroll has landed by then (with none, a table was read still moving), two in
/// Chrome on a device (an emulator's, slower by far).
pub fn scroll_frames(on_device: bool) -> u32 {
    if on_device { 2 } else { 1 }
}

/// A compressed swipe of `ms` on a page `age` old: how long the page is given first, and how
/// much of the swipe is then in its past (`lead`: the swipe's press is dated that long ago). All
/// of it on a page older than the swipe is long (and 5 ms more, kept clear of the page's
/// beginning: an event is not dated before its page); else all the page's age but those 5 ms.
pub fn swipe_lead(ms: u64, age: Duration) -> (Duration, Duration) {
    let clear = Duration::from_millis(5);
    (clear.saturating_sub(age), age.saturating_sub(clear).min(Duration::from_millis(ms)))
}

/// When move `i` of a swipe's `steps` is due, from the moment its press goes: its time in the
/// swipe, less what of the swipe is already past.
pub fn swipe_due(ms: u64, steps: i32, i: i32, lead: Duration) -> Duration {
    Duration::from_millis(ms * i as u64 / steps as u64).saturating_sub(lead)
}

/// How long a long press holds on the web: as asked, but no more than 520 ms. A page takes a
/// press of 500 ms as a long one (as Android does): its timer is set as the press lands, and is
/// due before a release 520 ms on reaches it (600 left 80 ms of nothing), and the
/// 1000 of a phone's long press only adds time.
pub fn web_long_press(asked: Duration) -> Duration {
    asked.min(Duration::from_millis(520))
}

/// The tracker's state: whether the page is still (quiet `no_change`, no request, no finite
/// animation, loaded), and whether it changed since the mark. `None` (no tracker yet: a
/// document still coming) is neither.
pub fn still(state: &Value, no_change: Duration) -> (bool, bool) {
    let Some(s) = state.as_array() else { return (false, false) };
    let num = |i: usize| s.get(i).and_then(Value::as_f64).unwrap_or(0.0);
    let flag = |i: usize| s.get(i).and_then(Value::as_bool).unwrap_or(false);
    let quiet = num(0) >= no_change.as_secs_f64() * 1000.0 && num(1) == 0.0 && num(2) == 0.0 && flag(4);
    (quiet, flag(3))
}

/// The longest a settle's wait in the page runs before it answers (then it is asked again): well
/// inside a call's own timeout, however long the settle may wait.
const UNTIL_STRETCH: Duration = Duration::from_secs(2);

/// The expression a settle waits in the page with: the tracker's `until`, given `hint` (its
/// text and id arguments, see `settle_hint`), answering `{state, screen, hit}`, the screen read
/// (`screen`'s) only once still and only when given (a lookup is next), `hit` when it ended on
/// the hint. Null before the tracker is there.
fn until_expression(quiet: Duration, up_to: Duration, hint: &str, screen: Option<&str>) -> String {
    let screen = screen.unwrap_or("null");
    format!(
        "window.__virtuoso && __virtuoso.until ? __virtuoso.until({}, {}, {}, {hint}).then(([s, still, hit]) => ({{state: s, screen: still ? {screen} : null, hit: !!hit}})) : null",
        quiet.as_millis(),
        up_to.as_millis(),
        SETTLE_POLL.as_millis()
    )
}

/// What a settle in Chrome on a device may end on before its quiet is up, as the text and id
/// arguments of the tracker's `until` (each a JS string, or null): the next step's text and id,
/// once the page is idle, changed since the action and shows them. Only when the screen read
/// before the action (`before`, of this page) showed nothing like them: no element's text, label
/// or hint holding the text in any case, none with the id in any case. Nothing read, nothing to
/// look for: none.
fn settle_hint(text: Option<&str>, id: Option<&str>, before: Option<&ScreenTree>) -> String {
    const NONE: &str = "null, null";
    let Some(before) = before else { return NONE.to_string() };
    if text.is_none() && id.is_none() {
        return NONE.to_string();
    }
    let lower = text.map(str::to_lowercase);
    let seen = before.elements.iter().any(|e| {
        lower.as_deref().is_some_and(|t| [&e.text, &e.desc, &e.hint].iter().any(|v| v.to_lowercase().contains(t))) || id.is_some_and(|id| e.id.eq_ignore_ascii_case(id))
    });
    if seen {
        return NONE.to_string();
    }
    let js = |v: Option<&str>| v.map_or_else(|| "null".to_string(), |v| Value::from(v).to_string());
    format!("{}, {}", js(text), js(id))
}

/// The expression a wait's look waits in the page with (the tracker's `next`), answering
/// `[changes, changed, screen]`: the page's change count, whether it changed while waited on,
/// and the screen as read then. `after` is the look before, when nothing has gone to Chrome
/// since: its change count, and whether the page had changed then (it is then looked at no
/// sooner than `SAME_LOOK` on: its changes are not what the wait is for). With none, the page
/// is given a poll's time (or a change) first. Null before the tracker is there.
pub fn next_expression(wait: Duration, after: Option<(u64, bool)>, screen: &str) -> String {
    let ms = |d: Duration| d.as_millis();
    let (cap, since, floor) = match after {
        Some((seq, changed)) => (wait.min(SAME_LOOK), seq.to_string(), if changed { wait.min(SAME_LOOK) } else { Duration::ZERO }),
        None => (wait.min(SETTLE_POLL), "null".to_string(), wait.min(SETTLE_POLL)),
    };
    format!(
        "window.__virtuoso && __virtuoso.next ? (() => {{ const v = __virtuoso, was = {since} === null ? v.seq : {since}; return v.next({}, was, {}).then(() => [v.seq, v.seq !== was, {}]); }})() : null",
        ms(cap),
        ms(floor),
        screen
    )
}

/// The expression a scroll's landing waits in the page with: back after `n` frames, with the
/// tracker's state and the screen (`screen`'s read) as they then are.
fn land_expression(n: u32, screen: &str) -> String {
    // After the frames, two tasks: a page renders what a scroll brought in in a task of its
    // own after the scroll's frame (React's scheduler posts one), and a read in that frame
    // still had the rows of before.
    let looks = format!("r({{state: window.__virtuoso ? window.__virtuoso.state() : null, scrolls: window.__virtuoso ? window.__virtuoso.scrolls : null, screen: {screen}}})");
    let hops = format!("{{ const after = window.__virtuoso && __virtuoso.after || (f => setTimeout(f, 0)); after(() => after(() => {looks})); }}");
    let wait = (0..n).fold(hops, |inner, _| format!("requestAnimationFrame(() => {inner})"));
    format!("new Promise(r => {wait})")
}

/// The screen script's answer as a tree: one element per node, the tag as its class (one shared
/// string per tag) and the page's origin as its app.
pub fn tree_from(mut v: Value, origin: &str) -> Result<ScreenTree> {
    let (w, h) = (v["w"].as_i64().unwrap_or(0) as i32, v["h"].as_i64().unwrap_or(0) as i32);
    let Some(Value::Array(nodes)) = v.get_mut("nodes").map(Value::take) else { bail!("the page's screen came back without its nodes") };
    let package: Arc<str> = Arc::from(origin);
    let mut classes: Vec<Arc<str>> = Vec::new();
    let mut elements = Vec::with_capacity(nodes.len());
    for n in nodes {
        let Value::Array(mut n) = n else { bail!("a screen node that is not a list") };
        let num = |n: &[Value], i: usize| n.get(i).and_then(Value::as_i64).unwrap_or(0);
        // Moved out of the read, not copied; anything but a string is no text.
        let mut text = |i: usize| match n.get_mut(i).map(Value::take) {
            Some(Value::String(s)) => s,
            _ => String::new(),
        };
        let (text5, id, hint, desc) = (text(5), text(6), text(7), text(10));
        let tag = n.get(8).and_then(Value::as_str).unwrap_or_default();
        let class = match classes.iter().find(|c| &***c == tag) {
            Some(c) => c.clone(),
            None => {
                let c: Arc<str> = Arc::from(tag);
                classes.push(c.clone());
                c
            }
        };
        elements.push(Element {
            depth: num(&n, 0) as u16,
            window: 0,
            bounds: Rect { left: num(&n, 1) as i32, top: num(&n, 2) as i32, right: num(&n, 3) as i32, bottom: num(&n, 4) as i32 },
            text: text5,
            id,
            hint,
            desc,
            class,
            flags: num(&n, 9) as u32,
            package: package.clone(),
            ..Default::default()
        });
    }
    Ok(ScreenTree::new(elements, w, h))
}

/// A key as the page hears it: its `key`, `code`, Windows key code, and the text it types.
pub fn key_event(key: Key) -> Option<(&'static str, &'static str, u32, &'static str)> {
    Some(match key {
        Key::Enter | Key::DpadCenter => ("Enter", "Enter", 13, "\r"),
        Key::Backspace => ("Backspace", "Backspace", 8, ""),
        Key::Tab => ("Tab", "Tab", 9, ""),
        Key::Escape => ("Escape", "Escape", 27, ""),
        Key::Space => (" ", "Space", 32, " "),
        Key::DpadUp => ("ArrowUp", "ArrowUp", 38, ""),
        Key::DpadDown => ("ArrowDown", "ArrowDown", 40, ""),
        Key::DpadLeft => ("ArrowLeft", "ArrowLeft", 37, ""),
        Key::DpadRight => ("ArrowRight", "ArrowRight", 39, ""),
        _ => return None,
    })
}

impl WebDevice {
    /// A screen read (the screen script's answer) as the tree, kept as the last read.
    fn read(&mut self, mut v: Value) -> Result<ScreenTree> {
        let view = &v["view"];
        self.view = (view[0].as_f64().unwrap_or(0.0), view[1].as_f64().unwrap_or(0.0), view[2].as_bool().unwrap_or(false));
        self.add_other_origin_frames(&mut v)?;
        let origin = v["origin"].as_str().unwrap_or_default().to_string();
        let tree = tree_from(v, &origin)?;
        self.last = Some(tree.clone());
        self.read_since_launch = true;
        self.read_at = Some((self.round_trips(), Instant::now()));
        Ok(tree)
    }

    /// The screen script's answer from the page. A Firefox tab between documents can fail it,
    /// the document it went to gone before it answered or the next not there yet: no read then
    /// (null), for the caller to read again.
    fn screen_call(&mut self) -> Result<Value> {
        let r = self.screen_eval(screen_js(self.browser.is_firefox()))?;
        if r.pointer("/result/value").is_some_and(whole_if_missing) {
            self.screen_eval(SCREEN_AS_JSON.as_str())
        } else {
            Ok(r)
        }
    }

    /// One screen read by `expression`: nothing (null) from a Firefox tab between documents.
    fn screen_eval(&mut self, expression: &str) -> Result<Value> {
        match self.page_call("Runtime.evaluate", json!({"expression": expression, "returnByValue": true})) {
            Err(e) if self.browser.is_firefox() && between_documents(&format!("{e:#}")) => Ok(Value::Null),
            r => r,
        }
    }

    /// The mouse moved to a point and pressed there: together, one wait on Chrome.
    fn move_and_press(&mut self, x: i32, y: i32) -> Result<()> {
        let m = "Input.dispatchMouseEvent";
        self.page_calls(&[(m, mouse_params("mouseMoved", x, y, 0)), (m, mouse_params("mousePressed", x, y, 1))])?;
        Ok(())
    }

    fn mouse(&mut self, kind: &str, x: i32, y: i32, clicks: u32) -> Result<()> {
        self.page_call("Input.dispatchMouseEvent", mouse_params(kind, x, y, clicks))?;
        Ok(())
    }

    fn key(&mut self, key: &str, code: &str, vk: u32, text: &str) -> Result<()> {
        let mut down = json!({"type": "keyDown", "key": key, "code": code, "windowsVirtualKeyCode": vk, "nativeVirtualKeyCode": vk});
        if !text.is_empty() {
            down["text"] = json!(text);
            down["unmodifiedText"] = json!(text);
        }
        // Down and up together: one wait a key (Chrome takes a session's calls in order).
        let k = "Input.dispatchKeyEvent";
        self.page_calls(&[(k, down), (k, json!({"type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": vk, "nativeVirtualKeyCode": vk}))])?;
        Ok(())
    }
}

/// A Back's evaluate, answered. A back to a page Chrome kept (its back-forward cache) can be
/// done before the evaluate that asked for it is answered, and Chrome then answers it with
/// "Inspected target navigated or closed": the page went back, so Back is done.
fn went_back(answer: Result<Value>) -> Result<Value> {
    match answer {
        Err(e) if e.to_string().contains("Inspected target navigated or closed") => Ok(json!("back")),
        answer => answer,
    }
}

/// What a Runtime.evaluate reply holds: the page's exception as an error, else the value,
/// moved out of the reply (a screen read's is the whole page: not copied).
pub fn evaluated(mut reply: Value) -> Result<Value> {
    if let Some(e) = reply.get("exceptionDetails") {
        let text = e.pointer("/exception/description").or_else(|| e.get("text")).and_then(Value::as_str).unwrap_or("an exception");
        bail!("the page threw: {text}");
    }
    Ok(reply.pointer_mut("/result/value").map(Value::take).unwrap_or(Value::Null))
}

/// A mouse event's parameters: a move with no button, a press holding the left one.
fn mouse_params(kind: &str, x: i32, y: i32, clicks: u32) -> Value {
    let mut p = json!({"type": kind, "x": x, "y": y, "button": "left", "clickCount": clicks});
    if kind == "mouseMoved" {
        p["button"] = json!("none");
    }
    if kind == "mousePressed" {
        p["buttons"] = json!(1);
    }
    p
}

/// The screen every tab is given: the phone emulated (its size, scale, touch and user agent,
/// Firefox for Android's in Firefox), else the viewport an orientation asked for, else the
/// browser's own window.
fn screen_calls(phone: Option<&Phone>, viewport: Option<(i32, i32)>, firefox: bool) -> Vec<(&'static str, Value)> {
    let mut calls = Vec::new();
    let (w, h) = viewport.or(phone.map(|p| (p.width, p.height))).unwrap_or_default();
    match phone {
        Some(p) => {
            let agent = if firefox { p.firefox_user_agent } else { p.user_agent };
            calls.push(("Emulation.setDeviceMetricsOverride", json!({"width": w, "height": h, "deviceScaleFactor": p.scale, "mobile": true})));
            calls.push(("Emulation.setTouchEmulationEnabled", json!({"enabled": true, "maxTouchPoints": 5})));
            calls.push(("Emulation.setUserAgentOverride", json!({"userAgent": agent, "platform": "Linux armv81"})));
        }
        None if viewport.is_some() => calls.push(("Emulation.setDeviceMetricsOverride", json!({"width": w, "height": h, "deviceScaleFactor": 0, "mobile": false}))),
        None => {}
    }
    calls
}

/// Whether a settle after a tap skips the quiet: with a lookup next, in a desktop Chrome, which
/// answers a click once the page has handled it. Not on a device, where a finger's click comes
/// after the touch is answered, nor over WebDriver (Firefox, Safari), whose click was never
/// measured to come back handled.
fn tap_skips_quiet(tapped: bool, next_reads: bool, on_device: bool, webdriver: bool) -> bool {
    tapped && next_reads && !on_device && !webdriver
}

/// What `--device` names on the web.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// The Chrome installed where virtuoso looks (or VIRTUOSO_CHROME).
    Chrome,
    /// The Firefox installed where virtuoso looks (or VIRTUOSO_FIREFOX), over WebDriver BiDi.
    Firefox,
    /// Safari on the Mac, through safaridriver, over WebDriver classic.
    Safari,
    /// A browser already running, by its WebSocket.
    Attach(String),
    /// A Chrome at this path.
    Path(String),
    /// Chrome on an Android device: the first adb lists, or this serial (`android:<serial>`).
    Android(Option<String>),
}

pub fn target(device: &str) -> Target {
    if device.eq_ignore_ascii_case("chrome") {
        Target::Chrome
    } else if device.eq_ignore_ascii_case("firefox") {
        Target::Firefox
    } else if device.eq_ignore_ascii_case("safari") {
        Target::Safari
    } else if device.eq_ignore_ascii_case("android") {
        Target::Android(None)
    } else if let Some(serial) = device.strip_prefix("android:") {
        Target::Android(Some(serial.to_string()))
    } else if device.starts_with("ws://") {
        Target::Attach(device.to_string())
    } else {
        Target::Path(device.to_string())
    }
}

/// The port a page on this machine is served from (`http://127.0.0.1:4280/...`, `localhost`):
/// what a device reaches it through. Not this machine's page: none.
pub fn local_port(url: &str) -> Option<u16> {
    let (scheme, rest) = url.split_once("://")?;
    let host_port = rest.split(['/', '?', '#']).next()?;
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (host_port, if scheme == "https" { 443 } else { 80 }),
    };
    matches!(host, "127.0.0.1" | "localhost").then_some(port)
}

/// What Chrome's start on a device left there undone: its flags file gone and no debug app, so
/// the browser started later there (by a person, or by another tool) reads no flags of
/// virtuoso's. The same for Chrome and a Chromium build: both read this file, and clearing the
/// debug app names no package. Each step runs whether or not the one before did. The browser
/// itself is left running.
const CHROME_STOP: &str = "rm -f /data/local/tmp/chrome-command-line; am clear-debug-app";

/// Everything a session with a browser on a device set up there undone, through `adb` (adb's
/// arguments: its output): the browser's flags and debug-app setting (`stop`, a shell command:
/// CHROME_STOP or `firefox_android_stop`'s), the reverses, the forward.
fn release_device(adb: &dyn Fn(&[&str]) -> Result<String>, stop: &str, forward: u16, reversed: &[u16]) {
    let _ = adb(&["shell", stop]);
    for p in reversed {
        let _ = adb(&["reverse", "--remove", &format!("tcp:{p}")]);
    }
    let _ = adb(&["forward", "--remove", &format!("tcp:{forward}")]);
}

/// Chrome's DevTools on an Android device, through adb: the forward to its socket, and the
/// reverses that let the device reach pages this machine serves. Undone when it goes.
struct AndroidLink {
    adb: crate::android::Adb,
    /// The adb server, asked directly when it answers (no `adb` started), else `adb` is.
    wire: crate::adb_wire::AdbWire,
    /// What the browser's start left on the device undone (a shell command; see `release_device`).
    stop: String,
    forward: u16,
    reversed: Vec<u16>,
}

impl AndroidLink {
    fn reverse(&mut self, port: u16) -> Result<()> {
        if !self.reversed.contains(&port) {
            self.adb.call_via(&self.wire, &["reverse", &format!("tcp:{port}"), &format!("tcp:{port}")], &|a| self.adb.run(a))?;
            self.reversed.push(port);
        }
        Ok(())
    }
}

impl Drop for AndroidLink {
    fn drop(&mut self) {
        release_device(&|args| self.adb.call_via(&self.wire, args, &|a| self.adb.run(a)), &self.stop, self.forward, &self.reversed);
    }
}

/// The browser app on an Android device: Chrome (`com.android.chrome`), or the package
/// VIRTUOSO_ANDROID_BROWSER names (a Chromium build, `org.chromium.chrome`, or another Chrome
/// channel): each has Chrome's main activity and its DevTools socket.
fn android_browser(var: Option<&str>) -> Result<String> {
    let pkg = var.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("com.android.chrome");
    if !pkg.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_') {
        bail!("VIRTUOSO_ANDROID_BROWSER names a package, not `{pkg}`");
    }
    Ok(pkg.to_string())
}

/// The browser `pkg`'s start on a device, in one shell (each adb shell is a process and a round
/// trip to the device): its flags file (input taken before the first frame shows, and none of
/// Chrome's field-trial experiments, as Playwright and Puppeteer start Chrome: on the emulator's
/// GPU one of those experiments makes that frame late, and until it shows Chrome drops input),
/// it the debug app (so it reads them: Chrome and Chromium
/// both read /data/local/tmp/chrome-command-line then), stopped, and started on a blank page.
/// Any step failing stops the rest, as the shell fails.
fn chrome_start(pkg: &str) -> String {
    format!(
        "echo '_ --disable-fre --no-default-browser-check --no-first-run --allow-pre-commit-input --disable-field-trial-config' > /data/local/tmp/chrome-command-line \
         && am set-debug-app --persistent {pkg} \
         && am force-stop {pkg} \
         && am start -n {pkg}/com.google.android.apps.chrome.Main -d about:blank"
    )
}

/// The browser `pkg` started fresh on the device `adb` runs its commands on (adb's arguments:
/// its output), and its DevTools socket, by its name, forwarded to a port of this machine (adb
/// connects to it only when a connection comes, so before the browser has opened it): that port.
fn start_chrome(pkg: &str, adb: &dyn Fn(&[&str]) -> Result<String>) -> Result<u16> {
    adb(&["shell", &chrome_start(pkg)])?;
    adb(&["forward", "tcp:0", "localabstract:chrome_devtools_remote"])?.trim().parse().map_err(|_| anyhow!("adb forward named no port"))
}

/// How soon the attach to Chrome on a device is tried again: a try is a local connection and
/// adb's to the socket (milliseconds), not a shell.
const ANDROID_ATTACH_RETRY: Duration = Duration::from_millis(20);

/// `attach` tried until it works: Chrome on a device just started opens its DevTools socket a
/// while after, and until it does, adb takes the forwarded connection and closes it. Its last
/// error, after `timeout`.
fn when_listening<T>(timeout: Duration, serial: &str, attach: &dyn Fn() -> Result<T>) -> Result<T> {
    let deadline = Instant::now() + timeout;
    loop {
        match attach() {
            Ok(t) => return Ok(t),
            Err(e) if Instant::now() >= deadline => bail!("Chrome on {serial} did not open its DevTools within {timeout:?}: {e}"),
            Err(_) => std::thread::sleep(ANDROID_ATTACH_RETRY),
        }
    }
}

/// The device a session drives: the serial named, else the first `devices` (adb's list) gives.
fn device_serial(serial: Option<&str>, devices: impl FnOnce() -> Result<Vec<String>>) -> Result<String> {
    match serial {
        Some(s) => Ok(s.to_string()),
        None => devices()?.into_iter().next().ok_or_else(|| anyhow!("no Android device: adb lists none")),
    }
}

/// Chrome (or VIRTUOSO_ANDROID_BROWSER's browser) on the device `serial` (else the first adb
/// lists): started fresh on a blank page (start_chrome), its DevTools socket forwarded to a port
/// of this machine, and attached to.
fn android_chrome(serial: Option<&str>) -> Result<WebDevice> {
    let pkg = android_browser(std::env::var("VIRTUOSO_ANDROID_BROWSER").ok().as_deref())?;
    let serial = device_serial(serial, crate::android::devices)?;
    let adb = crate::android::Adb::new(&serial);
    let wire = crate::adb_wire::AdbWire::local();
    let port = start_chrome(&pkg, &|args| adb.call_via(&wire, args, &|a| adb.run(a)))?;
    // From here a failure drops the link, which removes the forward.
    let link = AndroidLink { adb, wire, stop: CHROME_STOP.to_string(), forward: port, reversed: Vec::new() };
    let mut d = when_listening(LOAD_TIMEOUT, &serial, &|| WebDevice::attach(&format!("ws://127.0.0.1:{port}/devtools/browser")))?;
    d.android = Some(link);
    d.batched_drags = false;
    // Chrome there can drop input for seconds after a load (see `confirm_input`).
    d.confirm_input = true;
    Ok(d)
}

/// Whether the Android browser `pkg` is a Firefox (Firefox for Android, Fenix, its channels: a
/// GeckoView app, driven over WebDriver BiDi) rather than a Chrome.
fn firefox_on_android(pkg: &str) -> bool {
    pkg.starts_with("org.mozilla.")
}

/// Where GeckoView reads the app `pkg`'s configuration from (args, prefs) when it is the debug app.
fn geckoview_config(pkg: &str) -> String {
    format!("/data/local/tmp/{pkg}-geckoview-config.yaml")
}

/// Firefox `pkg`'s start on a device, in one shell: its GeckoView config (the remote agent on
/// `port`, bug 1751369's port written explicitly; only this machine may connect), it the debug app
/// (so a release build reads the file), stopped, and started on a blank page in a tab through its
/// intent receiver (from its home screen, with no tab, a session never answers), with the
/// performance-test extra Mozilla's own perf tests use, which skips the first-run screen (it
/// covered the tab: a 0x0 viewport). Any step failing stops the rest.
fn firefox_android_start(pkg: &str, port: u16) -> String {
    format!(
        "printf 'args:\\n  - --remote-debugging-port={port}\\n  - --remote-allow-hosts=127.0.0.1\\n' > {config} \
         && am set-debug-app --persistent {pkg} \
         && am force-stop {pkg} \
         && {{ n=0; while pidof {pkg} > /dev/null && [ $n -lt 100 ]; do sleep 0.05; n=$((n+1)); done; true; }} \
         && am start -n {pkg}/org.mozilla.fenix.IntentReceiverActivity -a android.intent.action.VIEW -d about:blank --ez performancetest true",
        config = geckoview_config(pkg)
    )
}

/// What Firefox `pkg`'s start on a device left there undone: its config file gone and no debug
/// app. Each step runs whether or not the one before did.
fn firefox_android_stop(pkg: &str) -> String {
    format!("rm -f {}; am clear-debug-app", geckoview_config(pkg))
}

/// Firefox `pkg` started fresh on the device `adb` runs its commands on, its remote agent on the
/// device's `port` forwarded to the same port here: the agent refuses a Host header naming any
/// other port (400), and virtuoso's client sends the URL's own and no Origin (also refused).
fn start_firefox_android(pkg: &str, port: u16, adb: &dyn Fn(&[&str]) -> Result<String>) -> Result<()> {
    adb(&["shell", &firefox_android_start(pkg, port)])?;
    adb(&["forward", &format!("tcp:{port}"), &format!("tcp:{port}")])?;
    Ok(())
}

/// How long Firefox on a device just started is given to open its remote agent before it is
/// started once more (it listened within ~1-4 s on the CI emulator; a relaunch once found none
/// for 30 s).
const FIREFOX_ANDROID_FIRST_WAIT: Duration = Duration::from_secs(12);

/// `attach` tried until it works, for `first`; failing that, Firefox started once more (`restart`)
/// and `attach` tried for `then`. Its last error, saying so, after that.
fn listening_or_started_again<T>(first: Duration, then: Duration, serial: &str, restart: &dyn Fn() -> Result<()>, attach: &dyn Fn() -> Result<T>) -> Result<T> {
    match when_listening(first, serial, attach) {
        Ok(t) => Ok(t),
        Err(_) => {
            restart()?;
            when_listening(then, serial, attach).map_err(|e| anyhow!("Firefox did not listen though started again: {e:#}"))
        }
    }
}

/// A shell describing Firefox `pkg` on a device whose agent did not listen on `port`: its process,
/// what listens on the port (/proc/net/tcp's hex), and Gecko's last lines.
fn firefox_android_state(pkg: &str, port: u16) -> String {
    format!("echo pid: $(pidof {pkg}); grep -i ':{port:04X} ' /proc/net/tcp /proc/net/tcp6; logcat -d -t 400 | grep -E 'Gecko|GeckoView' | tail -15")
}

/// A port free on this machine now: the device's remote agent gets the same number (one fixed
/// port, bug 1754016, could be in use here).
fn free_port() -> Result<u16> {
    crate::ports::free_port()
}

/// The WebDriver BiDi endpoint of Firefox on a device whose agent listens on `port`, forwarded to
/// the same port here.
fn firefox_android_url(port: u16) -> String {
    format!("ws://127.0.0.1:{port}/session")
}

/// Firefox for Android (`pkg`) on the device `serial` (else the first adb lists): started fresh on
/// a blank page (start_firefox_android), and a WebDriver BiDi session opened on it once its remote
/// agent listens.
fn android_firefox(pkg: &str, serial: Option<&str>) -> Result<WebDevice> {
    let serial = device_serial(serial, crate::android::devices)?;
    let adb = crate::android::Adb::new(&serial);
    let port = free_port()?;
    start_firefox_android(pkg, port, &|args| adb.run(args))?;
    // From here a failure drops the link, which removes the forward and the config.
    let link = AndroidLink { adb, wire: crate::adb_wire::AdbWire::local(), stop: firefox_android_stop(pkg), forward: port, reversed: Vec::new() };
    let restart = || link.adb.run(&["shell", &firefox_android_start(pkg, port)]).map(drop);
    let attach = || crate::chrome::Browser::firefox_remote(&firefox_android_url(port));
    let browser = listening_or_started_again(FIREFOX_ANDROID_FIRST_WAIT, LOAD_TIMEOUT, &serial, &restart, &attach)
        .map_err(|e| anyhow!("{e:#}; on the device: {}", link.adb.run(&["shell", &firefox_android_state(pkg, port)]).unwrap_or_default().trim()))?;
    let mut d = WebDevice::on(browser, false)?;
    d.android = Some(link);
    d.batched_drags = false;
    Ok(d)
}

/// A phone a browser emulates: its viewport (CSS pixels), its device pixel ratio, its user agent.
#[derive(Debug, Clone, PartialEq)]
pub struct Phone {
    pub name: &'static str,
    pub width: i32,
    pub height: i32,
    pub scale: f64,
    pub user_agent: &'static str,
    /// Its user agent in Firefox: Firefox for Android's (Chrome's would claim a Chrome).
    pub firefox_user_agent: &'static str,
}

/// The phones `--emulate` knows, as Playwright's device list has them (the benchmark gives
/// every tool these same values).
const PHONES: &[Phone] = &[Phone {
    name: "pixel-7",
    width: 412,
    height: 839,
    scale: 2.625,
    user_agent: "Mozilla/5.0 (Linux; Android 14; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Mobile Safari/537.36",
    firefox_user_agent: "Mozilla/5.0 (Android 14; Mobile; rv:162.0) Gecko/162.0 Firefox/162.0",
}];

/// The phone named (`pixel-7`, or `Pixel 7` as it is written).
pub fn emulation(name: &str) -> Result<Phone> {
    let key = name.trim().to_ascii_lowercase().replace(' ', "-");
    PHONES.iter().find(|p| p.name == key).cloned().ok_or_else(|| {
        anyhow!("no phone called `{name}` to emulate: {}", PHONES.iter().map(|p| p.name).collect::<Vec<_>>().join(", "))
    })
}

/// The browser `--device` names, headless unless VIRTUOSO_HEADED is set (`--headed`), emulating
/// the phone VIRTUOSO_EMULATE names (`--emulate`).
pub fn connect(device: &str) -> Result<WebDevice> {
    let headless = std::env::var_os("VIRTUOSO_HEADED").is_none();
    let phone = std::env::var("VIRTUOSO_EMULATE").ok().filter(|s| !s.is_empty()).map(|n| emulation(&n)).transpose()?;
    connect_as(device, headless, phone)
}

/// The browser `--device` names, headless or not, emulating `phone` if any.
pub fn connect_as(device: &str, headless: bool, phone: Option<Phone>) -> Result<WebDevice> {
    let mut d = match target(device) {
        Target::Chrome => return WebDevice::launch_as(&crate::chrome::find_chrome()?, headless, phone),
        Target::Path(p) => return WebDevice::launch_as(Path::new(&p), headless, phone),
        Target::Firefox => return WebDevice::launch_firefox_as(&crate::firefox::find_firefox()?, headless, phone),
        Target::Safari => WebDevice::launch_safari()?,
        Target::Attach(url) => WebDevice::attach(&url)?,
        Target::Android(serial) => {
            let pkg = android_browser(std::env::var("VIRTUOSO_ANDROID_BROWSER").ok().as_deref())?;
            if firefox_on_android(&pkg) {
                android_firefox(&pkg, serial.as_deref())?
            } else {
                android_chrome(serial.as_deref())?
            }
        }
    };
    if let Some(p) = phone {
        d.emulate(p)?;
    }
    Ok(d)
}

impl Device for WebDevice {
    fn platform(&self) -> &'static str {
        "web"
    }

    fn close(&mut self) -> Option<crate::phases::Phases> {
        self.tell_launch();
        // A Firefox virtuoso launched has no phases line: stopped here, as its drop would a
        // moment later, so its stop is marked when traced (VIRTUOSO_DEBUG).
        if self.firefox.is_some() {
            self.browser.end_firefox();
            crate::phases::Steps::run().mark("firefox stopped");
        }
        // A flow's context needs no disposing: it is only ever made in a Chrome virtuoso
        // launched, which goes, with its throwaway profile and every context in it, right now.
        self.browser.close()
    }

    fn screen(&mut self) -> Result<ScreenTree> {
        self.pump()?;
        if self.dialog.is_none() {
            // One step's last read is the next one's first look: with nothing sent to Chrome
            // since, and no longer ago than a step takes to follow another, it is not read again.
            let held = self.ahead.as_ref().is_some_and(|a| a.screen.is_some() && a.at == self.round_trips());
            if let (false, Some((at, when)), Some(last)) = (held, self.read_at, &self.last) {
                if at == self.round_trips() && when.elapsed() < SAME_LOOK {
                    return Ok(last.clone());
                }
            }
            let settled = self.ahead.as_ref().is_some_and(|a| a.settled && a.screen.is_some() && a.at == self.round_trips());
            let v = match self.take_ahead(|a| a.screen.take()) {
                Some(screen) => {
                    self.settled_read = settled.then(|| self.round_trips());
                    json!({"result": {"value": screen}})
                }
                // While a launch's settle is still to be seen, the read brings the idle check.
                None if self.launch_untold => {
                    let mut r = self.page_call("Runtime.evaluate", json!({"expression": screen_with_idle(self.browser.is_firefox()), "returnByValue": true}))?;
                    // [screen, idle] (null under a dialog, which the read then sees).
                    let pair = r.pointer_mut("/result/value").filter(|v| v.is_array()).map(|v| (v[1].take(), v[0].take()));
                    let (idle, screen) = pair.unwrap_or((Value::Null, Value::Null));
                    self.see_idle(&idle, 0);
                    r["result"]["value"] = self.or_read_whole(screen)?;
                    r
                }
                None => self.screen_call()?,
            };
            if self.dialog.is_none() {
                let mut v = v;
                let mut v = screen_read(v.pointer_mut("/result/value").map(Value::take).unwrap_or(Value::Null));
                // A Firefox tab between documents (one a page has just opened) has none to read:
                // read again shortly, a little while. (Chrome's is taken up with its document.)
                let deadline = Instant::now() + Duration::from_secs(2);
                while self.browser.is_firefox() && !v["nodes"].is_array() && Instant::now() < deadline && self.dialog.is_none() {
                    std::thread::sleep(SETTLE_POLL);
                    let r = self.screen_call()?;
                    v = screen_read(r.pointer("/result/value").cloned().unwrap_or(Value::Null));
                }
                // The new document's dialog, should it have opened one meanwhile.
                if self.dialog.is_none() {
                    return self.read(v);
                }
            }
        }
        Ok(self.screen_with_dialog())
    }

    /// A wait's next look: the page as its next change leaves it, waited for in the page (one
    /// wait on Chrome), where a look every 10 ms read the page every 30 (`SAME_LOOK`) and saw a
    /// change up to 30 ms late. As often as before where no change tells of what the wait is
    /// for: a page with none (a field's value, a style's animation change no DOM) is read after
    /// 30 ms, and so is one whose last change was not it (a ticker's page is not read at every
    /// tick). The first look after a read of another kind is the old one.
    fn screen_after_change(&mut self, current: ScreenTree, wait: Duration) -> Result<ScreenTree> {
        drop(current);
        self.pump()?;
        let at = self.round_trips();
        let watch = self.watch.take().filter(|w| w.0 == at);
        // (A read a settle brought, still to be taken, is the look.)
        let held = self.ahead.as_ref().is_some_and(|a| a.screen.is_some() && a.at == at);
        if self.dialog.is_none() && !held && !self.launch_untold {
            let next = next_expression(wait, watch.map(|w| (w.1, w.2)), screen_js(self.browser.is_firefox()));
            let v = self.page_call("Runtime.evaluate", json!({"expression": next, "returnByValue": true, "awaitPromise": true}));
            if let Ok(Value::Array(mut look)) = v.and_then(evaluated) {
                if let (Some(seq), Some(changed), true) = (look[0].as_u64(), look[1].as_bool(), look.len() == 3) {
                    let screen = self.or_read_whole(look[2].take())?;
                    let tree = self.read(screen_read(screen))?;
                    self.watch = Some((self.round_trips(), seq, changed));
                    return Ok(tree);
                }
            }
            // A dialog opened, the page gone to another, or no tracker in it: the old look.

        }
        std::thread::sleep(wait.min(SETTLE_POLL));
        self.screen()
    }

    /// Read whatever was read a moment ago: a wait's next look, a tap's check that nothing moved.
    fn fresh_screen(&mut self) -> Result<ScreenTree> {
        self.read_at = None;
        self.screen()
    }

    /// The size a read would give (the visual viewport, as the screen script measures it),
    /// asked of the page without reading its elements. Under a dialog, the last read's.
    fn screen_rect(&mut self) -> Result<Rect> {
        self.pump()?;
        let size = if self.dialog.is_none() {
            const SIZE: &str = "[innerWidth, window.visualViewport ? Math.min(innerHeight, Math.round(visualViewport.height)) : innerHeight]";
            let v = self.evaluate(SIZE)?;
            (v[0].as_i64(), v[1].as_i64())
        } else {
            (None, None)
        };
        let (w, h) = match size {
            (Some(w), Some(h)) => (w as i32, h as i32),
            _ => self.last.as_ref().map(|t| (t.width, t.height)).unwrap_or((1280, 800)),
        };
        Ok(Rect { left: 0, top: 0, right: w, bottom: h })
    }

    fn tap(&mut self, x: i32, y: i32) -> Result<()> {
        self.typed = false;
        self.tapped = false;
        self.pump()?;
        if let Some(d) = &self.dialog {
            // A dialog takes every tap: its buttons answer it, the rest of the screen is not live.
            let (w, h) = self.last.as_ref().map(|t| (t.width, t.height)).unwrap_or((1280, 800));
            let buttons = d.buttons();
            let (_, _, _, rects) = dialog_layout(w, h, buttons.len());
            if let Some(((_, accept), _)) = buttons.iter().zip(rects).find(|(_, r)| r.contains(x, y)) {
                return self.answer_dialog(*accept);
            }
            return Ok(());
        }
        self.taps(x, y, 1, Duration::ZERO)
    }

    /// Clicks with a rising click count: two make a double click.
    fn taps(&mut self, x: i32, y: i32, count: u32, interval: Duration) -> Result<()> {
        self.typed = false;
        self.tapped = true;
        self.confirm_input((x, y))?;
        if self.android.is_some() && count <= 1 {
            // Chrome on Android, with a field being typed into: a mouse press takes its focus and
            // the page shifts as the focus goes (the toolbar the field brought back goes again),
            // so the release and its click fall elsewhere. A finger's tap is clicked where it went
            // down: the tap is a touch (placed in the visible part of the page, as the screen is
            // read), done once the page has had its click (Chrome makes it a little after; what
            // comes first can lose it). Not for every tap: after a first one Chrome holds a
            // touch's click some 280 ms (a double tap may follow), and a page that rebuilds
            // itself meanwhile takes the click somewhere else.
            // (Both as the screen the tap was read off had them: no call between that read and
            // the tap, for a page that moves its elements about.)
            let (dx, dy, typing) = self.view;
            if typing {
                const CLICKS: &str = "window.__virtuoso ? __virtuoso.clicks : -1";
                let before = self.evaluate(CLICKS).unwrap_or(Value::Null);
                let t = "Input.dispatchTouchEvent";
                self.page_calls(&[(t, json!({"type": "touchStart", "touchPoints": [{"x": x, "y": y}]})), (t, json!({"type": "touchEnd", "touchPoints": []}))])?;
                let deadline = Instant::now() + Duration::from_millis(600);
                while Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(30));
                    match self.evaluate(CLICKS) {
                        Ok(now) if now != before => break,
                        // A tap that opened another page: its click was had.
                        Err(_) => break,
                        _ => {}
                    }
                }
                return Ok(());
            }
            // Otherwise a mouse tap, its press and release together. A mouse event is placed in
            // the page's own terms, the screen read in its visible part: moved by where that is.
            let (px, py) = (x as f64 + dx, y as f64 + dy);
            let m = "Input.dispatchMouseEvent";
            self.page_calls(&[
                (m, json!({"type": "mouseMoved", "x": px, "y": py, "button": "none"})),
                (m, json!({"type": "mousePressed", "x": px, "y": py, "button": "left", "buttons": 1, "clickCount": 1})),
                (m, json!({"type": "mouseReleased", "x": px, "y": py, "button": "left", "clickCount": 1})),
            ])?;
            return Ok(());
        }
        // The move and each click's press and release go together (Chrome takes them in order):
        // one wait a click, where each alone was a round trip.
        let m = "Input.dispatchMouseEvent";
        let mut batch = vec![(m, mouse_params("mouseMoved", x, y, 0))];
        // Firefox (and Safari) count a double click's clicks within one sequence of WebDriver
        // actions: one send.
        let together = self.browser.is_webdriver();
        for n in 1..=count.max(1) {
            if n > 1 && !together {
                self.page_calls(&batch)?;
                batch.clear();
                std::thread::sleep(interval);
            }
            batch.push((m, mouse_params("mousePressed", x, y, n)));
            batch.push((m, mouse_params("mouseReleased", x, y, n)));
        }
        self.page_calls(&batch)?;
        Ok(())
    }

    /// None: each click's rising count makes it a double (or triple) click whatever the gap.
    fn repeat_tap_interval(&self) -> Duration {
        Duration::ZERO
    }

    fn long_press(&mut self, x: i32, y: i32, ms: u64) -> Result<()> {
        self.typed = false;
        self.tapped = false;
        self.confirm_input((x, y))?;
        self.move_and_press(x, y)?;
        std::thread::sleep(web_long_press(Duration::from_millis(ms)));
        self.mouse("mouseReleased", x, y, 1)
    }

    /// A finger's swipe, as Maestro's web swipe is: it drags what takes pointer drags
    /// (touch-action: none) and scrolls the rest. Lifted still it holds first (no fling);
    /// cancelled, the touch is cancelled where it is. Back once the scroll has landed.
    fn swipe(&mut self, from: (i32, i32), to: (i32, i32), ms: u64, end: Lift) -> Result<()> {
        self.typed = false;
        self.tapped = false;
        // Its start: what a drag's first touch would have hovered, had it been a mouse's.
        self.confirm_input(from)?;
        let touch = |kind: &str, at: Option<(i32, i32)>| json!({"type": kind, "touchPoints": at.map(|(x, y)| vec![json!({"x": x, "y": y})]).unwrap_or_default()});
        let t = "Input.dispatchTouchEvent";
        // Firefox: a touch reaches the page's handlers but scrolls nothing, and its times are
        // Firefox's own. What takes drags is swiped in real time (below); the rest is scrolled
        // as a scroll's drag is, by script. (Some(whether it takes drags) on Firefox.) Safari on
        // the Mac takes no touch at all: its finger is the mouse, and it goes the same way.
        let firefox_drag = if self.browser.is_webdriver() && end != Lift::Cancel { Some(self.takes_drags(from)?.is_some()) } else { None };
        // A swipe takes its time (a scroll's drag, cancelled, need not): a script's scroll is
        // over at once, so the rest is waited.
        let began = Instant::now();
        if end == Lift::Cancel || firefox_drag == Some(false) {
            // A scroll's drag (scrollUntilVisible, scroll) only has to scroll: one move does as
            // far, and its start, move and cancel go together (Chrome takes them in order), one
            // wait for the three where each alone is a ~45 ms round trip.
            if self.android.is_none() {
                // The page's own scroll, by script, of what scrolls where the drag starts, as far
                // as the drag (a finger moving up scrolls the content down): as Selenium's phone
                // port scrolls. A step then costs a frame, where a wheel's answer and its landing
                // took three (a finger's drag two). Pages see a scroll, no wheel or touch.
                let js = format!(
                    "(() => {{ const dx = {}, dy = {};                      for (let e = document.elementFromPoint({}, {}); e; e = e.parentElement) {{                        const cs = getComputedStyle(e), y = /(auto|scroll)/.test(cs.overflowY) && e.scrollHeight > e.clientHeight, x = /(auto|scroll)/.test(cs.overflowX) && e.scrollWidth > e.clientWidth;                        if ((dy && y) || (dx && x)) {{ e.scrollBy({{left: dx, top: dy, behavior: 'instant'}}); return; }} }}                      (document.scrollingElement || document.documentElement).scrollBy({{left: dx, top: dy, behavior: 'instant'}}); }})()",
                    from.0 - to.0,
                    from.1 - to.1,
                    from.0,
                    from.1
                );
                self.evaluate(&js)?;
            } else {
                // A finger's drag has to fit on the screen: a longer one is several drags from
                // the same point, all in one send, landed once. Each drag goes on by the slop
                // Chrome keeps of its first pixels, or the list moves that much short.
                let (w, h) = self.last.as_ref().map(|t| (t.width, t.height)).unwrap_or((i32::MAX, i32::MAX));
                let mut calls = Vec::new();
                for end in finger_drag_ends(from, to, (w, h)) {
                    calls.extend([(t, touch("touchStart", Some(from))), (t, touch("touchMove", Some(end))), (t, touch("touchCancel", None))]);
                }
                self.page_calls(&calls)?;
            }
            if firefox_drag == Some(false) {
                std::thread::sleep(Duration::from_millis(ms).saturating_sub(began.elapsed()));
            }
            return self.land(scroll_frames(self.android.is_some()));
        }
        // A swipe: three moves, in its time, are a swipe to scrollers and drag libraries alike.
        // Each goes at its time, not after the last one's answer (10-30 ms each, added to the
        // swipe's time): Chrome takes a session's events in order. The lift's answer is waited for.
        const STEPS: i32 = 3;
        let step = Duration::from_millis(ms / STEPS as u64);
        // What takes pointer drags where the swipe starts (touch-action: none: a drag library's
        // card, a slider's knob) scrolls nothing, so nothing has to be given the swipe's time to
        // move: its events carry the times of a swipe that long, begun that long ago. Each goes
        // once the page has handled the one before (see below), and the lift's answer is waited
        // for. On a page not yet as old as the swipe is long, the swipe began as long ago as
        // the page allows (an event cannot have happened before its page began: Chrome moves
        // its time up to then), and each of its events goes once its time has come, none ahead
        // of it: the press and the moves already due are handled while the page ages, where the
        // page was first given the rest of the swipe's time with nothing sent (kanban_board's
        // first swipe: 334 ms on a Linux runner, 650-756 on a macOS one).
        let drag_age = if firefox_drag.is_some() { None } else { self.takes_drags(from)? };
        if let Some(age) = drag_age {
            let (wait, lead) = swipe_lead(ms, age);
            std::thread::sleep(wait);
            let start = Instant::now();
            let began = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or_default() - lead.as_secs_f64();
            let at_time = |mut event: Value, i: i32| {
                event["timestamp"] = json!(began + ms as f64 / 1000.0 * i as f64 / STEPS as f64);
                event
            };
            // Each event once the page has handled the one before it (its handler has run, and
            // the two tasks after it in which a page renders what that handler set), not a frame
            // or a fixed gap apart: the event and that wait in one send. (A page with no tracker
            // waits as long as the cap.)
            let calls = self.batched_drags;
            // Counted from the downs and moves the page had before the swipe began.
            let base = json!({"expression": "window.__virtuoso && (__virtuoso.count(), __virtuoso.from = [__virtuoso.downs, __virtuoso.moves])"});
            let handled = |what: &str, n: i32| {
                let k = if what == "downs" { 0 } else { 1 };
                json!({"expression": format!("window.__virtuoso ? __virtuoso.handled('{what}', __virtuoso.from[{k}] + {n}, 200) : null"), "awaitPromise": true})
            };
            // The moves due together go together, once the press has been handled, and the lift
            // once a move has: Chrome hands the page the moves of one frame as one pointermove
            // (its coalesced events the rest), as it does a quick finger's. Moves that go later
            // (a young page's) are counted from what the page had had before them (`again`).
            let gated = |s: &mut Self, events: Vec<Value>, what: &str, again: bool| -> Result<()> {
                if calls {
                    let mut batch = Vec::new();
                    if what == "downs" || again {
                        batch.push(("Runtime.evaluate", base.clone()));
                    }
                    batch.extend(events.into_iter().map(|e| (t, e)));
                    s.page_calls(&batch)?;
                    // A wait of its own: sent with the input, Chrome held it ~100 ms.
                    s.page_call("Runtime.evaluate", handled(what, 1))?;
                } else {
                    for e in events {
                        s.page_call(t, e)?;
                    }
                    s.frames(1)?;
                }
                Ok(())
            };
            gated(self, vec![at_time(touch("touchStart", Some(from)), 0)], "downs", false)?;
            let mut i = 1;
            while i <= STEPS {
                let again = i > 1;
                std::thread::sleep((start + swipe_due(ms, STEPS, i, lead)).saturating_duration_since(Instant::now()));
                let now = Instant::now();
                let mut moves = Vec::new();
                while i <= STEPS && (moves.is_empty() || start + swipe_due(ms, STEPS, i, lead) <= now) {
                    moves.push(at_time(touch("touchMove", Some((from.0 + (to.0 - from.0) * i / STEPS, from.1 + (to.1 - from.1) * i / STEPS))), i));
                    i += 1;
                }
                gated(self, moves, "moves", again)?;
            }
            if end == Lift::Still {
                std::thread::sleep(Duration::from_millis(120));
                self.page_post(t, touch("touchMove", Some(to)))?;
                self.page_call(t, touch("touchEnd", None))?;
            } else {
                // The lift at the swipe's own end, however long its events took to be answered
                // (200 ms on a slow machine, which the page then saw as a swipe that much longer).
                self.page_call(t, at_time(touch("touchEnd", None), STEPS))?;
            }
            // The settle that follows waits for what the drop sets going (its frames and tasks).
            return Ok(());
        }
        let start = Instant::now();
        self.page_post(t, touch("touchStart", Some(from)))?;
        for i in 1..=STEPS {
            let at = (from.0 + (to.0 - from.0) * i / STEPS, from.1 + (to.1 - from.1) * i / STEPS);
            self.page_post(t, touch("touchMove", Some(at)))?;
            std::thread::sleep((start + step * i as u32).saturating_duration_since(Instant::now()));
        }
        if end == Lift::Still {
            std::thread::sleep(Duration::from_millis(120));
            self.page_post(t, touch("touchMove", Some(to)))?;
        }
        self.page_call(t, touch("touchEnd", None))?;
        self.frames(2)
    }

    /// Press, hold, move in steps, release: what follows the pointer follows it.
    fn drag(&mut self, from: (i32, i32), to: (i32, i32), hold_ms: u64, move_ms: u64) -> Result<()> {
        self.typed = false;
        self.tapped = false;
        if self.browser.is_webdriver() {
            // Firefox (and Safari) start no HTML5 drag and drop from WebDriver's input: a draggable element's
            // drag is its drag events, sent in the page (with one DataTransfer, as a browser's).
            let js = format!("({HTML5_DRAG_JS})({}, {}, {}, {})", from.0, from.1, to.0, to.1);
            if self.evaluate(&js)? == json!(true) {
                return Ok(());
            }
            // Anything else follows the pointer: the press, the hold, the move over its time and
            // the release, in one sequence of actions.
            let context = self.page.as_ref().map(|p| p.session.clone()).ok_or_else(|| anyhow!("no page is open: launchApp first"))?;
            let actions = json!([
                {"type": "pointerMove", "x": from.0, "y": from.1, "duration": 0},
                {"type": "pointerDown", "button": 0},
                {"type": "pause", "duration": hold_ms},
                {"type": "pointerMove", "x": from.0 + (to.0 - from.0) / 10, "y": from.1 + (to.1 - from.1) / 10, "duration": 0},
                {"type": "pointerMove", "x": to.0, "y": to.1, "duration": move_ms},
                {"type": "pointerUp", "button": 0},
            ]);
            self.browser.cdp.call(None, "input.performActions", json!({"context": context, "actions": [{"type": "pointer", "id": "mouse", "parameters": {"pointerType": "mouse"}, "actions": actions}]}))?;
            return Ok(());
        }
        const STEPS: i32 = 10;
        self.move_and_press(from.0, from.1)?;
        std::thread::sleep(Duration::from_millis(hold_ms));
        for i in 1..=STEPS {
            let (x, y) = (from.0 + (to.0 - from.0) * i / STEPS, from.1 + (to.1 - from.1) * i / STEPS);
            self.page_call("Input.dispatchMouseEvent", json!({"type": "mouseMoved", "x": x, "y": y, "button": "left", "buttons": 1}))?;
            std::thread::sleep(Duration::from_millis(move_ms / STEPS as u64));
        }
        self.mouse("mouseReleased", to.0, to.1, 1)
    }

    fn press_key(&mut self, key: Key) -> Result<()> {
        // Back leaves the page (history.back() goes later): not typing.
        self.typed = key != Key::Back;
        self.tapped = false;
        self.pump()?;
        if self.dialog.is_some() {
            return match key {
                Key::Enter | Key::DpadCenter => self.answer_dialog(true),
                Key::Escape | Key::Back => self.answer_dialog(false),
                Key::Backspace => self.erase_text(1),
                _ => Ok(()),
            };
        }
        if key == Key::Back {
            // A tab a page opened, with no history of its own: Back closes it and comes back to
            // the tab under it, as in mobile Chrome. Otherwise the page goes back.
            // One evaluate: back, unless this is such a tab (then it answers that it is).
            const BACK: &str = "history.length <= 1 ? 'close' : (history.back(), 'back')";
            if !self.under.is_empty() && went_back(self.evaluate(BACK))? == json!("close") {
                if let Some(p) = self.page.take() {
                    self.browser.cdp.call(None, "Target.closeTarget", json!({"targetId": p.target}))?;
                }
                self.page = self.under.pop();
                // The opener counted the tab it opened as work pending for up to 5 s, so a settle
                // would wait for the browser to tell of it. It was told of, and is now closed: the
                // mark has done its job, and a settle back here does not wait out the rest of it.
                self.evaluate(CLEAR_OPENED)?;
                return Ok(());
            }
            if self.under.is_empty() {
                went_back(self.evaluate("history.back()"))?;
            }
            return Ok(());
        }
        let Some((k, code, vk, text)) = key_event(key) else { bail!("the {key:?} key is not on the web") };
        self.confirm_input(KEYS_CHECKED_AT)?;
        self.key(k, code, vk, text)
    }

    fn input_text(&mut self, text: &str) -> Result<()> {
        self.typed = true;
        self.tapped = false;
        self.pump()?;
        if let Some(d) = &mut self.dialog {
            d.typed.push_str(text);
            return Ok(());
        }
        self.confirm_input(KEYS_CHECKED_AT)?;
        // A key at a time, as a keyboard types (and Maestro's web inputText): a page that moves
        // the focus as each character lands (a code split into boxes) sees each one. All of them
        // in one send, one wait: Chrome hands the page each key in turn, once its handlers have
        // had the one before.
        let k = "Input.dispatchKeyEvent";
        let mut calls = Vec::with_capacity(text.len() * 2);
        for ch in text.chars() {
            let c = if ch == '\n' { "\r".to_string() } else { ch.to_string() };
            calls.push((k, json!({"type": "keyDown", "key": c, "text": c, "unmodifiedText": c})));
            calls.push((k, json!({"type": "keyUp", "key": c})));
        }
        if !calls.is_empty() {
            self.page_calls(&calls)?;
        }
        Ok(())
    }

    fn erase_text(&mut self, chars: usize) -> Result<()> {
        self.typed = true;
        self.tapped = false;
        self.pump()?;
        if let Some(d) = &mut self.dialog {
            for _ in 0..chars {
                d.typed.pop();
            }
            return Ok(());
        }
        self.confirm_input(KEYS_CHECKED_AT)?;
        // Each Backspace's down and up, all in one send (Chrome takes them in turn).
        let k = "Input.dispatchKeyEvent";
        let key = |kind: &str| json!({"type": kind, "key": "Backspace", "code": "Backspace", "windowsVirtualKeyCode": 8, "nativeVirtualKeyCode": 8});
        let calls: Vec<(&str, Value)> = (0..chars).flat_map(|_| [(k, key("keyDown")), (k, key("keyUp"))]).collect();
        if !calls.is_empty() {
            self.page_calls(&calls)?;
        }
        Ok(())
    }

    fn next_step_types(&mut self, types: bool) {
        self.next_types = types;
    }

    fn next_step_reads(&mut self, reads: bool) {
        self.next_reads = reads;
    }

    fn next_step_expects(&mut self, text: Option<&str>) {
        self.expects = text.map(String::from);
    }

    fn next_step_expects_id(&mut self, id: Option<&str>) {
        self.expects_id = id.map(String::from);
    }

    /// A screen a settle held still on, with nothing sent to Chrome since: tapped at once.
    /// Otherwise read afresh for the caller to check.
    /// A check that the page takes input that had to wait has it read afresh too: the element
    /// may have moved while it waited (see `confirm_input`).
    fn tap_if_unchanged(&mut self, screen: &ScreenTree, x: i32, y: i32) -> Result<Option<ScreenTree>> {
        let _ = screen;
        let held = self.settled_read.take() == Some(self.round_trips());
        if self.confirm_input((x, y))? {
            return Ok(Some(self.fresh_screen()?));
        }
        if held {
            self.tap(x, y)?;
            return Ok(None);
        }
        Ok(Some(self.fresh_screen()?))
    }

    fn mark(&mut self) -> Result<()> {
        self.typed = false;
        self.tapped = false;
        self.pump()?;
        if self.dialog.is_none() {
            self.page_call("Runtime.evaluate", json!({"expression": "window.__virtuoso && window.__virtuoso.mark()"}))?;
        }
        Ok(())
    }

    /// The tracker waits for requests, short timers and animations whatever the quiet: a
    /// scroll's drags need no quiet of their own (a virtualized list re-renders at each).
    fn scrolls_any_distance(&self) -> bool {
        true
    }

    /// Chrome on a device takes a step as finger drags from its start (see `finger_drag_ends`),
    /// each moving the page `drag_reach` at most; elsewhere the page's own scroll goes any distance.
    fn wheel_drag_reach(&self, from: (i32, i32), down: bool) -> Option<i32> {
        self.android.as_ref().and(self.last.as_ref()).and_then(|t| drag_reach(from.1, if down { -1 } else { 1 }, t.height))
    }

    fn scroll_quiet(&self) -> Duration {
        Duration::ZERO
    }

    /// Once the page's scrolls have stopped (no scroll for SCROLL_STILL_FOR and two of its
    /// frames, or SCROLL_STILL_CAP on): whether there were any since the screen was read after
    /// the drag. One round trip, and only after a drag that could leave the page moving
    /// (`wait_scrolls`). Frames alone were not enough: a coast that dropped frames (headless-shell
    /// on a Linux runner, 8dd83a4) went two without a scroll and was taken for still.
    fn scroll_still(&mut self) -> Result<bool> {
        let Some(base) = self.scroll_base.take() else { return Ok(false) };
        let js = format!(
            "new Promise(r => {{ const v = window.__virtuoso; if (!v) return r(false); const end = performance.now() + {cap}; let seen = v.scrolls, calm = 0, last = performance.now();              const f = () => {{ const now = performance.now(); if (v.scrolls !== seen) {{ seen = v.scrolls; calm = 0; last = now; }} else calm++;                if ((calm >= 2 && now - last >= {quiet}) || now > end) r(v.scrolls !== {base}); else requestAnimationFrame(f); }};              requestAnimationFrame(f); }})",
            cap = SCROLL_STILL_CAP.as_millis(),
            quiet = SCROLL_STILL_FOR.as_millis()
        );
        Ok(self.evaluate(&js)?.as_bool().unwrap_or(false))
    }

    /// Back once the page has been still for `no_change` (see `still`), or at `timeout`.
    /// Typing with typing or a lookup next waits for no quiet: Chrome hands the page its keys in
    /// order, each handled before the next, so only the work they started (requests, timers,
    /// animations) is waited for; a lookup polls for what it wants itself. So does a tap with a
    /// lookup next in a desktop Chrome, which answers a click once the page has handled it (not
    /// Firefox or Safari).
    fn settle(&mut self, no_change: Duration, timeout: Duration) -> Result<Settled> {
        // Typing with typing or a lookup next: the page has handled each key before the next
        // goes, and a lookup polls for what it wants itself.
        let typing_on = std::mem::take(&mut self.typed) && (self.next_types || self.next_reads);
        // A tap with a lookup next, likewise (see `tap_skips_quiet`).
        let on_device = self.android.is_some() || self.as_device;
        let tap_then_look = tap_skips_quiet(std::mem::take(&mut self.tapped), self.next_reads, on_device, self.browser.is_webdriver());
        let no_change = if typing_on || tap_then_look { Duration::ZERO } else { no_change.min(web_quiet(on_device)) };
        // In Chrome on a device, a quiet still to wait out may be cut short once what the next
        // step waits for newly shows (see `settle_hint`): not straight after a launch.
        let hint_on = on_device && !self.browser.is_webdriver() && !no_change.is_zero() && self.read_since_launch;
        let hint = if hint_on { settle_hint(self.expects.as_deref(), self.expects_id.as_deref(), self.last.as_ref()) } else { "null, null".to_string() };
        let deadline = Instant::now() + timeout;
        let mut changed = false;
        loop {
            self.pump()?;
            if self.dialog.is_some() {
                // The page is held by its dialog: the screen will not change until it is answered.
                return Ok(Settled { changed: true, timed_out: false });
            }
            // A tab just opened still on its blank first document is not still: its page is
            // waited for (as the page that opened it would have waited, up to OPENED_WAIT).
            if self.opening.as_ref().is_some_and(|(_, at)| at.elapsed() < OPENED_WAIT) && Instant::now() < deadline {
                changed = true;
                let left = deadline.saturating_duration_since(Instant::now()).min(SETTLE_POLL * 10);
                if let Some(e) = self.browser.cdp.next_event(left)? {
                    self.on_event(&e)?;
                }
                continue;
            }
            self.opening = None;
            // No sleep on the host first, just after input: the page measures the quiet from the
            // input as it reached it (its listeners mark every press, key and click), and waits
            // the rest out itself. A host sleep oversleeps on a busy machine (a 10 ms one took
            // 45-65 ms on the CI Mac), and a tap there took ~72 ms against ~16 ms elsewhere.
            // The page waits until it is still itself (`until`), one round trip a stretch of up
            // to UNTIL_STRETCH, bringing the screen it held still on when a lookup is next. A
            // read during a navigation can find no page context: the page is not still yet.
            let (state, hit) = match self.take_ahead(|a| a.state.take()) {
                Some(state) => (state, false),
                None => self.wait_in_page(no_change, deadline.saturating_duration_since(Instant::now()).min(UNTIL_STRETCH), &hint),
            };
            if self.launch_untold {
                self.see_idle(&state, 5);
            }
            let (quiet, c) = still(&state, no_change);
            changed |= c || state.is_null();
            // The page ends on the hint only once it has changed since the action.
            if quiet || hit {
                return Ok(Settled { changed, timed_out: false });
            }
            if Instant::now() >= deadline {
                return Ok(Settled { changed, timed_out: true });
            }
            if state.is_null() {
                // No tracker yet (a document still coming): looked for again shortly.
                std::thread::sleep(SETTLE_POLL);
            }
        }
    }

    fn screenshot(&mut self) -> Result<Vec<u8>> {
        let r = self.page_call("Page.captureScreenshot", json!({"format": "png"}))?;
        Ok(crate::websocket::base64_decode(r["data"].as_str().unwrap_or_default()))
    }

    /// Chrome's screencast, its frames kept until stop_recording makes them a video (ffmpeg).
    fn start_recording(&mut self, path: &Path) -> Result<()> {
        if self.recording.is_some() {
            bail!("a recording is already running");
        }
        let frames = std::env::temp_dir().join(format!("virtuoso-frames-{}-{}", std::process::id(), Instant::now().elapsed().as_nanos()));
        std::fs::create_dir_all(&frames)?;
        self.recording = Some(Recording { path: path.to_path_buf(), frames, count: 0, started: Instant::now() });
        self.page_call("Page.startScreencast", json!({"format": "jpeg", "quality": 70}))?;
        Ok(())
    }

    fn stop_recording(&mut self) -> Result<()> {
        let _ = self.page_call("Page.stopScreencast", json!({}));
        let r = self.recording.take().ok_or_else(|| anyhow!("no recording is running"))?;
        let fps = (r.count.max(1) as f64 / r.started.elapsed().as_secs_f64().max(0.1)).clamp(1.0, 30.0);
        let made = std::process::Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error", "-framerate", &format!("{fps:.2}"), "-i"])
            .arg(r.frames.join("%06d.jpg"))
            .args(["-vf", "pad=ceil(iw/2)*2:ceil(ih/2)*2", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
            .arg(&r.path)
            .status();
        let _ = std::fs::remove_dir_all(&r.frames);
        match made {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => bail!("ffmpeg could not make the recording ({s})"),
            Err(_) => bail!("a recording on the web needs ffmpeg on the PATH"),
        }
    }

    fn set_location(&mut self, lat: f64, lon: f64) -> Result<()> {
        let origin = self.evaluate("location.origin")?;
        self.set_permission(json!({"permission": {"name": "geolocation"}, "setting": "granted", "origin": origin}))?;
        self.page_call("Emulation.setGeolocationOverride", json!({"latitude": lat, "longitude": lon, "accuracy": 1}))?;
        Ok(())
    }

    /// For the site `app` is on: allow, deny or unset (ask again) each permission named.
    fn set_permissions(&mut self, app: &str, perms: &[(String, String)]) -> Result<()> {
        let origin = origin(app)?;
        for (name, value) in perms {
            let setting = match value.as_str() {
                "allow" => "granted",
                "deny" => "denied",
                _ => "prompt",
            };
            let names: Vec<&str> = if name == "all" { vec!["geolocation", "camera", "microphone", "notifications", "clipboard-read", "midi"] } else { permission_name(name).into_iter().collect() };
            for n in names {
                self.set_permission(json!({"permission": {"name": n}, "setting": setting, "origin": origin}))?;
            }
        }
        Ok(())
    }

    fn set_dark_mode(&mut self, on: Option<bool>) -> Result<()> {
        let value = match on {
            Some(true) => "dark",
            Some(false) => "light",
            None => "",
        };
        self.page_call("Emulation.setEmulatedMedia", json!({"features": [{"name": "prefers-color-scheme", "value": value}]}))?;
        Ok(())
    }

    fn dark_mode(&mut self) -> Result<bool> {
        Ok(self.evaluate("matchMedia('(prefers-color-scheme: dark)').matches")? == json!(true))
    }

    /// Offline (Some(true)) or back online: the page's network, as airplane mode takes a phone's.
    fn set_airplane_mode(&mut self, on: Option<bool>) -> Result<()> {
        self.page_call("Network.enable", json!({}))?;
        let offline = on.unwrap_or(false);
        self.page_call("Network.emulateNetworkConditions", json!({"offline": offline, "latency": 0, "downloadThroughput": -1, "uploadThroughput": -1}))?;
        Ok(())
    }

    /// The viewport turned: portrait taller than wide, landscape wider than tall.
    fn set_orientation(&mut self, o: crate::device::Orientation) -> Result<()> {
        use crate::device::Orientation::*;
        let size = self.evaluate("[innerWidth, innerHeight]")?;
        let (w, h) = (size[0].as_i64().unwrap_or(1280) as i32, size[1].as_i64().unwrap_or(800) as i32);
        let (long, short) = (w.max(h), w.min(h));
        let (w, h) = if matches!(o, Portrait | UpsideDown) { (short, long) } else { (long, short) };
        self.viewport = Some((w, h));
        let screen = self.screen_calls();
        self.page_calls(&screen)?;
        Ok(())
    }

    fn open_link(&mut self, link: &str, _app: Option<&str>, _browser: bool) -> Result<()> {
        if self.page.is_none() {
            self.open_page()?;
        }
        self.navigate(link)
    }

    /// A desktop page has no keyboard to wait for, or to put away.
    fn await_keyboard(&mut self, _wait: Duration, _poll: Duration) -> Result<()> {
        Ok(())
    }

    fn hide_keyboard(&mut self) -> Result<()> {
        Ok(())
    }

    fn launch_app(&mut self, app: &str, opts: &LaunchOptions) -> Result<()> {
        // A Firefox stuck (see `browser_stuck`: seen on Windows runners, where a new tab never
        // had a document in it however long it was waited for, nor did the next) is started
        // afresh, and the launch made once more there. Only a Firefox virtuoso launched can be:
        // any other's failed launch is its failure, as it is.
        if self.firefox.is_none() {
            return self.launch_once(app, opts);
        }
        with_one_restart(|again| {
            if again {
                eprintln!("{}", restart_notice(opts.clear_state));
                self.restart_browser()?;
            }
            self.launch_once(app, opts)
        })
    }

    fn stop_app(&mut self, _app: &str) -> Result<()> {
        self.dialog = None;
        self.last = None;
        // A Chrome virtuoso launched has no tabs but the flow's: closing the last would end the
        // browser's session (its session cookies with it). The next page's blank tab is opened
        // first, as the tab Chrome started with was kept before it was the first page's.
        if self.launched && self.spare.is_none() && (self.page.is_some() || !self.under.is_empty()) {
            let t = self.browser.cdp.call(None, "Target.createTarget", json!({"url": "about:blank"}))?;
            self.spare = t["targetId"].as_str().map(String::from);
            self.known.extend(self.spare.clone());
        }
        for p in self.under.drain(..).chain(self.page.take()).collect::<Vec<_>>() {
            // A tab the page closed itself is gone already.
            let _ = self.browser.cdp.call(None, "Target.closeTarget", json!({"targetId": p.target}));
        }
        Ok(())
    }

    fn clear_state(&mut self, app: &str) -> Result<()> {
        let origin = origin(app)?;
        // On a page's session: the browser's own answers it with an internal error.
        if self.page.is_none() {
            self.open_page()?;
        }
        // A new profile no page has been to: nothing stored to forget.
        if self.been_nowhere {
            return Ok(());
        }
        if self.browser.is_webdriver() {
            // WebDriver (BiDi and classic) clears cookies alone: the rest of what the site stored is cleared
            // from a page of its own origin (a path the site has no page for), before the flow's
            // page loads.
            // A dialog that page opens (a "not found" alert) is dismissed, and the clearing is
            // made only on the site's own origin: one that sends the page to another site is not
            // that site's storage to clear. Sent away, the site's own first page is tried.
            let mut cleared = false;
            for page in [".virtuoso-clear-state", ""] {
                self.navigate(&format!("{origin}/{page}"))?;
                self.dismiss_dialogs()?;
                cleared = self.evaluate(&format!("{CLEAR_SITE_JS}({})", json!(origin)))? != json!(false);
                self.dismiss_dialogs()?;
                if cleared {
                    break;
                }
            }
            if !cleared {
                eprintln!("clearState: {origin}'s pages went to another site: what it stored in the browser was not cleared, only its cookies");
            }
        }
        self.page_call("Storage.clearDataForOrigin", json!({"origin": origin, "storageTypes": "all"}))?;
        Ok(())
    }
}

/// A draggable element's HTML5 drag and drop, from (fx, fy) to (tx, ty), as its events: true if
/// something draggable was there to drag.
const HTML5_DRAG_JS: &str = "(fx, fy, tx, ty) => { const at = document.elementFromPoint(fx, fy); const src = at && at.closest('[draggable=\"true\"]'); if (!src) return false; const to = document.elementFromPoint(tx, ty) || document.body; const dt = new DataTransfer(); const fire = (el, type, x, y) => el.dispatchEvent(new DragEvent(type, {bubbles: true, cancelable: true, composed: true, dataTransfer: dt, clientX: x, clientY: y})); fire(src, 'dragstart', fx, fy); fire(to, 'dragenter', tx, ty); fire(to, 'dragover', tx, ty); fire(to, 'drop', tx, ty); fire(src, 'dragend', tx, ty); return true; }";

/// What a site keeps in the browser besides cookies (its storage, databases, caches and service
/// workers), cleared from one of its own pages: called with the site's origin, true once cleared,
/// false on a page of another origin (nothing cleared there).
const CLEAR_SITE_JS: &str = "(async (origin) => { if (location.origin !== origin) return false; try { localStorage.clear(); sessionStorage.clear(); } catch (e) {} if (self.indexedDB && indexedDB.databases) for (const d of await indexedDB.databases()) await new Promise(r => { const q = indexedDB.deleteDatabase(d.name); q.onsuccess = q.onerror = q.onblocked = () => r(); }); if (self.caches) for (const k of await caches.keys()) await caches.delete(k); if (navigator.serviceWorker) for (const w of await navigator.serviceWorker.getRegistrations()) await w.unregister(); return true; })";

#[cfg(test)]
mod tests {
    use super::*;

    /// What Firefox says when a call on a tab finds no document in it within its own 100 ms
    /// (a busy machine's new tab, its content process still starting): the tab is not gone.
    const NOT_READY: &str = "could not open http://127.0.0.1:1/x: no such frame: DiscardedBrowsingContextError: BrowsingContext does no longer exist";

    #[test]
    fn a_tab_firefox_has_no_document_in_yet_is_not_ready_and_one_it_cannot_find_is_gone() {
        assert!(tab_not_ready(NOT_READY));
        assert!(!tab_not_ready("no such frame: Browsing context with id 7 not found"));
        assert!(!tab_not_ready("no such frame: DiscardedBrowsingContextError: Unable to find a BrowsingContext for id \"7\""));
        assert!(!tab_not_ready("could not open http://x/: net::ERR_CONNECTION_REFUSED"));
    }

    /// A launch in a stuck browser: when_tab_ready's answer for a tab that never had a document.
    fn stuck() -> anyhow::Error {
        anyhow!("{NOT_READY}").context("the tab was still not ready after 5s")
    }

    #[test]
    fn a_browser_is_stuck_when_a_tab_it_made_never_had_a_document_in_it() {
        assert!(browser_stuck(&stuck()));
        assert!(browser_stuck(&anyhow!("{NOT_READY}")));
        // The same stuck browser, met by other calls of a launch: a new tab's own browser gone
        // from under it, and a call it never answers.
        assert!(browser_stuck(&anyhow!("Emulation.setDeviceMetricsOverride: unknown error: TypeError: can't access property \"clientHeight\", browser is null")));
        assert!(browser_stuck(&anyhow!("Chrome did not answer Page.navigate within 30s")));
        assert!(!browser_stuck(&anyhow!("could not open http://x/: net::ERR_CONNECTION_REFUSED")));
        assert!(!browser_stuck(&anyhow!("http://x/ did not finish loading within 30s")));
    }

    #[test]
    fn a_launch_in_a_stuck_browser_is_made_again_once_in_a_browser_started_afresh() {
        let mut calls = Vec::new();
        let r = with_one_restart(|again| {
            calls.push(again);
            if again { Ok("launched") } else { Err(stuck()) }
        });
        assert_eq!(r.unwrap(), "launched");
        assert_eq!(calls, [false, true], "the second launch is the one after a restart");
    }

    #[test]
    fn a_firefox_stuck_at_its_start_is_started_once_more() {
        // Seen on Windows runners: a Firefox that never answered its session's subscribe. The
        // first start's failure drops it (its processes stopped) before the second start.
        let mut starts = 0;
        let r = start_firefox(|| {
            starts += 1;
            if starts == 1 { bail!("Chrome did not answer session.subscribe within 30s") } else { Ok("started") }
        });
        assert_eq!(r.unwrap(), "started");
        assert_eq!(starts, 2);
        // Failing some other way (no Firefox there): once, as it is.
        let mut starts = 0;
        let r: Result<()> = start_firefox(|| {
            starts += 1;
            bail!("Firefox did not open its WebDriver BiDi port within 30s")
        });
        assert_eq!(r.unwrap_err().to_string(), "Firefox did not open its WebDriver BiDi port within 30s");
        assert_eq!(starts, 1);
    }

    #[test]
    fn a_launch_that_works_or_fails_otherwise_is_made_once() {
        let mut calls = 0;
        assert_eq!(with_one_restart(|_| { calls += 1; Ok(7) }).unwrap(), 7);
        let r: Result<()> = with_one_restart(|_| { calls += 1; bail!("could not open http://x/: net::ERR_CONNECTION_REFUSED") });
        assert!(r.unwrap_err().to_string().contains("REFUSED"));
        assert_eq!(calls, 2, "one call each");
    }

    #[test]
    fn a_browser_stuck_again_after_its_restart_says_so_and_is_not_restarted_again() {
        let mut calls = Vec::new();
        let r: Result<()> = with_one_restart(|again| {
            calls.push(again);
            Err(stuck())
        });
        let e = format!("{:#}", r.unwrap_err());
        assert!(e.contains("stuck again after a restart") && e.contains("DiscardedBrowsingContextError"), "{e}");
        assert_eq!(calls, [false, true], "one restart at most");
        // The restarted browser failing some other way: that failure, as it is.
        let r: Result<()> = with_one_restart(|again| if again { bail!("Firefox did not open its WebDriver BiDi port within 30s") } else { Err(stuck()) });
        assert_eq!(r.unwrap_err().to_string(), "Firefox did not open its WebDriver BiDi port within 30s");
    }

    #[test]
    fn a_call_on_a_tab_not_yet_ready_is_made_again_on_that_tab_until_it_is() {
        let mut tries = 0;
        let r = when_tab_ready(Duration::from_secs(5), Duration::ZERO, || {
            tries += 1;
            if tries < 4 {
                bail!("{NOT_READY}")
            }
            Ok(tries)
        });
        assert_eq!(r.unwrap(), 4);
    }

    #[test]
    fn any_other_failure_is_the_calls_answer_at_once() {
        let mut tries = 0;
        let r: Result<()> = when_tab_ready(Duration::from_secs(5), Duration::ZERO, || {
            tries += 1;
            bail!("could not open http://x/: net::ERR_CONNECTION_REFUSED")
        });
        assert!(r.unwrap_err().to_string().contains("REFUSED"));
        assert_eq!(tries, 1);
    }

    #[test]
    fn a_tab_never_ready_fails_once_the_wait_is_up_saying_how_long_it_waited() {
        let start = Instant::now();
        let mut tries = 0;
        let r: Result<()> = when_tab_ready(Duration::from_millis(60), Duration::from_millis(10), || {
            tries += 1;
            bail!("{NOT_READY}")
        });
        let e = format!("{:#}", r.unwrap_err());
        assert!(e.contains("DiscardedBrowsingContextError") && e.contains("not ready"), "{e}");
        assert!(tries > 1 && start.elapsed() >= Duration::from_millis(60), "{tries} tries in {:?}", start.elapsed());
    }

    /// A scripted Firefox whose evaluates `evaluate` answers (by how many came before), every
    /// other call as a working one does, with tab `tab` the page.
    fn firefox_on(evaluate: impl FnMut(&Value, usize) -> Vec<Value> + Send + 'static) -> WebDevice {
        let mut evaluate = evaluate;
        let mut n = 0;
        let mut d = crate::scripted::device(true, Box::new(move |m| {
            if m["method"] == "Runtime.evaluate" {
                n += 1;
                return evaluate(m, n - 1);
            }
            vec![crate::scripted::usual(m)]
        }));
        d.page = Some(Page { target: "tab".into(), session: "tab".into() });
        d
    }

    /// A dialog the page in tab `tab` opened.
    fn dialog_opened(message: &str) -> Value {
        json!({"method": "Page.javascriptDialogOpening", "sessionId": "tab", "params": {"type": "alert", "message": message}})
    }

    #[test]
    fn a_firefox_read_of_a_tab_between_documents_is_the_dialog_its_new_page_opened() {
        // The first read finds no document; the next is held up by the new page's alert.
        let mut d = firefox_on(|m, n| if n == 0 { vec![crate::scripted::reply(m, json!({"result": {"value": null}}))] } else { vec![dialog_opened("Welcome")] });
        let s = d.screen().unwrap();
        assert!(s.elements.iter().any(|e| e.text == "Welcome"), "the dialog: {:?}", s.elements.iter().map(|e| &e.text).collect::<Vec<_>>());
    }

    #[test]
    fn a_firefox_read_of_a_tab_between_documents_is_made_again_after_its_frame_went() {
        // The document the read went to went before it answered: read again, from the next.
        let mut d = firefox_on(|m, n| match n {
            0 => vec![crate::scripted::reply(m, json!({"result": {"value": null}}))],
            1 => vec![json!({"id": m["id"], "error": {"message": "unknown error: AbortError: Actor 'MessageHandlerFrame' destroyed before query 'MessageHandlerFrameParent:sendCommand' was resolved"}})],
            2 => vec![json!({"id": m["id"], "error": {"message": format!("no such frame: {NOT_READY}")}})],
            _ => vec![crate::scripted::reply(m, json!({"result": {"value": "{\"w\": 320, \"h\": 200, \"nodes\": []}"}}))],
        });
        let s = d.screen().unwrap();
        assert_eq!((s.width, s.height), (320, 200));
        // Any other failure is the read's.
        let mut d = firefox_on(|m, _| vec![json!({"id": m["id"], "error": {"message": "invalid argument: no"}})]);
        assert!(d.screen().unwrap_err().to_string().contains("invalid argument"));
    }

    /// The news that the tab the page opened (`tab`, still on its blank first document) has loaded.
    fn opened_tab_loaded(d: &mut WebDevice) -> Result<()> {
        d.opening = Some(("tab".into(), Instant::now()));
        d.on_event(&json!({"method": "Page.loadEventFired", "sessionId": "tab", "params": {}}))
    }

    #[test]
    fn a_tab_the_page_opened_that_loads_with_a_dialog_has_it_on_the_screen_and_fails_no_step() {
        // Making sure of the tracker there: held up by the page's dialog, the dialog is the screen.
        let mut d = firefox_on(|_, _| vec![dialog_opened("Hello from the popup")]);
        opened_tab_loaded(&mut d).unwrap();
        assert_eq!(d.dialog.as_ref().map(|d| d.message.as_str()), Some("Hello from the popup"));
        // Failing there (the page gone on to another document) fails nothing: its preload script
        // has the tracker in its next.
        let mut d = firefox_on(|m, _| vec![json!({"id": m["id"], "error": {"message": "no such frame: gone"}})]);
        opened_tab_loaded(&mut d).unwrap();
        assert!(d.opening.is_none());
    }

    #[test]
    fn a_tab_the_page_opened_that_loads_under_a_dialog_is_sent_no_script() {
        let mut d = firefox_on(|m, _| vec![crate::scripted::usual(m)]);
        d.dialog = Some(Dialog { kind: "alert".into(), message: "Hi".into(), typed: String::new() });
        let before = d.round_trips();
        opened_tab_loaded(&mut d).unwrap();
        assert_eq!(d.round_trips(), before, "the page runs no script under its dialog");
    }

    #[test]
    fn a_tab_the_page_opened_that_safari_closed_clears_the_openers_mark_for_it() {
        // Safari's Back in a tab a link or window.open made goes back to the page that opened it,
        // the tab closed by Safari: the opener's mark for the tab has done its job, as when Back
        // closes the tab here.
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = sent.clone();
        let mut d = crate::scripted::safari_device(Box::new(move |m| {
            seen.lock().unwrap().push((m["sessionId"].clone(), m["params"]["expression"].clone()));
            vec![crate::scripted::usual(m)]
        }));
        d.under.push(Page { target: "first".into(), session: "first".into() });
        d.page = Some(Page { target: "tab".into(), session: "tab".into() });
        d.on_event(&json!({"method": "Target.detachedFromTarget", "params": {"sessionId": "tab", "targetId": "tab"}})).unwrap();
        assert_eq!(d.page.as_ref().map(|p| p.target.as_str()), Some("first"));
        assert!(sent.lock().unwrap().contains(&(json!("first"), json!(CLEAR_OPENED))), "{:?}", sent.lock().unwrap());
    }

    #[test]
    fn a_tab_the_page_opened_in_safari_is_waited_for_until_its_page_has_loaded() {
        // Safari tells not what a new tab holds (blank until its page answers): its page is
        // waited for, as Firefox's blank one is (the transport tells of its load).
        let mut d = crate::scripted::safari_device(Box::new(|m| vec![crate::scripted::usual(m)]));
        d.page = Some(Page { target: "first".into(), session: "first".into() });
        d.on_event(&json!({"method": "Target.targetCreated", "params": {"targetInfo": {"targetId": "tab", "type": "page", "url": ""}}})).unwrap();
        assert_eq!(d.page.as_ref().map(|p| p.target.as_str()), Some("tab"));
        assert_eq!(d.opening.as_ref().map(|(s, _)| s.as_str()), Some("tab"));
    }

    /// A browser whose new tab `tab` cannot be scripted yet: its scripts answer "no such window".
    fn new_tab_not_scriptable(m: &Value) -> Vec<Value> {
        if m["method"] == "Runtime.evaluate" && m["sessionId"] == "tab" {
            return vec![json!({"id": m["id"], "error": {"message": "no such window"}})];
        }
        vec![crate::scripted::usual(m)]
    }

    #[test]
    fn a_tab_the_page_opened_in_safari_that_cannot_be_scripted_yet_is_waited_for_and_fails_no_step() {
        // Safari lists a new tab before it can be switched to: the tracker goes in once its page
        // has loaded (the transport keeps looking at it, and tells of the load).
        let mut d = crate::scripted::safari_device(Box::new(new_tab_not_scriptable));
        d.page = Some(Page { target: "first".into(), session: "first".into() });
        d.on_event(&json!({"method": "Target.targetCreated", "params": {"targetInfo": {"targetId": "tab", "type": "page", "url": ""}}})).unwrap();
        assert_eq!(d.page.as_ref().map(|p| p.target.as_str()), Some("tab"));
        assert_eq!(d.opening.as_ref().map(|(s, _)| s.as_str()), Some("tab"));
        assert_eq!(d.under.len(), 1);
    }

    #[test]
    fn a_tab_the_page_opened_in_chrome_that_cannot_be_scripted_fails_the_step_as_before() {
        let mut d = crate::scripted::device(false, Box::new(new_tab_not_scriptable));
        d.page = Some(Page { target: "first".into(), session: "first".into() });
        let e = d.on_event(&json!({"method": "Target.targetCreated", "params": {"targetInfo": {"targetId": "tab", "type": "page", "url": ""}}})).unwrap_err();
        assert!(e.to_string().contains("no such window"), "{e}");
    }

    #[test]
    fn a_restart_under_a_launch_that_keeps_stored_state_warns_it_is_gone() {
        assert_eq!(restart_notice(true), "the browser was stuck: restarted");
        let n = restart_notice(false);
        assert!(n.starts_with("WARNING: the browser was stuck: restarted") && n.contains("cookies and storage"), "{n}");
    }

    #[test]
    fn a_permission_the_flow_sets_is_kept_once_for_a_browser_started_afresh() {
        let mut d = firefox_on(|m, _| vec![crate::scripted::usual(m)]);
        let allow = |v: &str| vec![("location".to_string(), v.to_string())];
        d.set_permissions("http://a.example/", &allow("allow")).unwrap();
        d.set_permissions("http://a.example/x", &allow("deny")).unwrap();
        d.set_permissions("http://b.example/", &allow("allow")).unwrap();
        let kept: Vec<(Value, Value)> = d.granted.iter().map(|g| (g["origin"].clone(), g["setting"].clone())).collect();
        assert_eq!(kept, [(json!("http://a.example"), json!("denied")), (json!("http://b.example"), json!("granted"))]);
    }

    #[test]
    fn a_navigation_tells_how_often_it_was_asked_when_it_was_answered_and_when_it_loaded() {
        let n = Navigation { tries: 1, answered: Duration::from_micros(12_000), loaded: Some(Duration::from_micros(340_500)) };
        assert_eq!(n.describe("http://x/"), "http://x/ answered in 12.0 ms (1 try), loaded 340.5 ms after");
        let n = Navigation { tries: 3, answered: Duration::from_millis(40), loaded: None };
        assert_eq!(n.describe("http://x/"), "http://x/ answered in 40.0 ms (3 tries), not loaded");
    }

    #[test]
    fn a_waits_look_waits_for_a_change_its_cap_and_its_floor_as_the_look_before_went() {
        let ms = Duration::from_millis;
        let call = |wait, after| {
            let e = next_expression(ms(wait), after, screen_js(false));
            let args = e.split("v.next(").nth(1).unwrap().split(')').next().unwrap().to_string();
            (e.contains("was = null === null ? v.seq : null"), args)
        };
        // After a read of another kind: a poll's 10 ms (or less, at the wait's end), then the read.
        assert_eq!(call(200, None), (true, "10, was, 10".to_string()));
        assert_eq!(call(4, None), (true, "4, was, 4".to_string()));
        // After a look at a page that had not changed: its next change at once, or 30 ms.
        assert_eq!(call(200, Some((7, false))), (false, "30, was, 0".to_string()));
        assert!(next_expression(ms(200), Some((7, false)), screen_js(false)).contains("was = 7 === null ? v.seq : 7"));
        // After one that had (and not to what the wait is for): no sooner than 30 ms on.
        assert_eq!(call(200, Some((7, true))), (false, "30, was, 30".to_string()));
        assert_eq!(call(12, Some((7, true))), (false, "12, was, 12".to_string()));
    }

    #[test]
    fn a_long_finger_drag_is_several_from_the_same_point_each_going_on_by_the_slop() {
        // virtualized_table on a Pixel 7: an 824 px step from the box's middle (y 391) is three
        // drags, each as long and 15 px more.
        assert_eq!(finger_drag_ends((206, 391), (206, 391 - 824), (412, 839)), [(206, 102), (206, 101), (206, 101)]);
        assert_eq!(finger_drag_ends((206, 391), (206, 491), (412, 839)), [(206, 506)]);
        // A drag past the screen's edge is held a pixel inside it.
        assert_eq!(finger_drag_ends((206, 391), (206, 4), (412, 839)), [(206, 1)]);
    }

    #[test]
    fn a_finger_drag_reaches_as_far_as_its_end_can_go_less_the_slop() {
        assert_eq!(drag_reach(391, -1, 839), Some(375), "up from y 391: to y 1, less 15");
        assert_eq!(drag_reach(391, 1, 839), Some(432), "down: to y 838, less 15");
        assert_eq!(drag_reach(16, -1, 839), None, "no room");
    }

    #[test]
    fn a_step_of_whole_reaches_is_that_many_drags_each_moving_the_page_its_reach() {
        // What the runner rounds a wheel step to: k drags, none held at the edge, so the page
        // moves the whole step.
        for (from, d) in [(391, -1), (391, 1), (600, -1), (120, 1)] {
            let reach = drag_reach(from, d, 839).unwrap();
            for k in 1..=4 {
                let ends = finger_drag_ends((206, from), (206, from + d * k * reach), (412, 839));
                assert_eq!(ends.len() as i32, k, "{k} reaches from {from}");
                for end in ends {
                    assert_eq!((end.1 - from).abs() - TOUCH_SLOP, reach, "{k} reaches from {from}: {end:?}");
                }
            }
        }
    }

    #[test]
    fn a_swipes_events_whose_times_have_come_go_at_once_on_a_young_page() {
        let ms = |n| Duration::from_millis(n);
        // A page older than the swipe is long: the whole swipe is in its past, as before.
        assert_eq!(swipe_lead(400, ms(405)), (Duration::ZERO, ms(400)));
        assert_eq!(swipe_lead(400, ms(9000)), (Duration::ZERO, ms(400)));
        // A younger one: all of its age but the 5 ms kept clear of its beginning.
        assert_eq!(swipe_lead(400, ms(105)), (Duration::ZERO, ms(100)));
        assert_eq!(swipe_lead(400, ms(404)), (Duration::ZERO, ms(399)));
        // One just begun is given those 5 ms first.
        assert_eq!(swipe_lead(400, ms(2)), (ms(3), Duration::ZERO));
        assert_eq!(swipe_lead(400, ms(5)), (Duration::ZERO, Duration::ZERO));
        // When each of a swipe's three moves is due, from its press: at once what is past.
        let due = |lead| (1..=3).map(|i| swipe_due(400, 3, i, ms(lead)).as_millis()).collect::<Vec<_>>();
        assert_eq!(due(400), [0, 0, 0]);
        assert_eq!(due(100), [33, 166, 300]);
        assert_eq!(due(0), [133, 266, 400]);
        assert_eq!(due(200), [0, 66, 200]);
    }

    #[test]
    fn an_aborted_navigation_goes_again_at_once_while_it_has_tries_left() {
        assert_eq!(navigate_again("net::ERR_ABORTED", 1), Some(Duration::ZERO));
        assert_eq!(navigate_again("net::ERR_ABORTED", NAVIGATE_TRIES - 1), Some(Duration::ZERO));
        assert_eq!(navigate_again("net::ERR_ABORTED", NAVIGATE_TRIES), None);
    }

    #[test]
    fn a_navigation_the_machine_had_no_socket_for_goes_again_after_a_growing_wait() {
        // Windows runners, many tests in, briefly run out of socket buffers: the page load fails
        // with net::ERR_NO_BUFFER_SPACE (run 45997999433), not the page being wrong.
        for e in ["net::ERR_NO_BUFFER_SPACE", "net::ERR_INSUFFICIENT_RESOURCES", "net::ERR_ADDRESS_IN_USE"] {
            let waits: Vec<_> = (1..SOCKET_TRIES).map(|t| navigate_again(e, t).unwrap_or_else(|| panic!("{e} on try {t} goes again"))).collect();
            assert_eq!(waits[0], SOCKET_BACKOFF, "{e}");
            assert!(waits.windows(2).all(|w| w[1] > w[0]), "{e}: each wait longer than the last: {waits:?}");
            assert!(waits.iter().sum::<Duration>() <= Duration::from_secs(5), "{e}: a few seconds in all: {waits:?}");
            assert_eq!(navigate_again(e, SOCKET_TRIES), None, "{e}: not past its last try");
        }
    }

    #[test]
    fn a_navigation_that_really_failed_fails_at_once() {
        for e in ["net::ERR_CONNECTION_REFUSED", "net::ERR_NAME_NOT_RESOLVED", "net::ERR_INVALID_URL", "net::ERR_FILE_NOT_FOUND", "net::ERR_CERT_AUTHORITY_INVALID"] {
            assert_eq!(navigate_again(e, 1), None, "{e}");
        }
    }

    #[test]
    fn a_launch_line_gives_each_phase_in_ms_to_a_tenth_and_how_the_idle_check_ended() {
        let ms = |n: u64| Duration::from_micros(n);
        let navigation = Navigation { tries: 1, answered: ms(40_200), loaded: Some(ms(120_000)) };
        let l = LaunchSplit { attach: Some(ms(3_100)), setup: Some(ms(2_000)), navigation, settle: Some((ms(1_400), false)) };
        assert_eq!(l.line(), "launch: attach 3.1 ms, set-up 2.0 ms, navigate answered 40.2 ms (1 try), load 120.0 ms, settle 1.4 ms (quiet)");
        let capped = LaunchSplit { settle: Some((ms(500_300), true)), ..l.clone() };
        assert!(capped.line().ends_with(", settle 500.3 ms (capped)"), "{}", capped.line());
        // The page kept (stopApp: false), a dialog holding its load, no settle seen before the next launch.
        let kept = LaunchSplit { attach: None, setup: None, navigation: Navigation { tries: 2, answered: ms(9_000), loaded: None }, settle: None };
        assert_eq!(kept.line(), "launch: attach none, set-up none, navigate answered 9.0 ms (2 tries), load not fired, settle unseen");
    }

    #[test]
    fn an_emulated_phone_names_the_chrome_the_benchmark_pins_and_the_benchmark_gives_every_tool_the_same() {
        // Every tool is given bench/web/phones.json's user agent; virtuoso's own must match it,
        // and both must name the major version of the Chrome for Testing the benchmark runs.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
        let pin = |name: &str| {
            let workflow = std::fs::read_to_string(root.join(".github").join("workflows").join(name)).unwrap();
            workflow.lines().find_map(|l| l.trim().strip_prefix("CHROME_VERSION: ").map(|v| v.trim_matches('"').to_string())).unwrap_or_else(|| panic!("CHROME_VERSION in {name}"))
        };
        let pinned = pin("web-bench.yml");
        assert_eq!(pin("web.yml"), pinned, "the headless shell's web tests run the Chrome for Testing the benchmark drives");
        let major = pinned.split('.').next().unwrap();
        let ua = emulation("pixel-7").unwrap().user_agent;
        assert!(ua.contains(&format!("Chrome/{major}.0.0.0")), "the Pixel 7 user agent names Chrome {major} (pinned {pinned}): {ua}");
        let phones = std::fs::read_to_string(root.join("bench").join("web").join("phones.json")).unwrap();
        assert!(phones.contains(ua), "bench/web/phones.json gives the other tools the same user agent: {ua}");
    }

    #[test]
    fn a_phone_firefox_emulates_names_firefox_for_android_of_the_version_the_tests_pin() {
        // Firefox as a phone is Firefox for Android, not Chrome dressed as it: its own user agent,
        // naming the Firefox the web tests run, which is the one the benchmark drives.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
        let workflow = |name: &str| std::fs::read_to_string(root.join(".github").join("workflows").join(name)).unwrap();
        let pin = |name: &str, key: &str| workflow(name).lines().find_map(|l| l.trim().strip_prefix(key).map(|v| v.trim_matches('"').to_string())).unwrap_or_else(|| panic!("{key} in {name}"));
        let pinned = pin("web.yml", "firefox-version: ");
        assert_eq!(pinned, pin("web-bench.yml", "FIREFOX_VERSION: "), "the web tests run the Firefox the benchmark drives");
        assert_eq!(pinned, pin("coverage.yml", "firefox-version: "), "coverage runs the Firefox the web tests run");
        let major = pinned.split('.').next().unwrap();
        let ua = emulation("pixel-7").unwrap().firefox_user_agent;
        assert_eq!(ua, format!("Mozilla/5.0 (Android 14; Mobile; rv:{major}.0) Gecko/{major}.0 Firefox/{major}.0"));
    }

    #[test]
    fn a_phone_in_firefox_is_given_firefox_for_androids_user_agent_and_in_chrome_chromes() {
        let p = emulation("pixel-7").unwrap();
        let agent = |firefox| screen_calls(Some(&p), None, firefox).into_iter().find(|(m, _)| *m == "Emulation.setUserAgentOverride").map(|(_, v)| v["userAgent"].clone());
        assert_eq!(agent(true), Some(json!(p.firefox_user_agent)));
        assert_eq!(agent(false), Some(json!(p.user_agent)));
        // Its size and scale either way; a desktop's viewport has neither touch nor a user agent.
        let size = &screen_calls(Some(&p), None, true)[0];
        assert_eq!(size, &("Emulation.setDeviceMetricsOverride", json!({"width": 412, "height": 839, "deviceScaleFactor": 2.625, "mobile": true})));
        assert_eq!(screen_calls(None, Some((800, 600)), true).len(), 1);
        assert!(screen_calls(None, None, false).is_empty());
    }

    #[test]
    fn a_phone_to_emulate_is_known_by_name_and_an_unknown_one_says_which_are() {
        let p = emulation("pixel-7").unwrap();
        assert_eq!((p.width, p.height), (412, 839));
        assert!(p.user_agent.contains("Pixel 7") && p.user_agent.contains("Mobile"), "{}", p.user_agent);
        assert!(p.scale > 2.0);
        assert_eq!(emulation("Pixel 7").unwrap().width, 412, "as its name is written");
        let e = emulation("nokia-3310").unwrap_err().to_string();
        assert!(e.contains("pixel-7"), "{e}");
    }

    #[test]
    fn the_scripts_go_into_the_binary_without_comments_or_indentation() {
        for js in [SCREEN_JS, TRACKER_JS, tracker_js(true)] {
            assert!(js.lines().all(|l| !l.trim_start().starts_with("//")), "a comment line in {js:.80}");
            assert!(js.lines().all(|l| !l.starts_with(' ')), "an indented line in {js:.80}");
            assert!(js.contains("window") || js.contains("document"), "the script itself is there");
        }
    }

    #[test]
    fn still_means_quiet_long_enough_nothing_pending_and_loaded() {
        let ms = Duration::from_millis;
        assert_eq!(still(&json!([250.0, 0, 0, false, true]), ms(200)), (true, false));
        assert_eq!(still(&json!([250.0, 0, 0, true, true]), ms(200)), (true, true), "changed since the mark");
        assert!(!still(&json!([150.0, 0, 0, false, true]), ms(200)).0, "not quiet long enough");
        assert!(!still(&json!([900.0, 1, 0, false, true]), ms(200)).0, "a request in flight");
        assert!(!still(&json!([900.0, 0, 2, false, true]), ms(200)).0, "an animation running");
        assert!(!still(&json!([900.0, 0, 0, false, false]), ms(200)).0, "still loading");
        assert_eq!(still(&Value::Null, ms(200)), (false, false), "no tracker yet");
    }

    #[test]
    fn an_evaluation_is_its_value_or_the_pages_exception() {
        let value = json!({"result": {"type": "object", "value": {"nodes": [[0, 1, 2, 3, 4, "Hi"]]}}});
        assert_eq!(evaluated(value).unwrap(), json!({"nodes": [[0, 1, 2, 3, 4, "Hi"]]}));
        assert_eq!(evaluated(json!({"result": {"type": "undefined"}})).unwrap(), Value::Null);
        let thrown = json!({"result": {}, "exceptionDetails": {"text": "Uncaught", "exception": {"description": "TypeError: x is not a function"}}});
        assert_eq!(evaluated(thrown).unwrap_err().to_string(), "the page threw: TypeError: x is not a function");
        let bare = json!({"exceptionDetails": {"text": "Uncaught SyntaxError"}});
        assert_eq!(evaluated(bare).unwrap_err().to_string(), "the page threw: Uncaught SyntaxError");
    }

    #[test]
    fn a_back_whose_page_is_gone_before_chrome_answers_has_gone_back() {
        // history.back() to a page Chrome kept (its back-forward cache) can be done before the
        // evaluate that asked for it is answered: Chrome answers it with this error instead
        // (seen on the headless shell in CI). The page went back: that is Back done.
        let gone = || Err(anyhow!("Runtime.evaluate: Inspected target navigated or closed"));
        assert_eq!(went_back(gone()).unwrap(), json!("back"));
        assert_eq!(went_back(Ok(json!("close"))).unwrap(), json!("close"), "a tab to close is answered as one");
        assert_eq!(went_back(Ok(json!("back"))).unwrap(), json!("back"));
        let other = went_back(Err(anyhow!("Runtime.evaluate: Cannot find context with specified id")));
        assert!(other.unwrap_err().to_string().contains("Cannot find context"), "any other error is still one");
    }

    #[test]
    fn a_desktop_chrome_reads_a_scroll_one_frame_after_its_drag_and_chrome_on_a_device_two() {
        // Read with no frame at all, the table was still moving and the tap missed what it saw.
        assert_eq!(scroll_frames(false), 1);
        assert_eq!(scroll_frames(true), 2);
    }

    #[test]
    fn a_busy_page_is_looked_at_every_10_ms() {
        // A settle sees the work end within 10 ms of it (it looks in the page: no round trip).
        assert_eq!(SETTLE_POLL, Duration::from_millis(10));
    }

    #[test]
    fn a_long_press_holds_520_ms_at_most_past_the_500_a_page_takes_for_one() {
        assert_eq!(web_long_press(Duration::from_millis(1000)), Duration::from_millis(520));
        assert_eq!(web_long_press(Duration::from_millis(510)), Duration::from_millis(510));
    }

    #[test]
    fn a_desktop_chrome_settles_after_10_ms_of_quiet_and_chrome_on_a_device_after_100() {
        // On a desktop the tracker sees requests, short timers and animations as they happen,
        // and the intervals an action starts (a ticker is work pending, not quiet between its
        // ticks); Chrome on a device (an emulator's) is slower to show what an action set going.
        assert_eq!(web_quiet(false), Duration::from_millis(10));
        assert_eq!(web_quiet(true), Duration::from_millis(100));
    }

    #[test]
    fn firefox_reads_call_the_screen_read_each_page_was_given_and_chrome_sends_it_whole() {
        // Firefox: the tracker its pages are given carries the screen read, defined once a
        // document; each read calls it by name (0 where the page has it not, then read whole).
        let ms = Duration::from_millis;
        assert_eq!(tracker_js(false), TRACKER_JS, "Chrome's tracker as it was");
        let given = tracker_js(true);
        assert!(given.starts_with(TRACKER_JS) && given.contains(SCREEN_JS), "{given:.80}");
        assert_eq!(screen_js(false), SCREEN_AS_JSON.as_str(), "Chrome's read sent whole");
        assert_eq!(screen_with_idle(false), SCREEN_WITH_IDLE.as_str());
        let firefox = [
            screen_js(true).to_string(),
            screen_with_idle(true).to_string(),
            until_expression(ms(30), ms(2000), "null, null", Some(screen_js(true))),
            next_expression(ms(200), None, screen_js(true)),
            land_expression(2, screen_js(true)),
        ];
        for e in firefox {
            assert!(!e.contains(SCREEN_JS), "no screen source sent: {e:.120}");
            assert!(e.contains("__virtuoso.screenJson()"), "{e}");
        }
        assert!(land_expression(2, screen_js(false)).contains(SCREEN_JS), "Chrome's land reads whole");
        assert!(whole_if_missing(&json!(0)), "a page without it");
        assert!(!whole_if_missing(&json!("{}")));
        assert!(!whole_if_missing(&Value::Null), "a read under a dialog, or none");
    }

    #[test]
    fn a_settle_waits_in_the_page_its_quiet_its_stretch_and_its_poll_with_the_screen_only_when_asked() {
        let ms = Duration::from_millis;
        let with = until_expression(ms(30), ms(2000), "null, null", Some(screen_js(false)));
        assert!(with.contains("__virtuoso.until(30, 2000, 10, null, null)"), "{with}");
        assert!(with.contains(SCREEN_JS), "the screen, once still, for the lookup next");
        let without = until_expression(ms(0), ms(500), "\"Done\", null", None);
        assert!(without.contains("__virtuoso.until(0, 500, 10, \"Done\", null)"), "{without}");
        assert!(!without.contains(SCREEN_JS), "no screen read with no lookup next");
    }

    #[test]
    fn a_device_name_is_chrome_a_browser_to_attach_to_or_a_browsers_path() {
        assert_eq!(target("chrome"), Target::Chrome);
        assert_eq!(target("Chrome"), Target::Chrome);
        assert_eq!(target("ws://127.0.0.1:9222/devtools/browser/x"), Target::Attach("ws://127.0.0.1:9222/devtools/browser/x".into()));
        assert_eq!(target("/opt/chrome/chrome"), Target::Path("/opt/chrome/chrome".into()));
    }

    #[test]
    fn safari_names_the_macs_safari_through_safaridriver() {
        assert_eq!(target("safari"), Target::Safari);
        assert_eq!(target("Safari"), Target::Safari);
    }

    #[test]
    fn firefox_names_the_firefox_installed_where_virtuoso_looks() {
        assert_eq!(target("firefox"), Target::Firefox);
        assert_eq!(target("Firefox"), Target::Firefox);
    }

    #[test]
    fn android_names_chrome_on_a_device_the_first_one_or_by_serial() {
        assert_eq!(target("android"), Target::Android(None));
        assert_eq!(target("Android"), Target::Android(None));
        assert_eq!(target("android:emulator-5554"), Target::Android(Some("emulator-5554".into())));
    }

    /// A stand-in adb for starting Chrome: every call's arguments kept, the forward answered with
    /// a port.
    #[derive(Default)]
    struct FakeAdb {
        calls: std::cell::RefCell<Vec<String>>,
    }

    impl FakeAdb {
        fn run(&self, args: &[&str]) -> Result<String> {
            self.calls.borrow_mut().push(args.join(" "));
            Ok(if args[0] == "forward" { "40123\n".to_string() } else { String::new() })
        }
    }

    #[test]
    fn chrome_on_a_device_is_started_fresh_and_its_devtools_socket_forwarded() {
        let adb = FakeAdb::default();
        let port = start_chrome("com.android.chrome", &|args| adb.run(args)).unwrap();
        assert_eq!(port, 40123);
        let calls = adb.calls.into_inner();
        let all = calls.join("\n");
        let at = |s: &str| all.find(s).unwrap_or_else(|| panic!("{s} not asked: {all}"));
        assert!(at("chrome-command-line") < at("set-debug-app") && at("set-debug-app") < at("force-stop") && at("force-stop") < at("am start"), "{all}");
        assert!(all.contains("am start -n com.android.chrome/com.google.android.apps.chrome.Main -d about:blank"), "{all}");
        // Forwarded to the socket by its name.
        assert_eq!(calls.last().unwrap(), "forward tcp:0 localabstract:chrome_devtools_remote");
    }

    #[test]
    fn chrome_starts_in_one_adb_shell() {
        // Each adb shell is a process and a round trip to the device (four took ~0.97 s on the
        // emulator, one ~0.55 s), and each varies.
        let adb = FakeAdb::default();
        start_chrome("com.android.chrome", &|args| adb.run(args)).unwrap();
        let calls = adb.calls.into_inner();
        let first = &calls[0];
        let at = |s: &str| first.find(s).unwrap_or_else(|| panic!("{s} not in the first shell: {calls:?}"));
        assert!(at("chrome-command-line") < at("set-debug-app") && at("set-debug-app") < at("force-stop") && at("force-stop") < at("am start"), "{first}");
        assert!(!calls[1..].iter().any(|c| c.contains("chrome-command-line") || c.contains("am ")), "{calls:?}");
    }

    #[test]
    fn chrome_on_a_device_leaves_no_flags_file_or_debug_app_when_it_goes() {
        // Chrome's flags file and its being the debug app stay on the device otherwise: every
        // later start of Chrome there, by a person or another tool, would read virtuoso's flags.
        let adb = FakeAdb::default();
        release_device(&|args| adb.run(args), CHROME_STOP, 40123, &[4280, 4281]);
        let calls = adb.calls.into_inner();
        let undo = calls.iter().find(|c| c.starts_with("shell ")).unwrap_or_else(|| panic!("no shell: {calls:?}"));
        assert!(undo.contains("rm -f /data/local/tmp/chrome-command-line"), "{undo}");
        assert!(undo.contains("am clear-debug-app"), "{undo}");
        assert!(!undo.contains("&&"), "the debug app cleared even if the file is gone: {undo}");
        // The forward and the reverses go too, as before.
        for c in ["reverse --remove tcp:4280", "reverse --remove tcp:4281", "forward --remove tcp:40123"] {
            assert!(calls.iter().any(|x| x == c), "{c}: {calls:?}");
        }
        assert_eq!(calls.len(), 4, "one shell: {calls:?}");
    }

    /// A fake adb server: every request it is sent, each answered OKAY (a shell protocol shell
    /// with exit status 0 too), on `connections` connections.
    fn fake_adb_server(connections: usize) -> (u16, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{Read, Write};
        let l = crate::ports::listener().unwrap();
        let port = l.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let mut seen = Vec::new();
            // Those that come within 5 s: a request made through `adb` instead never does.
            l.set_nonblocking(true).unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            for _ in 0..connections {
                let mut s = loop {
                    match l.accept() {
                        Ok((s, _)) => break s,
                        Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
                        Err(_) => return seen,
                    }
                };
                s.set_nonblocking(false).unwrap();
                loop {
                    let mut len = [0u8; 4];
                    if s.read_exact(&mut len).is_err() {
                        break;
                    }
                    let mut req = vec![0u8; usize::from_str_radix(std::str::from_utf8(&len).unwrap(), 16).unwrap()];
                    s.read_exact(&mut req).unwrap();
                    let req = String::from_utf8(req).unwrap();
                    seen.push(req.clone());
                    if req.starts_with("host:transport:") {
                        s.write_all(b"OKAY").unwrap();
                        continue;
                    }
                    if req.starts_with("shell,v2,") {
                        s.write_all(b"OKAY\x03\x01\0\0\0\0").unwrap();
                        let _ = s.shutdown(std::net::Shutdown::Write);
                        let _ = std::io::copy(&mut s, &mut std::io::sink());
                    } else {
                        s.write_all(b"OKAYOKAY").unwrap();
                    }
                    break;
                }
            }
            seen
        });
        (port, h)
    }

    #[test]
    fn chrome_on_a_devices_reverse_and_teardown_go_through_the_adb_servers_socket() {
        // Each through `adb` is a process started (10-40 ms on a loaded runner).
        let (port, server) = fake_adb_server(4);
        let mut link = AndroidLink { adb: crate::android::Adb::new("emulator-5554"), wire: crate::adb_wire::AdbWire::at(port), stop: CHROME_STOP.to_string(), forward: 40123, reversed: Vec::new() };
        link.reverse(4280).unwrap();
        drop(link);
        let seen = server.join().unwrap();
        let services: Vec<&String> = seen.iter().filter(|r| !r.starts_with("host:transport:")).collect();
        assert_eq!(services[0], "reverse:forward:tcp:4280;tcp:4280");
        assert!(services[1].starts_with("shell,v2,") && services[1].ends_with(&format!("raw:{CHROME_STOP}")), "{seen:?}");
        assert_eq!(services[2], "reverse:killforward:tcp:4280");
        assert_eq!(services[3], "host-serial:emulator-5554:killforward:tcp:40123");
    }

    #[test]
    fn chrome_is_not_looked_for_in_the_devices_socket_list() {
        // The forward is to the socket by its name, made before Chrome has it: the attach
        // retries until it answers, not a shell reading /proc/net/unix (and sleeping) per try.
        let adb = FakeAdb::default();
        start_chrome("com.android.chrome", &|args| adb.run(args)).unwrap();
        let calls = adb.calls.into_inner();
        assert_eq!(calls.len(), 2, "{calls:?}");
        assert_eq!(calls[1], "forward tcp:0 localabstract:chrome_devtools_remote");
    }

    #[test]
    fn the_attach_to_chrome_on_a_device_is_tried_until_it_answers() {
        let tries = std::cell::Cell::new(0);
        let started = Instant::now();
        let got = when_listening(Duration::from_secs(5), "emulator-5554", &|| {
            tries.set(tries.get() + 1);
            if tries.get() < 4 { Err(anyhow!("the connection closed during the upgrade")) } else { Ok(7) }
        });
        assert_eq!(got.unwrap(), 7);
        assert_eq!(tries.get(), 4);
        // Tried again soon: three waits between tries, far less than a 200 ms poll each.
        assert!(started.elapsed() < Duration::from_millis(500), "{:?}", started.elapsed());
    }

    #[test]
    fn chrome_on_a_device_that_never_answers_is_an_error_naming_it() {
        let e = when_listening::<()>(Duration::from_millis(60), "emulator-5554", &|| Err(anyhow!("refused"))).unwrap_err().to_string();
        assert!(e.contains("emulator-5554") && e.contains("refused"), "{e}");
    }

    #[test]
    fn a_forward_that_names_no_port_is_an_error() {
        let adb = |args: &[&str]| Ok(if args[0] == "forward" { "no".to_string() } else { String::new() });
        assert!(start_chrome("com.android.chrome", &adb).unwrap_err().to_string().contains("named no port"));
    }

    #[test]
    fn on_android_the_browser_is_chrome_unless_virtuoso_android_browser_names_another_package() {
        assert_eq!(android_browser(None).unwrap(), "com.android.chrome");
        assert_eq!(android_browser(Some("")).unwrap(), "com.android.chrome");
        assert_eq!(android_browser(Some(" org.chromium.chrome ")).unwrap(), "org.chromium.chrome");
        assert_eq!(android_browser(Some("com.chrome.beta")).unwrap(), "com.chrome.beta");
        // A package name and nothing else: it goes into a device shell command.
        let e = android_browser(Some("x; reboot")).unwrap_err().to_string();
        assert!(e.contains("VIRTUOSO_ANDROID_BROWSER"), "{e}");
    }

    #[test]
    fn a_mozilla_package_on_android_is_firefox_driven_over_bidi() {
        assert!(firefox_on_android("org.mozilla.firefox"));
        assert!(firefox_on_android("org.mozilla.fenix"));
        assert!(firefox_on_android("org.mozilla.firefox_beta"));
        assert!(!firefox_on_android("com.android.chrome"));
        assert!(!firefox_on_android("org.chromium.chrome"));
    }

    #[test]
    fn firefox_on_a_device_starts_in_one_shell_reading_its_config_as_the_debug_app_on_a_tab() {
        // GeckoView reads /data/local/tmp/<package>-geckoview-config.yaml when the app is the debug
        // app (a release build too); its remote agent listens on the port the args name (bug
        // 1751369: written explicitly). Started on a page through the intent receiver: from its
        // home screen (no tab) a session never answered; the performance-test extra skips the
        // first-run screen that covers the tab (run 46230082531: a 0x0 viewport under it).
        let adb = FakeAdb::default();
        start_firefox_android("org.mozilla.firefox", 9555, &|args| adb.run(args)).unwrap();
        let calls = adb.calls.into_inner();
        let first = &calls[0];
        let at = |s: &str| first.find(s).unwrap_or_else(|| panic!("{s} not in the first shell: {calls:?}"));
        assert!(first.contains("> /data/local/tmp/org.mozilla.firefox-geckoview-config.yaml"), "{first}");
        assert!(first.contains("--remote-debugging-port=9555"), "{first}");
        assert!(at("geckoview-config.yaml") < at("set-debug-app --persistent org.mozilla.firefox"), "{first}");
        assert!(at("set-debug-app") < at("am force-stop org.mozilla.firefox") && at("force-stop") < at("am start"), "{first}");
        assert!(
            first.contains("am start -n org.mozilla.firefox/org.mozilla.fenix.IntentReceiverActivity -a android.intent.action.VIEW -d about:blank --ez performancetest true"),
            "{first}"
        );
        // The same port on both sides: the remote agent refuses a Host naming another (400).
        assert_eq!(calls[1], "forward tcp:9555 tcp:9555");
        assert_eq!(calls.len(), 2, "{calls:?}");
    }

    #[test]
    fn firefox_on_a_device_is_started_only_once_the_one_before_is_gone() {
        // A relaunch right after a session (#168's emulator job, twice): the start found no agent
        // listening for 30 s. The old Firefox is waited out (a bounded wait) before the new start,
        // so the start is a cold one that reads the new config.
        let adb = FakeAdb::default();
        start_firefox_android("org.mozilla.firefox", 9555, &|args| adb.run(args)).unwrap();
        let first = &adb.calls.borrow()[0];
        let at = |s: &str| first.find(s).unwrap_or_else(|| panic!("{s} not in the first shell: {first}"));
        assert!(at("am force-stop") < at("pidof org.mozilla.firefox") && at("pidof org.mozilla.firefox") < at("am start"), "{first}");
    }

    #[test]
    fn firefox_on_a_device_whose_agent_never_listens_is_started_once_more() {
        let restarts = std::cell::Cell::new(0);
        let tries = std::cell::Cell::new(0);
        let got = listening_or_started_again(Duration::from_millis(60), Duration::from_secs(5), "emulator-5554", &|| {
            restarts.set(restarts.get() + 1);
            Ok(())
        }, &|| {
            tries.set(tries.get() + 1);
            if restarts.get() == 0 { Err(anyhow!("the browser refused the WebSocket upgrade: ")) } else { Ok(7) }
        });
        assert_eq!(got.unwrap(), 7);
        assert_eq!(restarts.get(), 1, "started once more, once");
    }

    #[test]
    fn firefox_on_a_device_whose_agent_never_listens_after_a_second_start_says_so() {
        let restarts = std::cell::Cell::new(0);
        let e = listening_or_started_again::<()>(Duration::from_millis(30), Duration::from_millis(30), "emulator-5554", &|| {
            restarts.set(restarts.get() + 1);
            Ok(())
        }, &|| Err(anyhow!("refused"))).unwrap_err().to_string();
        assert_eq!(restarts.get(), 1);
        assert!(e.contains("emulator-5554") && e.contains("started again") && e.contains("refused"), "{e}");
    }

    #[test]
    fn firefox_on_a_device_that_does_not_listen_is_described_from_the_device() {
        // What the error carries: whether Firefox runs, what listens on its port, Gecko's last words.
        let shell = firefox_android_state("org.mozilla.firefox", 9555);
        assert!(shell.contains("pidof org.mozilla.firefox"), "{shell}");
        assert!(shell.contains(":2553"), "the port in /proc/net/tcp's hex: {shell}");
        assert!(shell.contains("logcat -d") && shell.contains("Gecko"), "{shell}");
    }

    #[test]
    fn firefox_on_a_device_is_reached_on_a_port_free_here_its_session_url_on_the_same_port() {
        // One fixed port (bug 1754016) could be in use on this machine: a free one, the device's
        // agent told the same number.
        let port = free_port().unwrap();
        assert!(std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).is_ok(), "{port} free");
        assert_eq!(firefox_android_url(9555), "ws://127.0.0.1:9555/session");
    }

    #[test]
    fn the_android_device_is_the_serial_named_else_the_first_adb_lists() {
        let none = || -> Result<Vec<String>> { panic!("adb not asked when a serial is named") };
        assert_eq!(device_serial(Some("emulator-5556"), none).unwrap(), "emulator-5556");
        assert_eq!(device_serial(None, || Ok(vec!["emulator-5554".into(), "x".into()])).unwrap(), "emulator-5554");
        let e = device_serial(None, || Ok(vec![])).unwrap_err().to_string();
        assert!(e.contains("no Android device"), "{e}");
    }

    #[test]
    fn firefox_on_a_device_leaves_no_config_or_debug_app_when_it_goes() {
        let adb = FakeAdb::default();
        release_device(&|args| adb.run(args), &firefox_android_stop("org.mozilla.firefox"), 9555, &[4280]);
        let calls = adb.calls.into_inner();
        let undo = calls.iter().find(|c| c.starts_with("shell ")).unwrap_or_else(|| panic!("no shell: {calls:?}"));
        assert!(undo.contains("rm -f /data/local/tmp/org.mozilla.firefox-geckoview-config.yaml"), "{undo}");
        assert!(undo.contains("am clear-debug-app") && !undo.contains("&&"), "{undo}");
        for c in ["reverse --remove tcp:4280", "forward --remove tcp:9555"] {
            assert!(calls.iter().any(|x| x == c), "{c}: {calls:?}");
        }
    }

    #[test]
    fn chrome_on_a_device_takes_input_before_its_first_frame_is_shown() {
        // On the emulator's GPU the first frame can come late, and until it shows Chrome drops
        // input; Playwright and Puppeteer start Chrome with this switch too.
        let adb = FakeAdb::default();
        start_chrome("com.android.chrome", &|args| adb.run(args)).unwrap();
        let calls = adb.calls.into_inner();
        let flags = calls[0].split(" > /data/local/tmp/chrome-command-line").next().unwrap();
        assert!(flags.split_whitespace().any(|f| f.trim_matches('\'') == "--allow-pre-commit-input"), "{flags}");
    }

    #[test]
    fn chrome_on_a_device_runs_none_of_its_field_trials() {
        // One of Chrome's field-trial experiments makes the emulator's first frame late (and
        // input waits for it); Playwright and Puppeteer start Chrome without them too.
        let adb = FakeAdb::default();
        start_chrome("com.android.chrome", &|args| adb.run(args)).unwrap();
        let calls = adb.calls.into_inner();
        let flags = calls[0].split(" > /data/local/tmp/chrome-command-line").next().unwrap();
        assert!(flags.split_whitespace().any(|f| f.trim_matches('\'') == "--disable-field-trial-config"), "{flags}");
    }

    #[test]
    fn the_android_browser_starts_fresh_on_a_blank_page_as_the_debug_app() {
        // Another package (a Chromium build) is started the same way, in the same one shell.
        let adb = FakeAdb::default();
        start_chrome("org.chromium.chrome", &|args| adb.run(args)).unwrap();
        let calls = adb.calls.into_inner();
        assert_eq!(
            calls[0],
            "shell echo '_ --disable-fre --no-default-browser-check --no-first-run --allow-pre-commit-input --disable-field-trial-config' > /data/local/tmp/chrome-command-line \
             && am set-debug-app --persistent org.chromium.chrome \
             && am force-stop org.chromium.chrome \
             && am start -n org.chromium.chrome/com.google.android.apps.chrome.Main -d about:blank"
        );
        assert!(!calls[0].contains("com.android.chrome"), "{calls:?}");
    }

    #[test]
    fn a_flows_own_host_on_this_machine_is_the_port_a_device_reaches_it_through() {
        assert_eq!(local_port("http://127.0.0.1:4280/e/login-form"), Some(4280));
        assert_eq!(local_port("http://localhost:8080"), Some(8080));
        assert_eq!(local_port("http://localhost/x"), Some(80));
        assert_eq!(local_port("https://example.com/"), None, "not this machine: no reverse");
        assert_eq!(local_port("about:blank"), None);
    }

    #[test]
    fn a_screen_read_becomes_a_tree_of_elements() {
        let v = json!({"w": 1280, "h": 800, "nodes": [
            [0, 0, 0, 1280, 800, "", "", "", "html", 34],
            [1, 8, 8, 60, 30, "Alpha", "by-id", "", "button", 35],
            [1, 8, 40, 200, 60, "", "field", "Email", "input", 163],
            [2, 8, 70, 40, 90, "Bravo", "", "", "button", 35]
        ]});
        let t = tree_from(v, "http://127.0.0.1:4280").unwrap();
        assert_eq!((t.width, t.height, t.elements.len()), (1280, 800, 4));
        let b = &t.elements[1];
        assert_eq!((b.text.as_str(), b.id.as_str(), &*b.class, b.flags), ("Alpha", "by-id", "button", 35));
        assert_eq!(b.bounds, Rect { left: 8, top: 8, right: 60, bottom: 30 });
        assert_eq!(&*b.package, "http://127.0.0.1:4280");
        assert_eq!(t.elements[2].hint, "Email");
        assert_eq!(t.elements[1].parent, Some(0));
        assert_eq!(t.elements[3].parent, Some(2), "a deeper node's parent is the nearest shallower one before it");
        assert!(Arc::ptr_eq(&t.elements[1].class, &t.elements[3].class), "one string per tag");
    }

    #[test]
    fn a_screen_read_sent_as_one_json_string_reads_as_the_same_tree() {
        // The page stringifies its read: Chrome passes one string through, where it turned an
        // object into protocol values field by field (a 4 200-node page: 27 ms to 21).
        let read = json!({"w": 1280, "h": 800, "nodes": [[0, 0, 0, 1280, 800, "", "", "", "html", 34], [1, 8, 8, 60, 30, "Alpha \"A\"", "a", "", "button", 35]]});
        let as_object = tree_from(screen_read(read.clone()), "o").unwrap();
        let as_string = tree_from(screen_read(Value::String(read.to_string())), "o").unwrap();
        assert_eq!(as_string.elements.len(), 2);
        assert_eq!(as_string.elements[1].text, "Alpha \"A\"");
        assert_eq!(format!("{:?}", as_string.elements), format!("{:?}", as_object.elements));
        assert!(screen_read(Value::String("not json".into())).is_null(), "a string that is no read is none");
    }

    #[test]
    fn a_firefox_runs_no_flow_in_a_context_of_its_own_even_when_asked_to() {
        // Contexts per flow are Chrome's (see `flow_contexts`): Firefox's were never driven.
        let mut d = crate::scripted::device(true, Box::new(|m| vec![crate::scripted::usual(m)]));
        d.use_flow_contexts(true);
        assert!(!d.contexts);
        let mut d = crate::scripted::device(false, Box::new(|m| vec![crate::scripted::usual(m)]));
        d.use_flow_contexts(true);
        assert!(d.contexts, "a Chrome virtuoso launched does");
    }

    /// What a Firefox virtuoso launched answers at the device's start: its start-up tab `tab-0`
    /// listed, and told of again (as a new subscription replays the contexts already there)
    /// before the subscription is answered.
    fn launched_firefox_answers(m: &Value) -> Vec<Value> {
        match m["method"].as_str().unwrap_or_default() {
            "session.subscribe" => vec![
                json!({"method": "Target.targetCreated", "params": {"targetInfo": {"targetId": "tab-0", "type": "page", "url": "about:blank"}}}),
                crate::scripted::reply(m, json!({"subscription": "s1"})),
            ],
            "Target.getTargets" => vec![crate::scripted::reply(m, json!({"targetInfos": [{"targetId": "tab-0", "type": "page", "url": "about:blank"}]}))],
            _ => vec![crate::scripted::usual(m)],
        }
    }

    type Sent = std::sync::Arc<std::sync::Mutex<Vec<(usize, Value)>>>;

    #[test]
    fn a_launched_firefoxs_device_subscribes_and_lists_its_tabs_in_one_write_and_one_wait() {
        let sent = Sent::default();
        let d = crate::scripted::launched_firefox(Box::new(launched_firefox_answers), sent.clone());
        let sent = sent.lock().unwrap().clone();
        let methods: Vec<(usize, &str)> = sent.iter().map(|(w, m)| (*w, m["method"].as_str().unwrap_or_default())).collect();
        assert_eq!(methods, [(1, "session.subscribe"), (1, "Target.setDiscoverTargets"), (1, "Target.getTargets")]);
        assert_eq!(sent[0].1["params"], json!({"events": crate::bidi::EVENTS}), "the events a web device follows");
        assert_eq!(d.round_trips(), 1);
        assert_eq!(d.known, ["tab-0".to_string()].into_iter().collect(), "the start-up tab, from the list");
    }

    #[test]
    fn a_launched_firefoxs_start_up_tab_told_of_again_by_its_subscription_is_known_and_left_alone() {
        let sent = Sent::default();
        let mut d = crate::scripted::launched_firefox(Box::new(launched_firefox_answers), sent.clone());
        d.page = Some(Page { target: "tab".into(), session: "tab".into() });
        let replayed = d.browser.cdp.queued_event().expect("the replayed news, kept for the next pump");
        assert_eq!(replayed["params"]["targetInfo"]["targetId"], json!("tab-0"));
        let before = d.round_trips();
        d.on_event(&replayed).unwrap();
        assert_eq!(d.page.as_ref().map(|p| p.target.as_str()), Some("tab"), "the flow's page kept");
        assert_eq!(d.round_trips(), before, "nothing sent to the start-up tab");
    }

    #[test]
    fn a_chromes_and_an_already_subscribed_firefoxs_device_start_subscribes_nothing() {
        // Chrome has no subscription, and a Firefox attached to (Firefox for Android's) is
        // subscribed as its session is made: their start is the tab list alone, one wait.
        for firefox in [false, true] {
            let sent = Sent::default();
            let log = sent.clone();
            let d = crate::scripted::device(firefox, Box::new(move |m| {
                log.lock().unwrap().push((0, m.clone()));
                vec![crate::scripted::usual(m)]
            }));
            let methods: Vec<Value> = sent.lock().unwrap().iter().map(|(_, m)| m["method"].clone()).collect();
            assert_eq!(methods, [json!("Target.setDiscoverTargets"), json!("Target.getTargets")], "firefox: {firefox}");
            assert_eq!(d.round_trips(), 1);
        }
    }

    #[test]
    fn a_safari_runs_no_flow_in_a_context_of_its_own_even_when_asked_to() {
        // Nor Safari's: WebDriver classic has no browser contexts.
        let mut d = crate::scripted::safari_device(Box::new(|m| vec![crate::scripted::usual(m)]));
        assert!(!d.contexts);
        d.use_flow_contexts(true);
        assert!(!d.contexts);
    }

    #[test]
    fn a_tap_with_a_lookup_next_skips_the_quiet_in_a_desktop_chrome_alone() {
        // Chrome answers a click once the page has handled it; Firefox's and Safari's clicks
        // (WebDriver's actions) were never measured to, nor a device's finger.
        assert!(tap_skips_quiet(true, true, false, false));
        assert!(!tap_skips_quiet(true, true, false, true), "WebDriver");
        assert!(!tap_skips_quiet(true, true, true, false), "a device");
        assert!(!tap_skips_quiet(true, false, false, false), "no lookup next");
        assert!(!tap_skips_quiet(false, true, false, false), "no tap");
    }

    /// A scripted Chrome settling as Chrome on a device, the screen last read `before` (texts and
    /// ids; none: nothing read), the next step a lookup for `text` or `id`: each expression the
    /// page was asked to evaluate, its answer `answer`.
    fn settling(before: Option<&[(&str, &str)]>, text: Option<&str>, id: Option<&str>, answer: Value) -> (WebDevice, Arc<std::sync::Mutex<Vec<String>>>) {
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = asked.clone();
        let mut d = crate::scripted::device(false, Box::new(move |m| {
            if m["method"] == "Runtime.evaluate" {
                kept.lock().unwrap().push(m["params"]["expression"].as_str().unwrap_or_default().to_string());
                return vec![crate::scripted::reply(m, json!({"result": {"value": answer.clone()}}))];
            }
            vec![crate::scripted::usual(m)]
        }));
        d.page = Some(Page { target: "tab".into(), session: "tab".into() });
        d.settle_as_on_a_device(true);
        d.last = before.map(|els| {
            let els = els.iter().map(|(text, id)| Element { text: text.to_string(), id: id.to_string(), flags: crate::screen::VISIBLE, ..Default::default() }).collect();
            ScreenTree::new(els, 390, 800)
        });
        d.read_since_launch = d.last.is_some();
        d.next_step_reads(false);
        d.next_step_expects(text);
        d.next_step_expects_id(id);
        (d, asked)
    }

    /// The page's state for a settle: quiet for `quiet_ms`, nothing pending, changed, loaded.
    fn idle_for(quiet_ms: u64) -> Value {
        json!([quiet_ms, 0, 0, true, true])
    }

    /// The arguments of the settle's first wait in the page, but how long it may wait.
    fn until_asked(asked: &std::sync::Mutex<Vec<String>>) -> String {
        let asked = asked.lock().unwrap();
        let e = asked.iter().find(|e| e.contains("__virtuoso.until(")).expect("a wait in the page");
        let args: Vec<&str> = e.split("__virtuoso.until(").nth(1).and_then(|r| r.split(").then").next()).unwrap_or_default().split(", ").collect();
        [&args[..1], &args[2..]].concat().join(", ")
    }

    #[test]
    fn a_settle_on_a_device_hands_the_page_the_next_steps_text_or_id_only_when_the_read_before_showed_nothing_like_it() {
        let ms = Duration::from_millis;
        let until = |before: Option<&[(&str, &str)]>, text: Option<&str>, id: Option<&str>| {
            let (mut d, asked) = settling(before, text, id, json!({"state": idle_for(500)}));
            let s = d.settle(ms(300), ms(1000)).unwrap();
            assert!(!s.timed_out, "{s:?}");
            until_asked(&asked)
        };
        let read: &[(&str, &str)] = &[("Nothing yet", ""), ("Sign in", "go")];
        assert_eq!(until(Some(read), Some("Signed in"), None), "100, 10, \"Signed in\", null");
        assert_eq!(until(Some(read), None, Some("home")), "100, 10, null, \"home\"");
        assert_eq!(until(Some(read), Some("Say \"hi\""), None), "100, 10, \"Say \\\"hi\\\"\", null", "a JS string");
        // Shown before the action (in any case, or inside a longer text): no sign of its work.
        assert_eq!(until(Some(&[("Welcome, SIGNED IN", "")]), Some("Signed in"), None), "100, 10, null, null");
        assert_eq!(until(Some(&[("", "Home")]), None, Some("home")), "100, 10, null, null");
        // No read to tell, or nothing to look for: none.
        assert_eq!(until(None, Some("Signed in"), None), "100, 10, null, null");
        assert_eq!(until(Some(read), None, None), "100, 10, null, null");
    }

    #[test]
    fn a_settle_in_a_desktop_chrome_hands_the_page_no_hint() {
        let ms = Duration::from_millis;
        let (mut d, asked) = settling(Some(&[("Nothing yet", "")]), Some("Signed in"), None, json!({"state": idle_for(500)}));
        d.settle_as_on_a_device(false);
        d.settle(ms(300), ms(1000)).unwrap();
        assert_eq!(until_asked(&asked), "10, 10, null, null");
    }

    #[test]
    fn a_settle_the_page_ended_on_the_next_steps_text_is_over_and_its_screen_is_not_one_a_tap_goes_on_unchecked() {
        // The page says it ended on the hint (`hit`), its quiet not yet up: the settle is over,
        // changed. The screen it brings is the lookup's, but a tap after it reads afresh.
        let ms = Duration::from_millis;
        let answer = json!({"state": idle_for(5), "screen": {"w": 390, "h": 800, "nodes": []}, "hit": true});
        let (mut d, asked) = settling(Some(&[("Nothing yet", "")]), Some("Signed in"), None, answer);
        d.next_step_reads(true);
        let s = d.settle(ms(300), ms(1000)).unwrap();
        assert!(s.changed && !s.timed_out, "{s:?}");
        assert_eq!(asked.lock().unwrap().iter().filter(|e| e.contains("__virtuoso.until(")).count(), 1, "one wait in the page");
        let ahead = d.ahead.as_ref().expect("the screen it settled on");
        assert!(ahead.screen.is_some() && !ahead.settled);
    }

    #[test]
    fn a_screen_read_is_taken_whole_and_odd_values_read_as_nothing() {
        // The read is moved into the tree, not copied; a value of the wrong type is empty or 0.
        let v = json!({"w": 390, "h": null, "nodes": [[0, "x", 0, 10.5, 20, null, 7, ["hint"], null, "35", "desc"], [1]]});
        let t = tree_from(v, "https://a.example").unwrap();
        assert_eq!((t.width, t.height), (390, 0));
        let e = &t.elements[0];
        assert_eq!((e.text.as_str(), e.id.as_str(), e.hint.as_str(), e.desc.as_str(), &*e.class, e.flags), ("", "", "", "desc", "", 0));
        assert_eq!(e.bounds, Rect { left: 0, top: 0, right: 0, bottom: 20 });
        assert_eq!((t.elements[1].depth, t.elements[1].text.as_str()), (1, ""));
        assert_eq!(tree_from(json!({"w": 1}), "o").unwrap_err().to_string(), "the page's screen came back without its nodes");
        assert_eq!(tree_from(json!({"nodes": [3]}), "o").unwrap_err().to_string(), "a screen node that is not a list");
    }

    #[test]
    fn a_chrome_launch_never_answered_fails_with_its_own_error_and_is_made_once() {
        // Only a Firefox virtuoso launched is restarted (see `with_one_restart`): a Chrome's stuck
        // launch says what went wrong, not that a Chrome is not restarted.
        let navigations = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let n = navigations.clone();
        let mut d = crate::scripted::device(false, Box::new(move |m| {
            if m["method"] == "Page.navigate" {
                n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                return vec![];
            }
            vec![crate::scripted::usual(m)]
        }));
        let e = format!("{:#}", d.launch_app("http://127.0.0.1:1/", &LaunchOptions::default()).unwrap_err());
        assert!(e.contains("Chrome did not answer Page.navigate within"), "{e}");
        assert!(!e.contains("restarted"), "{e}");
        assert_eq!(navigations.load(std::sync::atomic::Ordering::SeqCst), 1, "made once");
    }

    #[test]
    fn a_sites_origin_is_its_scheme_host_and_port() {
        assert_eq!(origin("http://127.0.0.1:4280/e/login?x=1#top").unwrap(), "http://127.0.0.1:4280");
        assert_eq!(origin("https://example.com").unwrap(), "https://example.com");
        assert_eq!(origin("https://example.com?q").unwrap(), "https://example.com");
        assert!(origin("example.com").is_err());
        assert!(origin("http://").is_err());
    }
}

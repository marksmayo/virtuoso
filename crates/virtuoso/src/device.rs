//! What the runner needs from a device. Android implements it over the agent; tests use
//! [`crate::testing::FakeDevice`].

use crate::screen::ScreenTree;
use anyhow::{bail, Result};
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Enter,
    Backspace,
    Back,
    Home,
    Lock,
    Tab,
    Escape,
    Space,
    Menu,
    Search,
    Power,
    VolumeUp,
    VolumeDown,
    Camera,
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
    DpadCenter,
    MediaPlayPause,
    MediaStop,
    MediaNext,
    MediaPrevious,
    MediaRewind,
    MediaFastForward,
}

impl Key {
    /// A Maestro key name (`Enter`, `Volume Up`, `Remote Dpad Up`...), any case and spacing.
    pub fn parse(name: &str) -> Option<Key> {
        let n: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        let n = n.strip_prefix("remote").unwrap_or(&n);
        Some(match n {
            "enter" => Key::Enter,
            "backspace" | "delete" => Key::Backspace,
            "back" => Key::Back,
            "home" => Key::Home,
            "lock" => Key::Lock,
            "tab" => Key::Tab,
            "escape" => Key::Escape,
            "space" => Key::Space,
            "menu" => Key::Menu,
            "search" => Key::Search,
            "power" => Key::Power,
            "volumeup" => Key::VolumeUp,
            "volumedown" => Key::VolumeDown,
            "camera" => Key::Camera,
            "dpadup" => Key::DpadUp,
            "dpaddown" => Key::DpadDown,
            "dpadleft" => Key::DpadLeft,
            "dpadright" => Key::DpadRight,
            "dpadcenter" => Key::DpadCenter,
            "mediaplaypause" => Key::MediaPlayPause,
            "mediastop" => Key::MediaStop,
            "medianext" => Key::MediaNext,
            "mediaprevious" => Key::MediaPrevious,
            "mediarewind" => Key::MediaRewind,
            "mediafastforward" => Key::MediaFastForward,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    Portrait,
    LandscapeLeft,
    LandscapeRight,
    UpsideDown,
}

impl Orientation {
    pub fn parse(s: &str) -> Option<Orientation> {
        Some(match s.to_ascii_uppercase().replace([' ', '-'], "_").as_str() {
            "PORTRAIT" => Orientation::Portrait,
            "LANDSCAPE_LEFT" | "LANDSCAPE" => Orientation::LandscapeLeft,
            "LANDSCAPE_RIGHT" => Orientation::LandscapeRight,
            "UPSIDE_DOWN" | "PORTRAIT_UPSIDE_DOWN" => Orientation::UpsideDown,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Settled {
    /// The UI changed after the last action.
    pub changed: bool,
    pub timed_out: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LaunchOptions {
    pub clear_state: bool,
    pub stop_app: bool,
    pub permissions: Vec<(String, String)>,
    pub arguments: Vec<(String, String)>,
    /// The keychain is reset first (iOS; nothing on Android).
    pub clear_keychain: bool,
    /// UIKit's animations run at a tenth of their length (iOS), as a run turns Android's off;
    /// `--keep-animations` leaves them.
    pub fast_animations: bool,
}

fn unsupported<T>(what: &str) -> Result<T> {
    bail!("{what} is not supported on this device")
}

/// How a swipe ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lift {
    /// Lifted at full speed: the content keeps moving.
    Fling,
    /// Held still, then lifted: the content moves by about the drag. A paging list snaps.
    Still,
    /// Cancelled where it is: no list flings, as one sometimes did on a still lift (React
    /// Native's), but a paging list does not snap either.
    Cancel,
}

/// An action a settle follows at once (`Device::act_and_settle`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act<'a> {
    Tap(i32, i32),
    Swipe((i32, i32), (i32, i32), u64, Lift),
    Key(Key),
    Type(&'a str),
    Erase(usize),
}

/// `Device::await_keyboard` by whole reads of the screen past the cache.
pub fn await_keyboard_reading<D: Device + ?Sized>(dev: &mut D, wait: Duration, poll: Duration) -> Result<()> {
    use crate::screen::{EDITABLE, FOCUSED, KEYBOARD};
    let deadline = std::time::Instant::now() + wait;
    loop {
        let screen = dev.fresh_screen()?;
        let keyboard = screen.elements.iter().any(|e| e.has(KEYBOARD));
        let typing = screen.elements.iter().any(|e| e.has(FOCUSED) && e.has(EDITABLE));
        if keyboard || !typing || std::time::Instant::now() >= deadline {
            return Ok(());
        }
        std::thread::sleep(poll);
    }
}

pub trait Device {
    fn platform(&self) -> &'static str;
    fn screen(&mut self) -> Result<ScreenTree>;
    /// The screen once something may have changed since `current` (the last read), waiting
    /// at most `wait`: `current` itself when nothing did. A device that cannot tell reads
    /// again after a short pause.
    /// The screen read past any cache: bounds a layout change moved without an accessibility
    /// event (an animation run outside the app's own layout pass) are current.
    fn fresh_screen(&mut self) -> Result<ScreenTree> {
        self.screen()
    }
    /// The screen for an action's first look: one that held still (a settle's), else read
    /// afresh. A plain read can catch an element just appearing.
    fn screen_to_act_on(&mut self) -> Result<ScreenTree> {
        self.screen()
    }
    /// Taps (x, y) if the screen is still `screen` (nothing moved since the lookup): `None` once
    /// tapped, else the screen as it is now, untapped. A device that cannot check and tap in
    /// one request reads the screen afresh and leaves the tap to the caller.
    fn tap_if_unchanged(&mut self, screen: &ScreenTree, x: i32, y: i32) -> Result<Option<ScreenTree>> {
        let _ = (screen, x, y);
        Ok(Some(self.fresh_screen()?))
    }
    /// Whether the next step starts by reading the screen (a lookup): a device whose settle can
    /// bring the screen it settled on back with it does, for this step's settles, and gives it
    /// to that read.
    fn next_step_reads(&mut self, reads: bool) {
        let _ = reads;
    }
    /// Whether the next step types (a key, text or an erase): a device that hands input over in
    /// order need not wait for quiet between this step's typing and that one's.
    fn next_step_types(&mut self, _types: bool) {}
    /// The text the next step waits to see (a plain `assertVisible` or `extendedWaitUntil`): a
    /// settle may end once the screen shows it.
    fn next_step_expects(&mut self, _text: Option<&str>) {}
    /// The id the next step waits to see (an `assertVisible` or `extendedWaitUntil` naming a
    /// literal id, whatever else it asks for): a settle may end once an element with that id
    /// shows, and the step's own lookup checks the rest. A device whose settle cannot look for
    /// an id leaves it.
    fn next_step_expects_id(&mut self, _id: Option<&str>) {}
    /// `tap_if_unchanged`, and once tapped the settle after it: `Ok` with the settle's outcome,
    /// else `Err` with the screen as it is now, untapped. A device that can send the check, the
    /// tap and the settle as one request does.
    fn tap_if_unchanged_and_settle(&mut self, screen: &ScreenTree, x: i32, y: i32, no_change: Duration, timeout: Duration) -> Result<std::result::Result<Settled, ScreenTree>> {
        match self.tap_if_unchanged(screen, x, y)? {
            None => Ok(Ok(self.settle(no_change, timeout)?)),
            Some(now) => Ok(Err(now)),
        }
    }
    /// The screen's size, for where a swipe or a tap at a point goes. A device that keeps it
    /// (iOS: every read updates it) gives it without reading the whole screen.
    fn screen_rect(&mut self) -> Result<crate::screen::Rect> {
        Ok(self.screen()?.screen_rect())
    }
    fn screen_after_change(&mut self, current: ScreenTree, wait: Duration) -> Result<ScreenTree> {
        drop(current);
        std::thread::sleep(wait.min(Duration::from_millis(10)));
        self.screen()
    }
    fn tap(&mut self, x: i32, y: i32) -> Result<()>;
    /// Whether the last tap went in while the app was still animating (iOS: an endless one, or a
    /// popup presenting, held XCTest's idle wait to its cap): an app may take no touch then.
    fn touched_while_busy(&self) -> bool {
        false
    }
    /// `count` taps at a point, `interval` apart (a double tap, tapOn's repeat): one after
    /// another, unless the device plays them as one gesture.
    fn taps(&mut self, x: i32, y: i32, count: u32, interval: Duration) -> Result<()> {
        for n in 0..count.max(1) {
            if n > 0 {
                std::thread::sleep(interval);
            }
            self.tap(x, y)?;
        }
        Ok(())
    }
    /// The gap between repeated taps (a double tap, tapOn's repeat) when the flow names none.
    fn repeat_tap_interval(&self) -> Duration {
        Duration::from_millis(100)
    }
    fn long_press(&mut self, x: i32, y: i32, ms: u64) -> Result<()>;
    fn swipe(&mut self, from: (i32, i32), to: (i32, i32), ms: u64, end: Lift) -> Result<()>;
    fn press_key(&mut self, key: Key) -> Result<()>;
    fn input_text(&mut self, text: &str) -> Result<()>;
    fn erase_text(&mut self, chars: usize) -> Result<()>;
    /// Starts a settle measurement without an action (waitForAnimationToEnd).
    fn mark(&mut self) -> Result<()>;
    /// Waits for the UI to stop changing after the last action. `no_change` is how long to
    /// wait for a reaction when nothing changes.
    fn settle(&mut self, no_change: Duration, timeout: Duration) -> Result<Settled>;
    /// The action, then the settle after it. A device whose agent takes requests in order can
    /// send both at once (iOS): the settle costs no round trip of its own.
    fn act_and_settle(&mut self, act: Act, no_change: Duration, timeout: Duration) -> Result<Settled> {
        match act {
            Act::Tap(x, y) => self.tap(x, y)?,
            Act::Swipe(from, to, ms, end) => self.swipe(from, to, ms, end)?,
            Act::Key(key) => self.press_key(key)?,
            Act::Type(text) => self.input_text(text)?,
            Act::Erase(chars) => self.erase_text(chars)?,
        }
        self.settle(no_change, timeout)
    }
    /// How long a scrollUntilVisible drag waits for the screen to stop changing before the
    /// next look. A device that sees loads itself (the web's tracker: requests, short timers,
    /// animations) needs none: the look waits for those, not for a list to stop re-rendering.
    /// Whether a scroll's drag can go any distance (a browser: a wheel, or a finger's drags sent
    /// together), from anywhere over the box, where elsewhere it has to fit on the screen.
    fn scrolls_any_distance(&self) -> bool {
        false
    }
    /// On a device that takes a scroll's wheel step as finger drags from one point (Chrome on a
    /// phone), how far one of them from `from` moves the page (`down`: the content scrolls
    /// down): a longer step is that many drags, the last one partial. `None`: a step goes any
    /// distance at once (a desktop browser's scroll), or the device does not wheel.
    fn wheel_drag_reach(&self, _from: (i32, i32), _down: bool) -> Option<i32> {
        None
    }
    fn scroll_quiet(&self) -> Duration {
        Duration::from_millis(300)
    }
    /// After a scroll's drags, before what was found is acted on: back once the page has stopped
    /// moving, and whether it moved after the screen was last read (what was found is then
    /// somewhere else). A device whose scrolls end with the drag answers at once.
    fn scroll_still(&mut self) -> Result<bool> {
        Ok(false)
    }
    fn launch_app(&mut self, app: &str, opts: &LaunchOptions) -> Result<()>;
    fn stop_app(&mut self, app: &str) -> Result<()>;
    fn kill_app(&mut self, app: &str) -> Result<()> {
        self.stop_app(app)
    }
    fn clear_state(&mut self, app: &str) -> Result<()>;

    fn open_link(&mut self, _link: &str, _app: Option<&str>, _browser: bool) -> Result<()> {
        unsupported("openLink")
    }
    /// openLink, then the settle after it. A device whose agent takes requests in order can
    /// send both at once (iOS, a link into the flow's app).
    fn open_link_and_settle(&mut self, link: &str, app: Option<&str>, browser: bool, no_change: Duration, timeout: Duration) -> Result<Settled> {
        self.open_link(link, app, browser)?;
        self.settle(no_change, timeout)
    }
    /// The last link went where the system cannot ask "Open in “App”?" (iOS: into the flow's
    /// app by XCTest's open). False when the device cannot say.
    fn link_cannot_prompt(&mut self) -> bool {
        false
    }
    /// A field just tapped has focus before its keyboard is up: while one has focus and no
    /// keyboard shows, wait (up to `wait`) for it, so hideKeyboard does not find none and leave
    /// the keyboard coming up. Read past the cache, every `poll`.
    fn await_keyboard(&mut self, wait: Duration, poll: Duration) -> Result<()> {
        await_keyboard_reading(self, wait, poll)
    }
    fn hide_keyboard(&mut self) -> Result<()> {
        unsupported("hideKeyboard")
    }
    /// hideKeyboard, and on a device that settles after it, the settle in the same request
    /// (iOS: the next tap then starts on a screen that held still). Otherwise hideKeyboard
    /// alone: it returns once the keyboard has gone.
    fn hide_keyboard_and_settle(&mut self, no_change: Duration, timeout: Duration) -> Result<()> {
        let _ = (no_change, timeout);
        self.hide_keyboard()
    }
    fn screenshot(&mut self) -> Result<Vec<u8>> {
        unsupported("screenshots")
    }
    /// The lines of text drawn on the screen, recognised in one screenshot (iOS: Vision, in the
    /// agent), with their frames in screen units. `None`: the device cannot recognise text.
    fn recognize_text(&mut self) -> Result<Option<Vec<crate::recognize::Line>>> {
        Ok(None)
    }
    /// `symbol` rendered in the system font at each of `sizes` (points), as the device's own
    /// text draws it, in screen points (`crate::glyph::parse`). `None`: the device cannot.
    fn render_glyph(&mut self, symbol: &str, sizes: &[u32]) -> Result<Option<Vec<crate::glyph::Gray>>> {
        let _ = (symbol, sizes);
        Ok(None)
    }
    fn set_orientation(&mut self, _o: Orientation) -> Result<()> {
        unsupported("setOrientation")
    }
    fn set_location(&mut self, _lat: f64, _lon: f64) -> Result<()> {
        unsupported("setLocation")
    }
    /// `None` toggles.
    fn set_airplane_mode(&mut self, _on: Option<bool>) -> Result<()> {
        unsupported("airplane mode")
    }
    fn set_permissions(&mut self, _app: &str, _perms: &[(String, String)]) -> Result<()> {
        unsupported("setPermissions")
    }
    /// `launch_app` sets the launch's own permissions (`LaunchOptions::permissions`) itself,
    /// alongside its other steps; else they are set before it, with `set_permissions`.
    fn launch_sets_permissions(&self) -> bool {
        false
    }
    fn add_media(&mut self, _files: &[&Path]) -> Result<()> {
        unsupported("addMedia")
    }
    /// `None` toggles.
    fn set_dark_mode(&mut self, _on: Option<bool>) -> Result<()> {
        unsupported("dark mode")
    }
    fn dark_mode(&mut self) -> Result<bool> {
        unsupported("dark mode")
    }
    fn start_recording(&mut self, _path: &Path) -> Result<()> {
        unsupported("recording")
    }
    fn stop_recording(&mut self) -> Result<()> {
        unsupported("recording")
    }
    /// Presses `from`, holds `hold_ms` so the item lifts, moves to `to` over `move_ms`, releases.
    fn drag(&mut self, _from: (i32, i32), _to: (i32, i32), _hold_ms: u64, _move_ms: u64) -> Result<()> {
        unsupported("dragAndDrop")
    }
    fn open_notifications(&mut self) -> Result<()> {
        unsupported("openNotifications")
    }
    /// Puts text on the device clipboard. virtuoso keeps its own copy for pasteText and
    /// maestro.copiedText, so a device without a clipboard loses nothing.
    fn set_clipboard(&mut self, _text: &str) -> Result<()> {
        Ok(())
    }
    fn clear_keychain(&mut self) -> Result<()> {
        Ok(())
    }
    /// Device id for MAESTRO_DEVICE_UDID.
    fn id(&self) -> String {
        String::new()
    }
    /// Closes the device at the run's end: a browser virtuoso launched is stopped, and how its
    /// start and stop went is the answer. `None` for every other device (closed when dropped).
    fn close(&mut self) -> Option<crate::phases::Phases> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::Device;

    #[test]
    fn a_device_other_than_a_launched_browser_has_no_phases_to_tell_at_its_close() {
        let mut d = crate::testing::FakeDevice::new();
        assert!(d.close().is_none());
    }
}

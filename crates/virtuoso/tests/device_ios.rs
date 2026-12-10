//! iOS behaviour on a booted simulator (needs VIRTUOSO_IOS_DEVICE, its UDID; virtuoso builds
//! its agent on first use). The fixture app (agent/ios/Fixture) must be installed.

use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;
use virtuoso::device::{Device, LaunchOptions, Lift};
use virtuoso::ios::IosDevice;
use virtuoso::screen::ScreenTree;

const SETTINGS: &str = "com.apple.Preferences";
const FIXTURE: &str = "dev.virtuoso.fixture";

/// One agent for every test: starting one takes most of a minute.
fn device() -> Option<MutexGuard<'static, IosDevice>> {
    static DEV: OnceLock<Option<Mutex<IosDevice>>> = OnceLock::new();
    DEV.get_or_init(|| {
        let udid = std::env::var("VIRTUOSO_IOS_DEVICE").ok()?;
        Some(Mutex::new(IosDevice::connect(&udid).expect("connect to the simulator")))
    })
    .as_ref()
    .map(|m| m.lock().unwrap_or_else(|e| e.into_inner()))
}

fn fresh(d: &mut IosDevice, app: &str) {
    dismiss_prompts(d);
    d.launch_app(app, &LaunchOptions { stop_app: true, ..Default::default() }).unwrap();
}

/// A system prompt a failed test left up covers every app after it: answered "Don't Allow".
fn dismiss_prompts(d: &mut IosDevice) {
    let Ok(s) = d.app_screen("com.apple.springboard") else { return };
    if let Some(e) = s.elements.iter().find(|e| &*e.class == "Button" && (e.label() == "Don’t Allow" || e.label() == "Cancel")) {
        let (x, y) = e.bounds.center();
        let _ = d.tap(x, y);
        settled(d);
    }
}

fn find(s: &ScreenTree, label: &str) -> Option<(i32, i32)> {
    s.elements.iter().enumerate().find(|(i, e)| e.label() == label && s.matchable(*i)).map(|(_, e)| e.bounds.center())
}

/// Waits up to `secs` for an element labelled `label`.
fn wait_for(d: &mut IosDevice, label: &str, secs: u64) -> Option<(i32, i32)> {
    let end = std::time::Instant::now() + Duration::from_secs(secs);
    loop {
        if let Some(p) = find(&d.screen().unwrap(), label) {
            return Some(p);
        }
        if std::time::Instant::now() > end {
            return None;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// What is on screen, for a failure message: the labels, and a screenshot in the temp folder
/// (CI uploads it).
fn seen(d: &mut IosDevice, name: &str) -> String {
    if let Ok(png) = d.screenshot() {
        let _ = std::fs::write(std::env::temp_dir().join(format!("ios-{name}.png")), png);
    }
    let s = d.screen().unwrap();
    let labels: Vec<String> = s
        .elements
        .iter()
        .filter(|e| !e.label().is_empty() && !e.label().contains("scroll bar"))
        .map(|e| format!("{} ({} {} flags {})", e.label(), e.package, e.bounds, e.flags))
        .collect();
    labels.join(", ")
}

/// Waits for the screen to stop changing after an action, as the runner does.
fn settled(d: &mut IosDevice) {
    d.settle(Duration::from_millis(300), Duration::from_secs(5)).unwrap();
}

fn tap_on(d: &mut IosDevice, label: &str) {
    let (x, y) = wait_for(d, label, 10).unwrap_or_else(|| panic!("no {label} on screen"));
    d.tap(x, y).unwrap();
    settled(d);
}

#[test]
fn reads_the_screen_of_a_launched_app() {
    let Some(mut d) = device() else { return };
    fresh(&mut d, SETTINGS);
    assert!(wait_for(&mut d, "General", 10).is_some(), "Settings' main screen lists General");
}

#[test]
fn a_tap_opens_what_it_lands_on() {
    let Some(mut d) = device() else { return };
    fresh(&mut d, SETTINGS);
    tap_on(&mut d, "General");
    let about = wait_for(&mut d, "About", 10).is_some();
    // Settings reopens where it was left: back to its main screen for the tests after this.
    let back = d.screen().unwrap().elements.iter().find(|e| e.id == "BackButton" || (&*e.class == "Button" && e.label() == "Settings")).map(|e| e.bounds.center());
    if let Some((x, y)) = back {
        d.tap(x, y).unwrap();
        settled(&mut d);
    }
    assert!(about, "General lists About");
}

#[test]
fn text_goes_into_the_focused_field_and_can_be_erased() {
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Form");
    let s = d.screen().unwrap();
    let field = s.elements.iter().find(|e| e.id == "name-field").expect("the name field");
    let (x, y) = field.bounds.center();
    d.tap(x, y).unwrap();
    settled(&mut d);
    d.input_text("Ada").unwrap();
    assert!(wait_for(&mut d, "Name length: 3", 5).is_some());
    d.erase_text(1).unwrap();
    assert!(wait_for(&mut d, "Name length: 2", 5).is_some());
    tap_on(&mut d, "Submit");
    assert!(wait_for(&mut d, "Hello, Ad", 5).is_some());
}

#[test]
fn a_field_shows_its_text_and_placeholder() {
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Form");
    let s = d.screen().unwrap();
    let field = s.elements.iter().find(|e| e.id == "password-field").expect("the password field");
    assert_eq!(field.hint, "Password");
    assert!(field.has(virtuoso::screen::PASSWORD) && field.has(virtuoso::screen::EDITABLE));
}

#[test]
fn a_swipe_scrolls_a_list() {
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Long list");
    wait_for(&mut d, "Row 1", 10).expect("the list");
    let s = d.screen().unwrap();
    let (w, h) = (s.width, s.height);
    for _ in 0..3 {
        d.swipe((w / 2, h * 3 / 4), (w / 2, h / 4), 300, Lift::Still).unwrap();
    }
    assert!(find(&d.screen().unwrap(), "Row 1").is_none(), "Row 1 scrolled off");
}

#[test]
fn settle_reports_whether_the_screen_changed() {
    // On a screen that changes only when touched (Settings loads parts of its own late).
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Form");
    wait_for(&mut d, "Subscribe", 10).expect("the form");
    settled(&mut d);
    let still = d.settle(Duration::from_millis(300), Duration::from_secs(5)).unwrap();
    assert!(!still.changed && !still.timed_out, "{still:?}");
}

#[test]
fn a_number_changing_on_every_frame_does_not_hold_a_settle() {
    // Most of the screen holds still: the counter is left out, as an endless animation is.
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Counter");
    wait_for(&mut d, "Still text", 10).expect("the counter screen");
    let (x, y) = find(&d.screen().unwrap(), "Still text").unwrap();
    d.tap(x, y).unwrap();
    let start = std::time::Instant::now();
    let s = d.settle(Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    assert!(!s.timed_out && start.elapsed() < Duration::from_secs(3), "settled in {:?}: {s:?}", start.elapsed());
}

#[test]
fn a_settle_ends_once_the_text_the_next_step_waits_for_shows() {
    // Rows keep coming for two seconds after "Started" shows: the settle before an assert of it
    // ends with it on screen, not once the rows stop.
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Loading");
    let (x, y) = wait_for(&mut d, "Start", 10).expect("the loading screen");
    settled(&mut d);
    d.next_step_expects(Some("Started"));
    let start = std::time::Instant::now();
    let s = d.act_and_settle(virtuoso::device::Act::Tap(x, y), Duration::from_millis(300), Duration::from_secs(10));
    let took = start.elapsed();
    d.next_step_expects(None);
    let s = s.unwrap();
    assert!(!s.timed_out && took < Duration::from_millis(1200), "settled in {took:?}: {s:?}");
    assert!(find(&d.screen().unwrap(), "Started").is_some(), "{}", seen(&mut d, "started"));
}

#[test]
fn a_settle_before_a_step_waiting_for_an_id_ends_once_an_element_with_it_shows() {
    // As for a text, by id (the guest tap before `extendedWaitUntil: id: tab-home`): rows keep
    // coming for two seconds after the element with id `started` shows, and the settle ends with
    // it on screen, not once the rows stop.
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Loading");
    let (x, y) = wait_for(&mut d, "Start", 10).expect("the loading screen");
    settled(&mut d);
    d.next_step_expects_id(Some("started"));
    let start = std::time::Instant::now();
    let s = d.act_and_settle(virtuoso::device::Act::Tap(x, y), Duration::from_millis(300), Duration::from_secs(10));
    let took = start.elapsed();
    d.next_step_expects_id(None);
    let s = s.unwrap();
    assert!(!s.timed_out && took < Duration::from_millis(1200), "settled in {took:?}: {s:?}");
    assert!(d.screen().unwrap().elements.iter().any(|e| e.id == "started"), "{}", seen(&mut d, "started-id"));
}

#[test]
fn a_screenshot_is_a_png() {
    let Some(mut d) = device() else { return };
    let png = d.screenshot().unwrap();
    assert_eq!(&png[1..4], b"PNG");
}

#[test]
fn a_link_opens_the_app_that_handles_it() {
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    // As the runner opens it: into the flow's app.
    d.open_link("virtuoso-fixture://hello", Some(FIXTURE), false).unwrap();
    let opened = wait_for(&mut d, "Opened virtuoso-fixture://hello", 10).is_some();
    let sb = d.app_screen("com.apple.springboard").map(|s| {
        s.elements.iter().filter(|e| e.label().contains("Open") || &*e.class == "Alert" || &*e.class == "Sheet").map(|e| format!("{} [{}]", e.label(), e.class)).collect::<Vec<_>>().join(", ")
    });
    assert!(opened, "on screen: {}; in SpringBoard: {sb:?}", seen(&mut d, "link"));
}

#[test]
fn dark_mode_can_be_set_and_read() {
    let Some(mut d) = device() else { return };
    d.set_dark_mode(Some(true)).unwrap();
    assert!(d.dark_mode().unwrap());
    d.set_dark_mode(None).unwrap();
    assert!(!d.dark_mode().unwrap());
}

#[test]
fn location_permissions_and_clipboard_reach_the_simulator() {
    let Some(mut d) = device() else { return };
    d.set_location(-33.8688, 151.2093).unwrap();
    d.set_permissions(FIXTURE, &[("location".into(), "allow".into())]).unwrap();
    d.set_clipboard("copied").unwrap();
}

#[test]
fn a_relaunched_app_is_read_from_its_new_process() {
    // Each launch stops the app it runs (simctl launch --terminate-running-process): the read
    // right after must reach the new process, not the stopped one ("Lost connection").
    let Some(mut d) = device() else { return };
    for _ in 0..5 {
        fresh(&mut d, SETTINGS);
        let s = d.screen().expect("the relaunched app's screen");
        assert!(!s.elements.is_empty());
    }
}

#[test]
fn the_home_key_leaves_the_app() {
    let Some(mut d) = device() else { return };
    fresh(&mut d, SETTINGS);
    wait_for(&mut d, "General", 10).expect("Settings");
    d.press_key(virtuoso::device::Key::Home).unwrap();
    // Settings' front-app lookup is slow, so a settle keeps it (r4 M014); in the background
    // Settings still answers snapshots, the same each time, and the settle ended on its screen
    // with no change seen. The settle sees the home screen come in.
    let s = d.settle(Duration::from_millis(300), Duration::from_secs(5)).unwrap();
    let gone = find(&d.screen().unwrap(), "General").is_none();
    assert!(gone, "Settings is gone ({s:?}); on screen: {}", seen(&mut d, "home"));
    assert!(s.changed && !s.timed_out, "{s:?}");
}

#[test]
fn hide_keyboard_puts_the_keyboard_away() {
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Form");
    let s = d.screen().unwrap();
    let (x, y) = s.elements.iter().find(|e| e.id == "name-field").expect("the name field").bounds.center();
    d.tap(x, y).unwrap();
    settled(&mut d);
    let keyboard = |d: &mut IosDevice| d.screen().unwrap().elements.iter().any(|e| e.has(virtuoso::screen::KEYBOARD) && e.bounds.area() > 0);
    let end = std::time::Instant::now() + Duration::from_secs(3);
    while !keyboard(&mut d) && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(keyboard(&mut d), "the keyboard is up; on screen: {}", seen(&mut d, "keyboard"));
    d.hide_keyboard().unwrap();
    std::thread::sleep(Duration::from_secs(1));
    assert!(!keyboard(&mut d), "the keyboard is away");
}

#[test]
fn press_key_does_not_wait_for_a_key_the_keyboard_labels_its_own_way() {
    // The runner looks for Android's "Delete" and "Enter"/"Return"; iOS's keyboard has its own
    // labels ("delete", "return"). With that keyboard up and the field focused, pressKey waited
    // 1.5 s for a keyboard to come up before it sent the key: now it sends it at once.
    use virtuoso::flow::parse_flow;
    use virtuoso::runner::{FlowStatus, RunOptions, Runner};
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Form");
    let s = d.screen().unwrap();
    let (x, y) = s.elements.iter().find(|e| e.id == "name-field").expect("the name field").bounds.center();
    d.tap(x, y).unwrap();
    settled(&mut d);
    let keys = |d: &mut IosDevice| -> Vec<String> {
        let s = d.screen().unwrap();
        s.elements.iter().filter(|e| e.has(virtuoso::screen::KEYBOARD) && e.bounds.area() > 0 && !e.label().is_empty()).map(|e| format!("{} [{}]", e.label(), e.id)).collect()
    };
    let end = std::time::Instant::now() + Duration::from_secs(3);
    while keys(&mut d).is_empty() && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(200));
    }
    let shown = keys(&mut d);
    println!("the keyboard's keys: {shown:?}");
    assert!(!shown.is_empty(), "the keyboard is up; on screen: {}", seen(&mut d, "keys"));
    d.input_text("Ada").unwrap();
    let flow = parse_flow("appId: dev.virtuoso.fixture\n---\n- pressKey: Backspace\n", None).unwrap();
    let start = std::time::Instant::now();
    let r = Runner::new(&mut *d, RunOptions::default()).run_flow(&flow);
    let took = start.elapsed();
    println!("pressKey Backspace took {took:?}");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert!(wait_for(&mut d, "Name length: 2", 5).is_some(), "the key deleted a character; on screen: {}", seen(&mut d, "backspace"));
    assert!(took < Duration::from_millis(1200), "pressKey Backspace took {took:?}");
}

/// The keyboard up for the fixture's email field on `screen` (Wizard or Stubborn).
fn email_keyboard(d: &mut IosDevice, screen: &str) -> impl Fn(&mut IosDevice) -> bool {
    fresh(d, FIXTURE);
    tap_on(d, screen);
    settled(d);
    let s = d.screen().unwrap();
    let (x, y) = s.elements.iter().find(|e| e.id == "wizard-email" || e.id == "stubborn-email").expect("the email field").bounds.center();
    d.tap(x, y).unwrap();
    settled(d);
    let keyboard = |d: &mut IosDevice| d.screen().unwrap().elements.iter().any(|e| e.has(virtuoso::screen::KEYBOARD) && e.bounds.area() > 0);
    let end = std::time::Instant::now() + Duration::from_secs(3);
    while !keyboard(d) && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(keyboard(d), "the keyboard is up; on screen: {}", seen(d, "email-keyboard"));
    keyboard
}

#[test]
fn hide_keyboard_closes_one_only_a_touch_beside_the_field_closes() {
    let Some(mut d) = device() else { return };
    let keyboard = email_keyboard(&mut d, "Wizard");
    d.hide_keyboard().unwrap();
    std::thread::sleep(Duration::from_secs(1));
    assert!(!keyboard(&mut d), "the keyboard is away; on screen: {}", seen(&mut d, "wizard"));
}

#[test]
fn hide_keyboard_closes_a_keyboard_a_touch_beside_closes_at_once_with_a_plain_tap() {
    // The Wizard's keyboard closes on a touch beside the field that barely moves (React
    // Native's keyboardShouldPersistTaps="never"); a plain tap there through testmanagerd is
    // that touch, tried first: no drag before it (~1 s), no XCTest press (~0.9 s).
    let Some(mut d) = device() else { return };
    let keyboard = email_keyboard(&mut d, "Wizard");
    let start = std::time::Instant::now();
    d.hide_keyboard().unwrap();
    let took = start.elapsed();
    std::thread::sleep(Duration::from_millis(500));
    assert!(!keyboard(&mut d), "the keyboard is away; on screen: {}", seen(&mut d, "wizard-tap"));
    eprintln!("hideKeyboard (first, Wizard) took {took:?}");
    assert!(took < Duration::from_millis(1200), "the first hide took {took:?}");
}

#[test]
fn hide_keyboard_tries_first_what_put_the_app_s_keyboard_away_last_time() {
    // Only a touch beside the field closes the fixture's Wizard keyboard (React Native's
    // default), and hideKeyboard tries a drag and the keyboard's keys before it: ~4 s the first
    // time. The next time in the same app it starts with the touch.
    let Some(mut d) = device() else { return };
    let keyboard = email_keyboard(&mut d, "Wizard");
    let first = std::time::Instant::now();
    d.hide_keyboard().unwrap();
    let first = first.elapsed();
    std::thread::sleep(Duration::from_millis(500));
    assert!(!keyboard(&mut d), "the keyboard is away; on screen: {}", seen(&mut d, "wizard-first"));
    let s = d.screen().unwrap();
    let (x, y) = s.elements.iter().find(|e| e.id == "wizard-email").expect("the email field").bounds.center();
    d.tap(x, y).unwrap();
    settled(&mut d);
    let end = std::time::Instant::now() + Duration::from_secs(3);
    while !keyboard(&mut d) && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(keyboard(&mut d), "the keyboard is up again; on screen: {}", seen(&mut d, "wizard-again"));
    let again = std::time::Instant::now();
    d.hide_keyboard().unwrap();
    let again = again.elapsed();
    std::thread::sleep(Duration::from_millis(500));
    assert!(!keyboard(&mut d), "the keyboard is away again; on screen: {}", seen(&mut d, "wizard-second"));
    eprintln!("hideKeyboard: first {first:?}, again {again:?}");
    assert!(again < Duration::from_millis(1600), "the second hide took {again:?} (the first {first:?})");
}

#[test]
fn what_closed_one_field_s_keyboard_is_not_tried_first_for_another() {
    // The Wizard's keyboard closes only with a touch beside it (mid-screen); the Middle screen's
    // closes with a drag, and its middle is a button. Learnt for the Wizard, the touch tried
    // first on the Middle screen would press it: there the drag still comes first.
    let Some(mut d) = device() else { return };
    let wizard = email_keyboard(&mut d, "Wizard");
    d.hide_keyboard().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(!wizard(&mut d), "the Wizard's keyboard is away; on screen: {}", seen(&mut d, "wizard"));
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Middle");
    let s = d.screen().unwrap();
    let (x, y) = s.elements.iter().find(|e| e.id == "middle-field").expect("the middle field").bounds.center();
    d.tap(x, y).unwrap();
    settled(&mut d);
    assert!(wait_for(&mut d, "Pressed 0", 5).is_some(), "{}", seen(&mut d, "middle"));
    d.hide_keyboard().unwrap();
    settled(&mut d);
    assert!(find(&d.screen().unwrap(), "Pressed 0").is_some(), "the middle button was pressed: {}", seen(&mut d, "middle-pressed"));
}

#[test]
#[ignore = "known gap: a keyboard with no free spot above it, only a button beside the field, is not put away (fails on every base tried, before #131 and before #164)"]
fn hide_keyboard_puts_away_a_keyboard_only_a_drag_closes() {
    // The Middle screen's keyboard has no free spot above it: beside the field there is only
    // the Middle button. hideKeyboard does not put it away (nor must it press the button).
    let Some(mut d) = device() else { return };
    let keyboard = |d: &mut IosDevice| d.screen().unwrap().elements.iter().any(|e| e.has(virtuoso::screen::KEYBOARD) && e.bounds.area() > 0);
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Middle");
    let s = d.screen().unwrap();
    let (x, y) = s.elements.iter().find(|e| e.id == "middle-field").expect("the middle field").bounds.center();
    d.tap(x, y).unwrap();
    settled(&mut d);
    let end = std::time::Instant::now() + Duration::from_secs(3);
    while !keyboard(&mut d) && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(keyboard(&mut d), "the keyboard is up; on screen: {}", seen(&mut d, "drag-only-up"));
    d.hide_keyboard().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(!keyboard(&mut d), "the keyboard is away; on screen: {}", seen(&mut d, "drag-only-away"));
    assert!(find(&d.screen().unwrap(), "Pressed 0").is_some(), "the middle button was pressed: {}", seen(&mut d, "drag-only-pressed"));
}

#[test]
fn the_touch_beside_a_field_presses_nothing() {
    // Only a touch beside the field (or its Return, which submits) closes this keyboard, and a
    // button fills the screen's middle: the touch goes where nothing is pressed, before the
    // keys, and neither count moves.
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Middle touch");
    let s = d.screen().unwrap();
    let (x, y) = s.elements.iter().find(|e| e.id == "middle-field").expect("the middle field").bounds.center();
    d.tap(x, y).unwrap();
    settled(&mut d);
    let keyboard = |d: &mut IosDevice| d.screen().unwrap().elements.iter().any(|e| e.has(virtuoso::screen::KEYBOARD) && e.bounds.area() > 0);
    let end = std::time::Instant::now() + Duration::from_secs(3);
    while !keyboard(&mut d) && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(keyboard(&mut d), "the keyboard is up; on screen: {}", seen(&mut d, "middle-touch"));
    d.hide_keyboard().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(find(&d.screen().unwrap(), "Pressed 0").is_some(), "the middle button was pressed: {}", seen(&mut d, "middle-touch-pressed"));
    // Nor the field's Return, which submits (the keys come after the touch).
    assert!(find(&d.screen().unwrap(), "Submitted 0").is_some(), "the field was submitted: {}", seen(&mut d, "middle-touch-submitted"));
    assert!(!keyboard(&mut d), "the keyboard is away; on screen: {}", seen(&mut d, "middle-touch-hidden"));
}

#[test]
fn the_touch_beside_a_field_leaves_its_scroll_view_where_it_was() {
    // speedrun's Inputs screen: the field at the top of a scroll view, under "Keyboard: hidden".
    // A touch beside it that went up 3% of the screen scrolled the view (a flick, from XCTest's
    // drag), and the line the flow looks for next was carried off the screen. The touch closes
    // the keyboard without moving the view.
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Scroll touch");
    let line = |d: &mut IosDevice| d.screen().unwrap().elements.iter().find(|e| e.id == "scroll-touch-state").map(|e| (e.label().to_string(), e.bounds));
    let (_, before) = line(&mut d).expect("the keyboard line");
    let s = d.screen().unwrap();
    let (x, y) = s.elements.iter().find(|e| e.id == "scroll-touch-field").expect("the field").bounds.center();
    d.tap(x, y).unwrap();
    settled(&mut d);
    let keyboard = |d: &mut IosDevice| d.screen().unwrap().elements.iter().any(|e| e.has(virtuoso::screen::KEYBOARD) && e.bounds.area() > 0);
    let end = std::time::Instant::now() + Duration::from_secs(3);
    while !keyboard(&mut d) && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(keyboard(&mut d), "the keyboard is up; on screen: {}", seen(&mut d, "scroll-touch"));
    d.hide_keyboard().unwrap();
    settled(&mut d);
    assert!(!keyboard(&mut d), "the keyboard is away; on screen: {}", seen(&mut d, "scroll-touch-hidden"));
    let after = line(&mut d);
    assert!(
        matches!(&after, Some((label, b)) if label == "Keyboard: hidden" && (b.top - before.top).abs() <= 2),
        "the view moved: the line was at {before}, now {after:?}; on screen: {}",
        seen(&mut d, "scroll-touch-moved")
    );
    // Nor did the field's Return go (it submits).
    assert!(find(&d.screen().unwrap(), "Submitted 0").is_some(), "the field was submitted: {}", seen(&mut d, "scroll-touch-submitted"));
}

#[test]
fn hide_keyboard_leaves_a_keyboard_nothing_closes_without_failing() {
    // Settings' search field (at the bottom on iOS 26) keeps its keyboard whatever is tried, and
    // a flow that hides it goes on fine: hideKeyboard does what it can, and the flow carries on.
    let Some(mut d) = device() else { return };
    let _up = email_keyboard(&mut d, "Stubborn");
    d.hide_keyboard().expect("hideKeyboard carries on");
}

#[test]
fn launch_arguments_reach_the_app() {
    let Some(mut d) = device() else { return };
    let o = LaunchOptions { stop_app: true, arguments: vec![("greeting".into(), "hi".into())], ..Default::default() };
    d.launch_app(FIXTURE, &o).unwrap();
    let shown = wait_for(&mut d, "Greeting: hi", 10).is_some();
    assert!(shown, "on screen: {}", seen(&mut d, "arguments"));
}

#[test]
fn an_app_that_missed_one_launchs_wait_gets_the_whole_wait_once_it_has_answered() {
    // R15-F-03 (traced run 48432334005): an app that missed the launch's 2.0 s wait for its
    // first trimmed read once got 1.0 s at every launch after, for the agent's life; deep_links'
    // first reads ran past it and fell back to XCTest's whole snapshot (2.2 s, 8.7 s). A trimmed
    // read of the app clears the mark. The fixture's `-firstWindowDelay S` holds its start S
    // seconds.
    // Both slow launches run past any cap, so the test does not hang on when the app answers:
    // the second's wait (the agent's `waitMs`) is the cap it was given, 2.0 s once the mark is
    // cleared, 1.0 s while it is kept. Run 48524502859 put a delay between the caps instead: a
    // 1.5 s start still missed 2.0 s (capped at 2029 ms), and the fixture's first launch, cold,
    // had an ask held until the app was up (answered at 3558 ms after a 2.5 s start).
    let Some(mut d) = device() else { return };
    dismiss_prompts(&mut d);
    let delayed = |s: &str| LaunchOptions { stop_app: true, arguments: vec![("firstWindowDelay".into(), s.into())], ..Default::default() };
    let mut waits = Vec::new();
    // Warm: not the fixture's first start since the agent began.
    d.launch_app(FIXTURE, &LaunchOptions { stop_app: true, ..Default::default() }).unwrap();
    d.screen().unwrap();
    waits.push(("no delay", d.launch_wait().cloned()));
    wait_for(&mut d, "Form", 10).expect("the fixture");
    // Past the 2.0 s wait: the app is marked.
    d.launch_app(FIXTURE, &delayed("4")).unwrap();
    d.screen().unwrap();
    let missed = d.launch_wait().cloned();
    waits.push(("4 s", missed.clone()));
    wait_for(&mut d, "Form", 15).expect("the fixture after a 4 s start");
    // The app answers a trimmed read now: its mark goes.
    d.fresh_screen().unwrap();
    let answered = d.trimmed();
    // Past any cap again: waited for the whole 2.0 s.
    d.launch_app(FIXTURE, &delayed("4")).unwrap();
    d.screen().unwrap();
    let again = d.launch_wait().cloned();
    waits.push(("4 s again", again.clone()));
    wait_for(&mut d, "Form", 15).expect("the fixture after a second 4 s start");
    println!("launch waits: {waits:?}");
    assert_eq!(missed.map(|w| w.first_read), Some("capped".to_string()), "the first 4 s launch's wait was not capped, so nothing was marked: {waits:?}");
    assert!(answered, "no trimmed read of the app after its slow start: {waits:?}");
    let again = again.expect("the second 4 s launch's wait");
    assert_eq!(again.first_read, "capped", "{waits:?}");
    assert!((1800..2600).contains(&again.wait_ms), "the second 4 s launch was waited for {} ms, not the whole 2.0 s: {waits:?}", again.wait_ms);
}

#[test]
fn a_drag_moves_the_content_under_it() {
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Long list");
    wait_for(&mut d, "Row 1", 10).expect("the list");
    let s = d.screen().unwrap();
    let (w, h) = (s.width, s.height);
    d.drag((w / 2, h * 3 / 4), (w / 2, h / 4), 500, 500).unwrap();
    assert!(find(&d.screen().unwrap(), "Row 1").is_none(), "Row 1 dragged off");
}

#[test]
fn media_recording_and_the_keychain() {
    let Some(mut d) = device() else { return };
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("photo.png");
    std::fs::write(&png, d.screenshot().unwrap()).unwrap();
    d.add_media(&[png.as_path()]).unwrap();
    d.clear_keychain().unwrap();
    let video = dir.path().join("run.mp4");
    d.start_recording(&video).unwrap();
    fresh(&mut d, SETTINGS);
    std::thread::sleep(Duration::from_secs(2));
    d.stop_recording().unwrap();
    assert!(std::fs::metadata(&video).map(|m| m.len()).unwrap_or(0) > 1000, "a video was written");
}

#[test]
fn the_runners_scroll_gesture_scrolls_a_list() {
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Long list");
    wait_for(&mut d, "Row 1", 10).expect("the list");
    let s = d.screen().unwrap();
    let (w, h) = (s.width, s.height);
    // scrollUntilVisible's drag: 50 ms, from 75% to 20% of the screen, cancelled at the end.
    d.swipe((w / 2, h * 75 / 100), (w / 2, h * 20 / 100), 50, Lift::Cancel).unwrap();
    settled(&mut d);
    let gone = find(&d.screen().unwrap(), "Row 1").is_none();
    assert!(gone, "Row 1 scrolled off; on screen: {}", seen(&mut d, "scroll"));
}

#[test]
fn the_screen_settles_soon_after_a_scroll() {
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Long list");
    wait_for(&mut d, "Row 1", 10).expect("the list");
    let s = d.screen().unwrap();
    let (w, h) = (s.width, s.height);
    d.swipe((w / 2, h * 75 / 100), (w / 2, h * 20 / 100), 50, Lift::Cancel).unwrap();
    let start = std::time::Instant::now();
    let r = d.settle(Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    let took = start.elapsed();
    assert!(!r.timed_out && took < Duration::from_secs(3), "settled {r:?} in {took:?}");
}

#[test]
fn a_screen_read_is_quick() {
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Long list");
    wait_for(&mut d, "Row 1", 10).expect("the list");
    let mut took = Vec::new();
    for _ in 0..5 {
        let start = std::time::Instant::now();
        d.screen().unwrap();
        took.push(start.elapsed().as_millis());
    }
    took.sort();
    assert!(took[2] < 700, "screen reads took {took:?} ms");
}

/// The first row fully on screen, by its number.
fn first_row(s: &ScreenTree) -> Option<u32> {
    s.elements.iter().filter(|e| e.bounds.top >= 100).filter_map(|e| e.text.strip_prefix("Row ")?.parse().ok()).min()
}

#[test]
fn a_drag_without_a_fling_moves_the_list_about_as_far_as_the_finger() {
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Long list");
    wait_for(&mut d, "Row 1", 10).expect("the list");
    let s = d.screen().unwrap();
    let (w, h) = (s.width, s.height);
    let top = |s: &ScreenTree, t: &str| s.elements.iter().find(|e| e.text == t).map(|e| e.bounds.top);
    let row_h = top(&s, "Row 3").unwrap() - top(&s, "Row 2").unwrap();
    let before = first_row(&s).unwrap();
    // scrollUntilVisible's drag: 55% of the screen, cancelled at the end so nothing coasts.
    d.swipe((w / 2, h * 75 / 100), (w / 2, h * 20 / 100), 50, Lift::Cancel).unwrap();
    settled(&mut d);
    let after = first_row(&d.screen().unwrap()).unwrap();
    let rows = (after - before) as i32;
    let finger = h * 55 / 100 / row_h;
    assert!(rows >= finger / 2 && rows <= finger * 3 / 2, "moved {rows} rows for a {finger}-row drag");
}

#[test]
fn a_system_permission_prompt_shows_over_the_app_and_takes_a_tap() {
    let Some(mut d) = device() else { return };
    // Launched with location unset, as a flow says it (otherwise a launch grants everything).
    let unset = vec![("location".to_string(), "unset".to_string())];
    d.set_permissions(FIXTURE, &unset).unwrap();
    dismiss_prompts(&mut d);
    d.launch_app(FIXTURE, &LaunchOptions { stop_app: true, permissions: unset, ..Default::default() }).unwrap();
    tap_on(&mut d, "Location");
    tap_on(&mut d, "Ask for location");
    let allow = wait_for(&mut d, "Allow While Using App", 10);
    assert!(allow.is_some(), "the prompt; on screen: {}", seen(&mut d, "prompt"));
    tap_on(&mut d, "Allow While Using App");
    let allowed = wait_for(&mut d, "Location: allowed", 10).is_some();
    assert!(allowed, "on screen: {}", seen(&mut d, "allowed"));
}

#[test]
fn turning_the_device_turns_the_screen() {
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    wait_for(&mut d, "Form", 10).expect("the fixture");
    d.set_orientation(virtuoso::device::Orientation::LandscapeLeft).unwrap();
    settled(&mut d);
    let s = d.screen().unwrap();
    d.set_orientation(virtuoso::device::Orientation::Portrait).unwrap();
    settled(&mut d);
    assert!(s.width > s.height, "landscape is wider than tall: {}x{}", s.width, s.height);
    let form = s.elements.iter().find(|e| e.label() == "Form").expect("Form").bounds;
    assert!(form.right <= s.width && form.bottom <= s.height, "Form {form} is on the {}x{} screen", s.width, s.height);
}

#[test]
fn the_notification_centre_opens() {
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    wait_for(&mut d, "Form", 10).expect("the fixture");
    d.open_notifications().unwrap();
    settled(&mut d);
    let s = d.screen().unwrap();
    let springboard = s.elements.iter().any(|e| &*e.package == "com.apple.springboard" && e.bounds.area() > 0);
    let covered = find(&s, "Form").is_none();
    let what = seen(&mut d, "notifications");
    // What SpringBoard's own tree shows while it is open: the mark to tell it by.
    let sb = d.app_screen("com.apple.springboard").map(|s| {
        s.elements.iter().filter(|e| e.bounds.area() > 0 && (!e.id.is_empty() || !e.label().is_empty())).take(40).map(|e| format!("{}#{}[{}]", e.label(), e.id, e.class)).collect::<Vec<_>>().join(", ")
    });
    let what = format!("{what}; SpringBoard: {sb:?}");
    d.press_key(virtuoso::device::Key::Home).unwrap();
    assert!(springboard && covered, "on screen: {what}");
}

#[test]
fn the_app_element_is_not_named_like_text_on_screen() {
    let Some(mut d) = device() else { return };
    fresh(&mut d, SETTINGS);
    wait_for(&mut d, "General", 10).expect("Settings");
    let s = d.screen().unwrap();
    // A sub-screen's back button reads "Settings": the app itself must not, or a tap on that
    // text would take the whole screen.
    let app = s.elements.iter().find(|e| &*e.class == "Application").expect("the app element");
    assert_eq!(app.label(), "", "the app element carries no text");
}

#[test]
fn a_screen_read_carries_the_agents_hash_of_it() {
    // A wait asks for the screen only when it is no longer this one.
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Form");
    let s = d.fresh_screen().unwrap();
    let seq = s.seq.expect("the read's hash");
    assert_eq!(d.screen_unless(seq).unwrap().map(|t| t.elements.len()), None, "a still screen is unchanged");
    assert!(d.screen_unless(seq ^ 1).unwrap().is_some(), "another read's hash: the screen comes");
}

#[test]
fn a_tap_on_an_unchanged_screen_is_checked_and_made_in_one_request() {
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    wait_for(&mut d, "Form", 10).expect("the fixture's list");
    settled(&mut d);
    let s = d.fresh_screen().unwrap();
    let (x, y) = find(&s, "Form").unwrap();
    // Not the screen the lookup read: not tapped, and the screen as it is now comes back.
    let mut other = s.clone();
    other.seq = s.seq.map(|q| q ^ 1);
    let now = d.tap_if_unchanged(&other, x, y).unwrap().expect("the screen, untapped");
    assert!(find(&now, "Form").is_some());
    let s = d.fresh_screen().unwrap();
    assert!(d.tap_if_unchanged(&s, x, y).unwrap().is_none(), "tapped");
    settled(&mut d);
    assert!(wait_for(&mut d, "Subscribe", 10).is_some(), "the tap opened the form: {}", seen(&mut d, "tap-if-unchanged"));
}

#[test]
fn a_tap_returns_without_waiting_for_testmanagerds_answer() {
    // testmanagerd confirms a touch ~250 ms after playing it: the agent returns after the touch
    // and collects the answer before the next one.
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Form");
    let (x, y) = wait_for(&mut d, "Name length: 0", 10).expect("the form");
    let mut took = Vec::new();
    for _ in 0..5 {
        settled(&mut d);
        let start = std::time::Instant::now();
        d.tap(x, y).unwrap();
        took.push(start.elapsed().as_millis());
    }
    took.sort();
    assert!(took[2] < 180, "taps took {took:?} ms");
}

#[test]
fn a_drag_returns_soon_after_it_lifts() {
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Long list");
    wait_for(&mut d, "Row 1", 10).expect("the list");
    let (w, h) = (d.screen().unwrap().width, d.screen().unwrap().height);
    let mut took = Vec::new();
    for _ in 0..3 {
        settled(&mut d);
        let start = std::time::Instant::now();
        // scrollUntilVisible's drag: 390 ms of moves, then the lift.
        d.swipe((w / 2, h * 75 / 100), (w / 2, h * 20 / 100), 50, Lift::Cancel).unwrap();
        took.push(start.elapsed().as_millis());
    }
    took.sort();
    assert!(took[0] < 460, "drags took {took:?} ms");
}

#[test]
fn a_read_fetches_only_what_a_screen_uses_and_reads_the_same() {
    // XCTest's snapshot fetches every attribute of every element; the agent asks for the few a
    // screen uses (WebDriverAgent's attribute snapshot), and the screen is the same.
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Form");
    wait_for(&mut d, "Subscribe", 10).expect("the form");
    settled(&mut d);
    let trimmed = d.fresh_screen().unwrap();
    assert!(d.trimmed(), "the read fetched every attribute");
    let full = d.full_screen().unwrap();
    assert_eq!(trimmed.elements, full.elements);
}

#[test]
fn a_long_press_returns_soon_after_it_lifts() {
    // As a tap does: back 100 ms after the lift, testmanagerd's answer collected before the
    // next touch (XCTest's own press waited for the app to idle first, and for the answer).
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Form");
    let (x, y) = wait_for(&mut d, "Name length: 0", 10).expect("the form");
    let mut took = Vec::new();
    for _ in 0..3 {
        settled(&mut d);
        let start = std::time::Instant::now();
        d.long_press(x, y, 500).unwrap();
        took.push(start.elapsed().as_millis());
    }
    took.sort();
    assert!(took[1] < 680, "500 ms presses took {took:?} ms");
}

#[test]
fn the_clipboard_is_set_in_the_simulator_quickly() {
    // `simctl pbcopy` took ~5 s on a CI runner: the agent sets the pasteboard itself.
    let Some(mut d) = device() else { return };
    let text = format!("copied {}", std::process::id());
    let start = std::time::Instant::now();
    d.set_clipboard(&text).unwrap();
    let took = start.elapsed().as_millis();
    let udid = std::env::var("VIRTUOSO_IOS_DEVICE").unwrap();
    let out = std::process::Command::new("xcrun").args(["simctl", "pbpaste", &udid]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), text);
    assert!(took < 500, "setting the clipboard took {took} ms");
}

#[test]
fn typing_returns_once_the_keys_are_sent() {
    // testmanagerd confirms keys ~250 ms after the last: the settle after typing collects its
    // answer (and the next touch or keys wait for it), typing does not.
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Form");
    let s = d.screen().unwrap();
    let field = s.elements.iter().find(|e| e.id == "name-field").expect("the name field");
    let (x, y) = field.bounds.center();
    d.tap(x, y).unwrap();
    settled(&mut d);
    let start = std::time::Instant::now();
    d.input_text("Grace").unwrap();
    let took = start.elapsed().as_millis();
    settled(&mut d);
    assert!(wait_for(&mut d, "Name length: 5", 5).is_some(), "every key landed");
    // What is left is the first character landing before the rest go (iOS drops keys sent
    // while the keyboard reacts to it): ~0.6 s, against ~1.2 s waiting for the last key too.
    assert!(took < 800, "typing 5 characters took {took} ms");
}

#[test]
fn the_settle_after_typing_does_not_wait_for_the_keyboards_suggestions() {
    // The keyboard's predictive bar (SystemInputAssistantView) offers new words a moment after
    // the field shows the text, and its keys change shift state: the app is done before they
    // are. The settle's signature leaves them out, as speedrun does; reads still show them.
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Form");
    let s = d.screen().unwrap();
    let (x, y) = s.elements.iter().find(|e| e.id == "name-field").expect("the name field").bounds.center();
    d.tap(x, y).unwrap();
    settled(&mut d);
    let mut took = Vec::new();
    for word in ["Grace ", "Hopper "] {
        d.input_text(word).unwrap();
        let start = std::time::Instant::now();
        d.settle(Duration::from_millis(300), Duration::from_secs(5)).unwrap();
        took.push(start.elapsed().as_millis());
    }
    assert!(wait_for(&mut d, "Name length: 13", 5).is_some(), "every key landed");
    eprintln!("settles after typing: {took:?} ms");
    assert!(took.iter().all(|&t| t < 900), "settles after typing took {took:?} ms");
}

#[test]
fn a_tap_on_a_field_with_typing_next_settles_once_the_field_has_the_keyboard() {
    // The typing waits for a focused field itself: the tap's settle ends once the field has
    // focus, not after the keyboard has slid in and the screen held still. Every key lands.
    use virtuoso::device::Act;
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Form");
    let s = d.screen().unwrap();
    let (x, y) = s.elements.iter().find(|e| e.id == "name-field").expect("the name field").bounds.center();
    d.next_step_types(true);
    let start = std::time::Instant::now();
    d.act_and_settle(Act::Tap(x, y), Duration::from_millis(300), Duration::from_secs(5)).unwrap();
    let took = start.elapsed().as_millis();
    d.next_step_types(false);
    d.input_text("Grace").unwrap();
    settled(&mut d);
    assert!(wait_for(&mut d, "Name length: 5", 5).is_some(), "every key landed");
    // How long it took, for the log: the snapshot that sees the focus is taken while the
    // keyboard comes up and can take seconds on a CI runner (2 s for a simulator's first
    // keyboard), so no fixed bound holds there; the benchmark's typing scenarios judge the speed.
    eprintln!("the tap's settle took {took} ms");
}

#[test]
fn a_launchs_grant_is_noted_against_stores_every_grant_changes() {
    // The next run skips the launch's grant while the permission stores are as it left them:
    // they must hold still after a grant, and revoking any service `all` grants must change one.
    use virtuoso::ios::{granted_already, launch_permissions, permission_fingerprint};
    let Some(mut d) = device() else { return };
    let udid = d.id();
    let data = std::path::PathBuf::from(format!("{}/Library/Developer/CoreSimulator/Devices/{udid}/data", std::env::var("HOME").unwrap()));
    let all = launch_permissions(&[]);
    let fp = || permission_fingerprint(&data, &udid, FIXTURE);
    // Set by the flow since: the launch grants afresh, and notes it.
    d.set_permissions(FIXTURE, &all).unwrap();
    fresh(&mut d, FIXTURE);
    std::thread::sleep(Duration::from_secs(2));
    assert!(granted_already(&udid, FIXTURE, &all, &fp()), "the stores changed after the grant: {}", fp());
    let mut checked = 0;
    for service in ["location", "location-always", "photos", "photos-add", "contacts", "calendar", "reminders", "microphone", "motion", "media-library", "siri"] {
        let before = fp();
        let out = std::process::Command::new("xcrun").args(["simctl", "privacy", &udid, "revoke", service, FIXTURE]).output().unwrap();
        if !out.status.success() {
            continue; // not a service this runtime has
        }
        checked += 1;
        // locationd writes its store a moment after simctl returns (CI once read it unchanged
        // right after): the next run, which compares, comes later still.
        let end = std::time::Instant::now() + Duration::from_secs(3);
        while fp() == before && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_ne!(before, fp(), "{service} revoked without a store changing");
    }
    assert!(checked >= 5, "only {checked} services could be revoked");
    d.set_permissions(FIXTURE, &all).unwrap();
}

#[test]
fn permissions_for_different_services_set_at_once_all_land() {
    // The services' `simctl privacy` calls run side by side: each one's setting still lands.
    let Some(mut d) = device() else { return };
    let udid = d.id();
    let db = format!("{}/Library/Developer/CoreSimulator/Devices/{udid}/data/Library/TCC/TCC.db", std::env::var("HOME").unwrap());
    let auth = |service: &str| {
        let sql = format!("SELECT auth_value FROM access WHERE service = '{service}' AND client = '{FIXTURE}';");
        let out = std::process::Command::new("sqlite3").args(["-cmd", ".timeout 5000", &db, &sql]).output().unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let services = [("photos", "kTCCServicePhotos"), ("contacts", "kTCCServiceAddressBook"), ("calendar", "kTCCServiceCalendar")];
    for value in ["deny", "allow"] {
        let perms: Vec<(String, String)> = services.iter().map(|(p, _)| (p.to_string(), value.to_string())).collect();
        let start = std::time::Instant::now();
        d.set_permissions(FIXTURE, &perms).unwrap();
        println!("three services {value}: {} ms", start.elapsed().as_millis());
        for (p, service) in services {
            let got = auth(service);
            assert_eq!(got == "2", value == "allow", "{p} after {value}: auth_value {got:?}");
        }
    }
}

#[test]
fn a_web_link_returns_once_the_browser_is_in_front() {
    // No "Open in" prompt comes for a web link: the wait for one ends when Safari is in front
    // (it used to run its whole 8 s after simctl openurl). The agent finds the app a link
    // opened by its process: a read then is Safari's, not the app going to the background.
    // The agent says which app is in front without a snapshot: Safari's tree is not read to
    // see it (XCTest's first snapshot of a just-launched Safari took 5-8 s on CI).
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    settled(&mut d);
    let start = std::time::Instant::now();
    d.open_link("https://example.com", None, true).unwrap();
    let took = start.elapsed();
    let front = d.screen().ok().and_then(|s| virtuoso::ios::front_app(&s).map(String::from));
    fresh(&mut d, FIXTURE);
    assert_eq!(front.as_deref(), Some("com.apple.mobilesafari"), "openLink took {took:?}");
    assert!(took < Duration::from_secs(5), "openLink took {took:?}");
}

#[test]
fn a_settle_on_a_still_screen_keeps_the_screen_the_host_holds() {
    // The settle names the screen just read; ending on that same screen, the agent sends no
    // tree and the host keeps its own: it must be the screen as a read now finds it. On the
    // fixture's list of screens, where nothing changes (Settings' main screen changes now and
    // then, seconds after it shows: CI saw a settle there end with changed=true).
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    wait_for(&mut d, "Form", 10).expect("the fixture's list");
    settled(&mut d);
    let held = d.fresh_screen().unwrap();
    let start = std::time::Instant::now();
    let s = d.settle(Duration::from_millis(300), Duration::from_secs(5)).unwrap();
    println!("still settle: {:?} {s:?}", start.elapsed());
    let kept = d.screen_to_act_on().unwrap();
    let now = d.fresh_screen().unwrap();
    let labels = |t: &ScreenTree| t.elements.iter().map(|e| (e.label().to_string(), e.bounds)).collect::<Vec<_>>();
    assert_eq!((kept.seq, labels(&kept)), (now.seq, labels(&now)), "the kept screen is the one a read finds");
    assert!(!s.changed, "{s:?}");
    assert_eq!((kept.seq, labels(&kept)), (held.seq, labels(&held)), "the still screen read again");
}

#[test]
fn a_settle_on_a_still_screen_ends_soon_after_its_quiet_time() {
    // Only a snapshot ends a settle: the last one is taken the moment noChange ms have passed,
    // not on the next 50 ms beat after it (up to a beat late, half of one on average). What is
    // left past the quiet time is about one read of the screen: the snapshot and its walk.
    let Some(mut d) = device() else { return };
    fresh(&mut d, SETTINGS);
    assert!(wait_for(&mut d, "General", 10).is_some());
    settled(&mut d);
    let seq = d.fresh_screen().unwrap().seq.expect("the read's hash");
    let mut reads = Vec::new();
    for _ in 0..5 {
        let start = std::time::Instant::now();
        assert!(d.screen_unless(seq).unwrap().is_none(), "Settings' main screen holds still");
        reads.push(start.elapsed().as_millis() as i64);
    }
    reads.sort();
    let read = reads[2];
    let mut past = Vec::new();
    // Quiet times a few ms apart: where the old beat fell differs for each.
    for quiet in (300u64..460).step_by(20) {
        d.fresh_screen().unwrap();
        let start = std::time::Instant::now();
        let s = d.settle(Duration::from_millis(quiet), Duration::from_secs(5)).unwrap();
        let took = start.elapsed().as_millis() as i64;
        assert!(!s.changed && !s.timed_out, "{s:?}");
        past.push(took - quiet as i64 - read);
    }
    let mean = past.iter().sum::<i64>() / past.len() as i64;
    assert!(mean < 15, "settles ended {past:?} ms past their quiet time and a read ({read} ms)");
}

/// The agent's resident memory, in KB: the UI test runner's process (the simulator's processes
/// are the Mac's).
fn agent_rss_kb() -> u64 {
    let out = std::process::Command::new("ps").args(["-axo", "rss=,comm="]).output().expect("ps");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.contains("VirtuosoAgent-Runner"))
        .filter_map(|l| l.split_whitespace().next()?.parse().ok())
        .max()
        .expect("the agent's process (VirtuosoAgent-Runner)")
}

#[test]
fn the_agents_memory_stays_flat_over_many_requests() {
    // Its one test never returns, so XCTest's pool around it never drains: what each request
    // autoreleases goes when it is answered.
    let Some(mut d) = device() else { return };
    fresh(&mut d, SETTINGS);
    wait_for(&mut d, "General", 10).expect("Settings");
    for _ in 0..30 {
        d.full_screen().unwrap();
    }
    let before = agent_rss_kb();
    for _ in 0..200 {
        d.full_screen().unwrap();
    }
    let grew = agent_rss_kb().saturating_sub(before);
    println!("the agent grew {grew} KB over 200 whole reads");
    assert!(grew < 15_000, "the agent grew {grew} KB over 200 whole reads");
}

#[test]
fn the_agents_memory_stays_flat_through_a_long_settle() {
    // A settle takes a snapshot every ~55 ms: each one's garbage goes with its iteration, not
    // at the end of the request.
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::Arc;
    let Some(mut d) = device() else { return };
    // The fixture's list of screens: nothing on it changes. (Settings' main screen changes now
    // and then, seconds after it shows, and a change ends the settle after 0.2 s of quiet.)
    fresh(&mut d, FIXTURE);
    wait_for(&mut d, "Form", 10).expect("the fixture's list");
    settled(&mut d);
    let before = agent_rss_kb();
    let (done, peak) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(before)));
    let watch = {
        let (done, peak) = (done.clone(), peak.clone());
        std::thread::spawn(move || {
            while !done.load(Ordering::Relaxed) {
                peak.fetch_max(agent_rss_kb(), Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(100));
            }
        })
    };
    // Eight seconds of a still screen: ~140 snapshots in one request.
    let start = std::time::Instant::now();
    let s = d.settle(Duration::from_secs(8), Duration::from_secs(10));
    let took = start.elapsed();
    done.store(true, Ordering::Relaxed);
    watch.join().unwrap();
    let s = s.unwrap();
    assert!(!s.changed && !s.timed_out && took >= Duration::from_millis(7900), "{s:?} after {took:?}");
    let grew = peak.load(Ordering::Relaxed).saturating_sub(before);
    println!("the agent grew {grew} KB at most in an 8 s settle (from {before} KB)");
    assert!(grew < 10_000, "the agent grew {grew} KB at most in an 8 s settle");
}

#[test]
fn hide_keyboard_returns_soon_after_the_keyboard_goes() {
    // The keyboard is found, and watched for going, in snapshots of only the attributes a
    // screen uses, every 10 ms (XCTest's queries snapshot the whole app with every attribute,
    // and were looked at every 30 ms).
    let Some(mut d) = device() else { return };
    let keyboard = |d: &mut IosDevice| d.screen().unwrap().elements.iter().any(|e| e.has(virtuoso::screen::KEYBOARD) && e.bounds.area() > 0);
    let mut took = Vec::new();
    for _ in 0..3 {
        fresh(&mut d, FIXTURE);
        tap_on(&mut d, "Form");
        let s = d.screen().unwrap();
        let (x, y) = s.elements.iter().find(|e| e.id == "name-field").expect("the name field").bounds.center();
        d.tap(x, y).unwrap();
        settled(&mut d);
        let end = std::time::Instant::now() + Duration::from_secs(3);
        while !keyboard(&mut d) && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(200));
        }
        assert!(keyboard(&mut d), "the keyboard is up; on screen: {}", seen(&mut d, "keyboard-timed"));
        let start = std::time::Instant::now();
        d.hide_keyboard().unwrap();
        took.push(start.elapsed().as_millis());
        settled(&mut d);
        assert!(!keyboard(&mut d), "the keyboard is away");
    }
    took.sort();
    println!("hideKeyboard took {took:?} ms");
    // The Form's keyboard stays up after the swipe down: a second's wait for it to go, then its
    // Return key. That took ~2.85 s on the macOS runner (the 30 ms `exists` looks before it took
    // ~0.1-0.2 s more: from the swipe to the Return key 2.10-2.26 s in the agent's log, now
    // 2.03-2.06 s). The bound leaves CI room over that, and catches a wait gone wrong.
    assert!(took[1] < 3500, "hideKeyboard took {took:?} ms");
}

#[test]
fn the_appearance_is_set_by_the_agent_as_simctl_sets_it() {
    // XCUIDevice.appearance in the agent, not `simctl ui appearance` (a process and a
    // CoreSimulator round trip each, about a second on CI): the simulator's own setting, as
    // simctl reads it back, and an app sees the same as under simctl's.
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    let udid = d.id();
    let simctl_says = || {
        let out = std::process::Command::new("xcrun").args(["simctl", "ui", &udid, "appearance"]).output().unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    // What the fixture says it draws in, started afresh.
    let drawn = |d: &mut IosDevice| {
        fresh(d, FIXTURE);
        wait_for(d, "Form", 10).expect("the fixture");
        d.screen().unwrap().elements.iter().find(|e| e.label().starts_with("Appearance: ")).map(|e| e.label().to_string())
    };
    let mut took = Vec::new();
    for (on, name) in [(true, "dark"), (false, "light"), (true, "dark"), (false, "light")] {
        let n = virtuoso::ios::simctl_runs();
        let start = std::time::Instant::now();
        d.set_dark_mode(Some(on)).unwrap();
        took.push(start.elapsed().as_millis());
        assert_eq!(virtuoso::ios::simctl_runs(), n, "{name} set by simctl");
        assert_eq!(simctl_says(), name, "simctl reads back {name}");
        assert_eq!(d.dark_mode().unwrap(), on);
    }
    // An app sees what it sees under simctl's setting. (Apps on CI's simulator draw in light
    // whichever sets it, a running one or one started after: the check is that they agree.)
    for (on, name) in [(true, "dark"), (false, "light")] {
        d.set_dark_mode(Some(on)).unwrap();
        let by_agent = drawn(&mut d);
        std::process::Command::new("xcrun").args(["simctl", "ui", &udid, "appearance", name]).output().unwrap();
        let by_simctl = drawn(&mut d);
        println!("in {name}, the fixture says {by_agent:?} (set by the agent), {by_simctl:?} (by simctl)");
        assert_eq!(by_agent, by_simctl, "in {name}");
    }
    // Settings in front again, held still, as the tests after this one find the simulator (the
    // home key's read raced the switch to the home screen after this test's relaunches).
    fresh(&mut d, SETTINGS);
    wait_for(&mut d, "General", 10).expect("Settings");
    settled(&mut d);
    println!("the appearance was set in {took:?} ms");
}

#[test]
fn hide_keyboard_presses_a_key_once_under_both_its_names() {
    // The return key is "Return" by its identifier and "return" by its label: one press, not
    // two. On the Wizard's email field Return adds a line and leaves the keyboard up (a touch
    // beside the field closes it), so each press shows in the field.
    let Some(mut d) = device() else { return };
    let keyboard = email_keyboard(&mut d, "Wizard");
    d.hide_keyboard().unwrap();
    std::thread::sleep(Duration::from_secs(1));
    assert!(!keyboard(&mut d), "the keyboard is away; on screen: {}", seen(&mut d, "wizard-once"));
    let s = d.fresh_screen().unwrap();
    let text = s.elements.iter().find(|e| e.id == "wizard-email").expect("the email field").text.to_string();
    let lines = text.matches('\n').count();
    assert!(lines <= 1, "Return pressed {lines} times: the field says {text:?}");
}

#[test]
fn hide_keyboard_gives_up_soon_on_an_attempt_that_moves_nothing() {
    // The Wizard's keyboard stays up after the drag and after its Return key: each attempt that
    // moved nothing waited out a whole second before the next (the touch beside the field that
    // closes it came ~5 s in). The drag and the swipes go through testmanagerd, the key is
    // tapped at its frame, and an attempt is given up once the keyboard has not moved for a
    // moment after it.
    let Some(mut d) = device() else { return };
    let mut took = Vec::new();
    for _ in 0..3 {
        let keyboard = email_keyboard(&mut d, "Wizard");
        let start = std::time::Instant::now();
        d.hide_keyboard().unwrap();
        took.push(start.elapsed().as_millis());
        settled(&mut d);
        assert!(!keyboard(&mut d), "the keyboard is away; on screen: {}", seen(&mut d, "wizard-timed"));
    }
    took.sort();
    println!("hideKeyboard on the Wizard took {took:?} ms");
    assert!(took[1] < 3000, "hideKeyboard took {took:?} ms");
}

#[test]
fn a_key_returns_without_waiting_for_testmanagerds_answer() {
    // As typing: back once the key is sent; the settle after it (and the next touch or keys)
    // collects testmanagerd's answer, ~250 ms after the key.
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Form");
    let s = d.screen().unwrap();
    let (x, y) = s.elements.iter().find(|e| e.id == "name-field").expect("the name field").bounds.center();
    d.tap(x, y).unwrap();
    settled(&mut d);
    let mut took = Vec::new();
    for _ in 0..5 {
        settled(&mut d);
        let start = std::time::Instant::now();
        d.press_key(virtuoso::device::Key::Space).unwrap();
        took.push(start.elapsed().as_millis());
    }
    settled(&mut d);
    took.sort();
    assert!(wait_for(&mut d, "Name length: 5", 5).is_some(), "every key landed; on screen: {}", seen(&mut d, "space-keys"));
    assert!(took[2] < 150, "keys took {took:?} ms");
}

#[test]
fn a_launchs_grant_stands_when_a_store_is_rewritten_with_the_apps_permissions_unchanged() {
    // locationd saves its clients ~10 s after a grant, after the run has ended (CI's trace: the
    // first run after the warm-up granted everything again for that alone). The app's own TCC
    // rows and location authorization, as they were right after the grant, still say it stands;
    // a service revoked since does not.
    use virtuoso::ios::{grant_still_stands, launch_permissions};
    let Some(mut d) = device() else { return };
    let udid = d.id();
    let data = std::path::PathBuf::from(format!("{}/Library/Developer/CoreSimulator/Devices/{udid}/data", std::env::var("HOME").unwrap()));
    let all = launch_permissions(&[]);
    // Set by the flow since (photos allowed on its own: earlier tests left it denied, and
    // `grant all` leaves a service's own row as it is): the launch grants afresh, and notes it.
    d.set_permissions(FIXTURE, &[("photos".into(), "allow".into())]).unwrap();
    fresh(&mut d, FIXTURE);
    std::thread::sleep(Duration::from_secs(1));
    // A rewrite with the same content: a new time on the file.
    let plist = data.join("Library/Caches/locationd/clients.plist");
    assert!(std::process::Command::new("touch").arg(&plist).status().unwrap().success());
    assert!(grant_still_stands(&udid, FIXTURE, &all), "the app's permissions are as granted");
    let out = std::process::Command::new("xcrun").args(["simctl", "privacy", &udid, "revoke", "photos", FIXTURE]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let before = virtuoso::ios::permission_content_of(&udid, FIXTURE);
    // tccd writes a moment after simctl returns, as locationd does.
    let end = std::time::Instant::now() + Duration::from_secs(3);
    while grant_still_stands(&udid, FIXTURE, &all) && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
    }
    let after = virtuoso::ios::permission_content_of(&udid, FIXTURE);
    assert!(!grant_still_stands(&udid, FIXTURE, &all), "photos revoked since: the app holds {before:?}, then {after:?}");
    d.set_permissions(FIXTURE, &all).unwrap();
}

/// Prototype (VIRTUOSO_PROTOTYPE=1, the workflow's `prototype` input): how long a long list takes
/// to bring a far row on screen, scrollUntilVisible's step drags against flinging the list while
/// the row is not mounted and stopping it once it shows.
#[test]
fn prototype_fling_and_catch_a_long_list() {
    use virtuoso::flow::parse_flow;
    use virtuoso::runner::{FlowStatus, RunOptions, Runner};
    if std::env::var_os("VIRTUOSO_PROTOTYPE").is_none() {
        return;
    }
    let Some(mut d) = device() else { return };
    let target = "Row 150";
    let labels = |s: &ScreenTree| s.elements.iter().map(|e| e.label().to_string()).filter(|l| l.starts_with("Row ")).collect::<Vec<_>>().join(",");
    // A: scrollUntilVisible, as the runner does it today.
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Long list");
    wait_for(&mut d, "Row 1", 10).expect("the list");
    let flow = parse_flow(&format!("appId: {FIXTURE}\n---\n- scrollUntilVisible:\n    element: \"{target}\"\n    timeout: 120000\n"), None).unwrap();
    let start = std::time::Instant::now();
    let r = Runner::new(&mut *d, RunOptions::default()).run_flow(&flow);
    let a = start.elapsed();
    println!("PROTOTYPE A scrollUntilVisible: {a:?} {:?} {:?}", r.status, r.error);
    assert_eq!(r.status, FlowStatus::Passed);
    // B: fling while the row is not mounted, watching the rows go by; stop the list once it shows.
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Long list");
    wait_for(&mut d, "Row 1", 10).expect("the list");
    let s = d.screen().unwrap();
    let (w, h) = (s.width, s.height);
    let start = std::time::Instant::now();
    let (mut flings, mut reads, mut seen_at) = (0, 0, None);
    'outer: while start.elapsed() < Duration::from_secs(120) {
        d.swipe((w / 2, h * 80 / 100), (w / 2, h * 20 / 100), 80, Lift::Fling).unwrap();
        flings += 1;
        let mut last = String::new();
        loop {
            let s = d.screen().unwrap();
            reads += 1;
            if find(&s, target).is_some() {
                seen_at = Some(start.elapsed());
                break 'outer;
            }
            let now = labels(&s);
            if now == last {
                break;
            }
            last = now;
        }
    }
    // A touch held still where the list is: it stops a moving list (a tap on a row once stopped
    // would press it).
    d.swipe((w / 2, h / 2), (w / 2, h / 2), 50, Lift::Cancel).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let after = d.screen().unwrap();
    let visible = find(&after, target).is_some();
    let b = start.elapsed();
    println!("PROTOTYPE B fling-and-catch: {b:?}; {flings} flings, {reads} reads, row seen at {seen_at:?}, still visible after the stop: {visible}; rows now {}", labels(&after));
}

/// Prototype (VIRTUOSO_PROTOTYPE=1, with the benchmark's Tester Army app installed): its Huge
/// Virtualized List (512 rows, React Native's FlatList, which mounts rows well ahead of the
/// screen), scrollUntilVisible to row 512 against flinging while the row is not mounted, a still
/// touch to stop the list once it is, and scrollUntilVisible for the last of the way.
#[test]
fn prototype_fling_and_catch_the_benchmark_huge_list() {
    use virtuoso::flow::parse_flow;
    use virtuoso::runner::{FlowStatus, RunOptions, Runner};
    if std::env::var_os("VIRTUOSO_PROTOTYPE").is_none() {
        return;
    }
    let Some(mut d) = device() else { return };
    const TAM: &str = "dev.e2e.benchmark";
    let open = parse_flow(&format!("appId: {TAM}\n---\n- launchApp:\n    clearState: true\n- tapOn:\n    id: Huge Virtualized List\n- assertVisible: Row 0001\n"), None).unwrap();
    let to_512 = parse_flow(&format!("appId: {TAM}\n---\n- scrollUntilVisible:\n    element:\n      id: row-512\n    timeout: 240000\n"), None).unwrap();
    let run = |d: &mut IosDevice, f: &virtuoso::flow::Flow| Runner::new(d, RunOptions::default()).run_flow(f);
    let r = run(&mut d, &open);
    if r.status != FlowStatus::Passed {
        println!("PROTOTYPE skipped: the benchmark app did not open ({:?})", r.error);
        return;
    }
    // A: scrollUntilVisible, as the runner does it today.
    let start = std::time::Instant::now();
    let r = run(&mut d, &to_512);
    let a = start.elapsed();
    println!("PROTOTYPE A scrollUntilVisible to row 512: {a:?} {:?}", r.status);
    // B: fling while row 512 is not in the tree, stop the list once it is, then the last of the
    // way as A goes.
    assert_eq!(run(&mut d, &open).status, FlowStatus::Passed);
    let s = d.screen().unwrap();
    let (w, h) = (s.width, s.height);
    let mounted = |s: &ScreenTree| s.elements.iter().any(|e| e.id == "row-512");
    let start = std::time::Instant::now();
    let (mut flings, mut reads, mut seen_at) = (0, 0, None);
    'outer: while start.elapsed() < Duration::from_secs(240) {
        d.swipe((w / 2, h * 80 / 100), (w / 2, h * 20 / 100), 80, Lift::Fling).unwrap();
        flings += 1;
        let mut last = String::new();
        loop {
            let s = d.screen().unwrap();
            reads += 1;
            if mounted(&s) {
                seen_at = Some(start.elapsed());
                break 'outer;
            }
            // The rows mounted now: the same twice, the list has stopped.
            let rows = s.elements.iter().filter(|e| e.id.starts_with("row-")).map(|e| e.id.to_string()).collect::<Vec<_>>().join(",");
            if rows == last {
                break;
            }
            last = rows;
        }
    }
    // Rows here answer a tap ("Found Row …"), so a still touch goes only to a list still moving:
    // on one that has stopped (at the end, say) it would tap a row.
    let rows = |s: &ScreenTree| s.elements.iter().filter(|e| e.id.starts_with("row-")).map(|e| e.id.to_string()).collect::<Vec<_>>().join(",");
    let (one, two) = (rows(&d.screen().unwrap()), rows(&d.screen().unwrap()));
    let moving = one != two;
    if moving {
        d.swipe((w / 2, h / 2), (w / 2, h / 2), 50, Lift::Cancel).unwrap();
    }
    let caught = start.elapsed();
    let after = d.screen().unwrap();
    // A row mounted off the screen is in the tree with its place (no size): the list overshot
    // it when it is above the screen, and the last of the way goes back up.
    let top = after.elements.iter().find(|e| e.id == "row-512").map(|e| e.bounds.top);
    let direction = if top.is_some_and(|t| t < 0) { "UP" } else { "DOWN" };
    println!("PROTOTYPE B after the stop (moving {moving}): row 512 at top {top:?}, scrolling {direction}");
    let last_way = parse_flow(&format!("appId: {TAM}\n---\n- scrollUntilVisible:\n    element:\n      id: row-512\n    direction: {direction}\n    timeout: 240000\n"), None).unwrap();
    let r = run(&mut d, &last_way);
    let b = start.elapsed();
    println!("PROTOTYPE B fling-and-catch to row 512: {b:?} {:?}; {flings} flings, {reads} reads, mounted at {seen_at:?}, stopped at {caught:?}, the last of the way {:?}", r.status, b - caught);
}

/// How long a lookup waits on the tree in the text recognition tests: the fallback comes after.
const DRAWN_WAIT: Duration = Duration::from_secs(2);

/// Runs `steps` on the fixture as it is (no launch), each lookup waiting DRAWN_WAIT on the tree.
fn run_steps(d: &mut IosDevice, steps: &str) -> virtuoso::runner::FlowResult {
    use virtuoso::runner::{RunOptions, Runner};
    let flow = virtuoso::flow::parse_flow(&format!("appId: {FIXTURE}\n---\n{steps}"), None).unwrap();
    let opts = RunOptions { lookup_timeout: DRAWN_WAIT, optional_lookup_timeout: DRAWN_WAIT, ..RunOptions::default() };
    Runner::new(d, opts).run_flow(&flow)
}

/// What each step past its tree wait took (the recognition's cost, one screenshot and one Vision
/// pass, plus the tap or nothing): printed, and each under `limit`.
fn recognition_costs(r: &virtuoso::runner::FlowResult, limit: Duration) {
    for s in &r.steps {
        let past = s.duration.saturating_sub(DRAWN_WAIT);
        println!("{}: {:?} ({past:?} past the tree's wait)", s.name, s.duration);
        assert!(past < limit, "{} took {past:?} past its wait", s.name);
    }
}

#[test]
fn a_text_drawn_only_in_pixels_is_tapped_after_the_tree_lookup_fails() {
    // M004: words drawn on a canvas hidden from accessibility. The lookup waits its time on the
    // tree, then looks in the text Vision reads in a screenshot, and taps the word's centre.
    use virtuoso::runner::FlowStatus;
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Drawn");
    assert!(wait_for(&mut d, "Last drawn tap: none", 10).is_some(), "the Drawn screen; on screen: {}", seen(&mut d, "drawn"));
    let tree = d.screen().unwrap();
    assert!(tree.elements.iter().all(|e| !e.label().contains("word") && !e.label().contains("pixels")), "the tree has no drawn text: {}", seen(&mut d, "drawn-tree"));
    let r = run_steps(&mut d, "- tapOn: Right word\n- assertVisible: \"Last drawn tap: right\"\n- tapOn: left WORD\n- assertVisible: \"Last drawn tap: left\"\n- assertVisible: Drawn only in pixels\n- assertVisible: \".*only in.*\"\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}; on screen: {}", r.error, seen(&mut d, "drawn-tap"));
    recognition_costs(&r, Duration::from_secs(5));
    // A part of a drawn line is no match, as a part of an element's text is none.
    let r = run_steps(&mut d, "- assertVisible: Drawn only\n");
    assert_eq!(r.status, FlowStatus::Failed, "a part of the line matched");
    assert!(r.error.as_deref().unwrap_or("").contains("recognised on screen"), "{:?}", r.error);
}

#[test]
fn assert_not_visible_looks_only_in_the_tree() {
    // The tree has no "Drawn only in pixels", though the screen draws it: an absence check reads
    // the tree alone (as Maestro's does), so it passes at once, with no recognition.
    use virtuoso::runner::FlowStatus;
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Drawn");
    assert!(wait_for(&mut d, "Last drawn tap: none", 10).is_some(), "the Drawn screen; on screen: {}", seen(&mut d, "drawn"));
    let r = run_steps(&mut d, "- assertNotVisible: Drawn only in pixels\n- assertNotVisible: Never drawn anywhere\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    for s in &r.steps {
        println!("{}: {:?} (tree only)", s.name, s.duration);
        assert!(s.duration < Duration::from_secs(1), "{} took {:?}", s.name, s.duration);
    }
}

#[test]
fn text_recognition_turned_off_leaves_the_lookup_to_the_tree() {
    use virtuoso::runner::FlowStatus;
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Drawn");
    assert!(wait_for(&mut d, "Last drawn tap: none", 10).is_some(), "the Drawn screen; on screen: {}", seen(&mut d, "drawn"));
    std::env::set_var("VIRTUOSO_TEXT_RECOGNITION", "0");
    let off = run_steps(&mut d, "- assertVisible: Drawn only in pixels\n");
    std::env::remove_var("VIRTUOSO_TEXT_RECOGNITION");
    assert_eq!(off.status, FlowStatus::Failed, "found with recognition off");
    let on = run_steps(&mut d, "- assertVisible: Drawn only in pixels\n");
    assert_eq!(on.status, FlowStatus::Passed, "{:?}", on.error);
}

#[test]
fn a_part_of_a_merged_label_is_tapped_where_it_is_drawn() {
    // M011: the form is one accessibility element, "SIGN IN" a part of its label; it is drawn
    // inside the form (the button) and once above it (a decoy). The tap lands on the button.
    use virtuoso::runner::FlowStatus;
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Merged");
    assert!(wait_for(&mut d, "Nothing tapped", 10).is_some(), "the Merged screen; on screen: {}", seen(&mut d, "merged"));
    let tree = d.screen().unwrap();
    assert!(tree.elements.iter().any(|e| e.label().contains(", SIGN IN") || e.label().contains(",SIGN IN")), "one element's label has SIGN IN as a part: {}", seen(&mut d, "merged-tree"));
    assert!(find(&tree, "SIGN IN").is_none(), "no element of its own for SIGN IN: {}", seen(&mut d, "merged-tree"));
    let r = run_steps(&mut d, "- tapOn: SIGN IN\n- assertVisible: Signed in\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}; on screen: {}", r.error, seen(&mut d, "merged-tap"));
    recognition_costs(&r, Duration::from_secs(5));
}

#[test]
fn a_lone_symbol_merged_into_a_label_is_tapped_where_it_is_drawn() {
    // tam/broken_accessibility: the form is one element, "→" a part of its label, drawn white
    // on a green round button with no element of its own. Vision reads the words, never the
    // arrow: the agent renders "→" in the system font and the host finds it in the form.
    use virtuoso::runner::FlowStatus;
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Glyph");
    assert!(wait_for(&mut d, "Locked", 10).is_some(), "the Glyph screen; on screen: {}", seen(&mut d, "glyph"));
    let tree = d.screen().unwrap();
    assert!(tree.elements.iter().any(|e| e.label().ends_with(", →")), "one element's label has → as a part: {}", seen(&mut d, "glyph-tree"));
    assert!(find(&tree, "→").is_none(), "no element of its own for →: {}", seen(&mut d, "glyph-tree"));
    // Each part of a look on its own, for the step's account below: what a tap's lookup pays
    // past the tree.
    let form = tree.elements.iter().position(|e| e.label().ends_with(", →")).unwrap();
    let mut timed = Vec::new();
    let mut time = |what: &str, start: std::time::Instant| timed.push(format!("{what} {} ms", start.elapsed().as_millis()));
    let start = std::time::Instant::now();
    let glyphs = d.render_glyph("→", &virtuoso::glyph::SIZES).unwrap().expect("the agent renders →");
    time("renderings", start);
    let start = std::time::Instant::now();
    let png = d.screenshot().unwrap();
    time("screenshot", start);
    let start = std::time::Instant::now();
    let shot = virtuoso::image_util::decode(&png).unwrap();
    time("decode", start);
    let start = std::time::Instant::now();
    let (found, work) = virtuoso::glyph::locate_counted(&shot, &tree, form, &glyphs);
    time(&format!("locate ({work} products, {found:?})"), start);
    let start = std::time::Instant::now();
    let _ = d.recognize_text();
    time("Vision (not paid when the rendering finds it)", start);
    println!("a look's parts: {}", timed.join(", "));
    let r = run_steps(&mut d, "- tapOn: →\n- assertVisible: Access granted\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}; on screen: {}", r.error, seen(&mut d, "glyph-tap"));
    recognition_costs(&r, Duration::from_secs(5));
}

#[test]
fn a_tap_returns_soon_after_its_lift() {
    // r4 M040: a tap came back 100 ms after its lift; the settle after it cannot end before
    // testmanagerd confirms the touch (~250 ms after the lift) anyway, and a settle with no
    // change counts its quiet time from its own start. 30 ms after the lift now: a tap's round
    // trip well under 100 ms.
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Form");
    let (x, y) = wait_for(&mut d, "Name length: 0", 10).expect("the form");
    let mut took = Vec::new();
    for _ in 0..5 {
        settled(&mut d);
        let start = std::time::Instant::now();
        d.tap(x, y).unwrap();
        took.push(start.elapsed().as_millis());
    }
    took.sort();
    assert!(took[2] < 100, "taps took {took:?} ms");
}

#[test]
fn a_checked_tap_reads_the_screen_even_right_after_its_settle() {
    // r4 M078 dropped: a checked tap within 150 ms of the agent's own settle went in without
    // reading the screen again, and in A/B run 46312227616 a keypad tap on app/profile's PIN
    // screen (a screen each tap changes) never reached the app ("3 of 4 digits"). A checked tap
    // always compares the screen as it is now with the one the host looked the element up on,
    // right after a settle as after a read of the host's own.
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Form");
    let (x, y) = wait_for(&mut d, "Name length: 0", 10).expect("the form");
    settled(&mut d);
    let kept = d.screen().unwrap();
    d.tap_if_unchanged_and_settle(&kept, x, y, Duration::from_millis(300), Duration::from_secs(5)).unwrap().expect("tapped");
    let right_after = d.agent_trace().to_string();
    std::thread::sleep(Duration::from_millis(300));
    let read = d.fresh_screen().unwrap();
    d.tap_if_unchanged_and_settle(&read, x, y, Duration::from_millis(300), Duration::from_secs(5)).unwrap().expect("tapped");
    let after_read = d.agent_trace().to_string();
    assert!(right_after.contains("1 tap check read"), "right after its settle: {right_after}");
    assert!(after_read.contains("1 tap check read"), "after a read of its own: {after_read}");
}

#[test]
fn confetti_does_not_hold_a_tap_settle() {
    // r4 M015: app/timing's confetti tap took 24-26 snapshots and 2.8 s to settle, three times
    // a run (round 3's traced run 45546137048): pieces with no id or label, thrown anew on
    // every read, changed most of the screen's marks, so they were never restless. Such
    // decoration is left out of settle signatures: the settle ends on the counter's change.
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Confetti");
    let (x, y) = wait_for(&mut d, "Throw", 10).expect("the confetti screen");
    settled(&mut d);
    let mut took = Vec::new();
    for n in 1..=3 {
        let start = std::time::Instant::now();
        let s = d.act_and_settle(virtuoso::device::Act::Tap(x, y), Duration::from_millis(300), Duration::from_secs(10)).unwrap();
        took.push(start.elapsed().as_millis());
        assert!(s.changed && !s.timed_out, "{s:?}");
        assert!(wait_for(&mut d, &format!("Thrown: {n}"), 2).is_some(), "{}", seen(&mut d, "confetti"));
        // The pieces stop before the next throw.
        std::thread::sleep(Duration::from_secs(3));
    }
    took.sort();
    assert!(took[1] < 1000, "settles took {took:?} ms");
}

/// iOS 26's Settings adds rows a moment after a cleared launch (the "Ready for Apple
/// Intelligence" follow-up, above General; the Apple Account row): on macos-26 the Settings
/// flows failed at random (taps 0/5: tapOn General opened Apple Intelligence & Siri; scroll's
/// scrollUntilVisible ended on the launch's read, and the row then sat below the screen).
/// Each flow clears Settings' data first, as the benchmark does, five times over.
#[test]
fn settings_after_a_cleared_launch_is_read_once_its_rows_stop_changing() {
    use virtuoso::flow::parse_flow;
    use virtuoso::runner::{FlowStatus, RunOptions, Runner};
    let Some(mut d) = device() else { return };
    let tap = parse_flow(&format!("appId: {SETTINGS}\n---\n- launchApp:\n    clearState: true\n- tapOn: General\n- assertVisible: About\n"), None).unwrap();
    let scroll = parse_flow(
        &format!("appId: {SETTINGS}\n---\n- launchApp:\n    clearState: true\n- scrollUntilVisible:\n    element: Privacy & Security\n    direction: DOWN\n- tapOn: Privacy & Security\n- assertVisible: Location Services\n"),
        None,
    )
    .unwrap();
    let mut failed = Vec::new();
    for n in 0..5 {
        for (name, flow) in [("tap", &tap), ("scroll", &scroll)] {
            dismiss_prompts(&mut d);
            let r = Runner::new(&mut *d, RunOptions::default()).run_flow(flow);
            if r.status != FlowStatus::Passed {
                failed.push(format!("{name} {n}: {:?}", r.error));
            }
        }
    }
    assert!(failed.is_empty(), "{failed:?}; on screen: {}", seen(&mut d, "settings-rows"));
}

#[test]
fn a_second_hide_keyboard_on_a_field_nothing_closes_returns_at_once() {
    // r4 M012: Settings' search keyboard never goes, and every hideKeyboard tried the drag, two
    // touches beside the field and the keys first (5.1 s a run in round 3's trace, 45546137048).
    // Once nothing closed a field's keyboard, the next hideKeyboard on that field leaves it at
    // once: the same end state, the keyboard still up.
    let Some(mut d) = device() else { return };
    let keyboard = email_keyboard(&mut d, "Stubborn");
    let first = std::time::Instant::now();
    d.hide_keyboard().unwrap();
    let first = first.elapsed();
    assert!(keyboard(&mut d), "nothing closes the Stubborn keyboard; on screen: {}", seen(&mut d, "stubborn-first"));
    let again = std::time::Instant::now();
    d.hide_keyboard().unwrap();
    let again = again.elapsed();
    println!("hideKeyboard on the Stubborn field: first {first:?}, again {again:?}");
    assert!(keyboard(&mut d), "the keyboard is still up");
    assert!(again < Duration::from_millis(400), "the second hide took {again:?} (the first {first:?})");
}

#[test]
fn the_settle_after_hide_keyboard_starts_from_gones_last_read() {
    // r4 M114: the settle after hideKeyboard compared its first snapshot with the screen read
    // before the keyboard went, always saw a change, and held it 200 ms more. It starts from
    // the read that saw the keyboard gone: a screen still from then settles on its quiet time.
    let Some(mut d) = device() else { return };
    let keyboard = |d: &mut IosDevice| d.screen().unwrap().elements.iter().any(|e| e.has(virtuoso::screen::KEYBOARD) && e.bounds.area() > 0);
    let mut seen_change = Vec::new();
    // (The Form screen's field, whose keyboard hideKeyboard puts away on every base; the Middle
    // screen's has no free spot above it, a known gap.)
    for _ in 0..3 {
        fresh(&mut d, FIXTURE);
        tap_on(&mut d, "Form");
        let s = d.screen().unwrap();
        let (x, y) = s.elements.iter().find(|e| e.id == "name-field").expect("the name field").bounds.center();
        d.tap(x, y).unwrap();
        settled(&mut d);
        let end = std::time::Instant::now() + Duration::from_secs(3);
        while !keyboard(&mut d) && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(200));
        }
        assert!(keyboard(&mut d), "the keyboard is up; on screen: {}", seen(&mut d, "form-gone"));
        d.hide_keyboard().unwrap();
        let start = std::time::Instant::now();
        let r = d.settle(Duration::from_millis(100), Duration::from_secs(5)).unwrap();
        let took = start.elapsed();
        assert!(!keyboard(&mut d), "the keyboard is away; on screen: {}", seen(&mut d, "form-gone-away"));
        seen_change.push((r.changed, took));
    }
    println!("settles after hideKeyboard (changed, took): {seen_change:?}");
    assert!(seen_change.iter().filter(|(changed, _)| !changed).count() >= 2, "the settle saw the keyboard going as a change: {seen_change:?}");
}

#[test]
fn the_first_read_after_a_launch_is_trimmed() {
    // r4 M001: in P01's traced run (46045568454) 53 of 58 reads right after a launch were
    // XCTest's whole snapshot (1.6-5.7 s): the trimmed request failed with the app's
    // accessibility server not up yet (kAXErrorServerNotFound), asked a median of 22 ms after
    // it came to the front, and the read fell back. The launch's wait now asks again every
    // 25 ms while it fails that way (up to 2 s), so the read after it is a trimmed one.
    let Some(mut d) = device() else { return };
    let mut full = Vec::new();
    for (k, app) in [FIXTURE, SETTINGS, FIXTURE, SETTINGS, FIXTURE].into_iter().enumerate() {
        fresh(&mut d, app);
        d.screen().unwrap();
        if !d.trimmed() {
            full.push(format!("launch {k} of {app}"));
        }
    }
    assert!(full.is_empty(), "the first read after these launches was XCTest's whole snapshot: {full:?}");
}

#[test]
fn three_failed_trimmed_reads_at_launch_do_not_turn_trimmed_reads_off() {
    // r4 M002: three trimmed reads failing in a row turned trimmed reads off for the agent's
    // life (one count across apps and launches): every read after was XCTest's whole snapshot,
    // ~10x slower. Relaunched and read at once, five times over (the read right after a launch
    // is the one that failed most), the reads after still fetch only what a screen uses.
    // On an agent without the fix this can leave trimmed reads off for the tests after it.
    let Some(mut d) = device() else { return };
    for _ in 0..5 {
        fresh(&mut d, SETTINGS);
        d.screen().unwrap();
    }
    wait_for(&mut d, "General", 10).expect("Settings");
    settled(&mut d);
    d.fresh_screen().unwrap();
    assert!(d.trimmed(), "trimmed reads are off after relaunches");
}

#[test]
fn the_first_read_after_launch_makes_no_springboard_alert_query() {
    // r4 M083: with no word from the accessibility client on what is in front (an app still
    // registering), a read looked for a system alert with XCTest's query of SpringBoard's whole
    // tree. Right after a launch whose wait saw the app answer, it is not looked for.
    let Some(mut d) = device() else { return };
    let mut queried = Vec::new();
    for k in 0..5 {
        fresh(&mut d, FIXTURE);
        d.fresh_screen().unwrap();
        let t = d.agent_trace().to_string();
        if t.contains("alert quer") {
            queried.push(format!("launch {k}: {t}"));
        }
    }
    assert!(queried.is_empty(), "{queried:?}");
}

/// From an agent trace: the front lookups' ms and how many there were (`front N ms, ... k front
/// lookups`).
fn front_lookups(trace: &str) -> Option<(u64, u64)> {
    let ms = trace.split("front ").nth(1)?.split(" ms").next()?.parse().ok()?;
    let n = trace.split(" front lookup").next()?.rsplit(", ").next()?.parse().ok()?;
    Some((ms, n))
}

#[test]
fn a_settle_on_a_slow_front_app_looks_it_up_once() {
    // r4 M014: in round 3's traced run Settings' front-app lookup took 113 ms a call in Text
    // input's settles (11 lookups, 1.4 s, in the Search tap's alone), the React Native apps'
    // 10 ms. A lookup slower than 40 ms is kept for the rest of its settle. Settings' Text
    // input steps, as the benchmark's flow takes them: every settle whose lookups ran slow
    // looked the app up at most twice.
    let Some(mut d) = device() else { return };
    fresh(&mut d, SETTINGS);
    wait_for(&mut d, "General", 10).expect("Settings");
    settled(&mut d);
    let mut traces = Vec::new();
    let s = d.screen().unwrap();
    let search: Vec<_> = s.elements.iter().enumerate().filter(|(i, e)| e.label() == "Search" && s.matchable(*i)).map(|(_, e)| e.bounds.center()).collect();
    let (x, y) = *search.get(1).or(search.first()).expect("Settings' search field");
    d.act_and_settle(virtuoso::device::Act::Tap(x, y), Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    traces.push(d.agent_trace().to_string());
    for text in ["brightness level", "dark mode"] {
        d.input_text(text).unwrap();
        settled(&mut d);
        traces.push(d.agent_trace().to_string());
        d.erase_text(20).unwrap();
        settled(&mut d);
        traces.push(d.agent_trace().to_string());
    }
    let mut slow = 0;
    let mut many = Vec::new();
    for t in &traces {
        let (ms, n) = front_lookups(t).unwrap_or_else(|| panic!("no front lookups in {t:?}"));
        if n > 0 && ms / n > 40 {
            slow += 1;
            if n > 2 {
                many.push(t.clone());
            }
        }
    }
    println!("M014: {slow} of {} settles had slow lookups: {traces:?}", traces.len());
    assert!(many.is_empty(), "slow lookups repeated within a settle: {many:?}");
}

#[test]
fn probe_settings_snapshot_shape() {
    // r4 P10 probe, the evidence for M029, M042 and M064 (no code until it reports): the
    // accessibility client's default snapshot parameters (bounded already? an onscreen-only
    // key?), Settings' tree (elements, deepest depth, elements per depth) on its first screen
    // and after a push into General (is the list it was pushed from still read?).
    let Some(mut d) = device() else { return };
    let params = d.probe(serde_json::json!({"op": "axParameters"})).unwrap();
    println!("PROBE axParameters: {params}");
    fresh(&mut d, SETTINGS);
    wait_for(&mut d, "General", 10).expect("Settings");
    settled(&mut d);
    let shape = |s: &ScreenTree| {
        let mut per = std::collections::BTreeMap::new();
        for e in s.elements.iter() {
            *per.entry(e.depth).or_insert(0) += 1;
        }
        format!("{} elements, deepest {}, per depth {per:?}", s.elements.len(), s.elements.iter().map(|e| e.depth).max().unwrap_or(0))
    };
    let top = d.fresh_screen().unwrap();
    println!("PROBE Settings: {}; {}", shape(&top), d.agent_trace());
    let rows: Vec<String> = top.elements.iter().filter(|e| &*e.class == "Cell" || &*e.class == "Button").map(|e| e.label().to_string()).filter(|l| !l.is_empty()).collect();
    tap_on(&mut d, "General");
    wait_for(&mut d, "About", 10).expect("General");
    settled(&mut d);
    let general = d.fresh_screen().unwrap();
    let left: Vec<&String> = rows.iter().filter(|r| r.as_str() != "General" && find(&general, r).is_some()).collect();
    println!("PROBE General: {}; rows of the list it was pushed from still read: {left:?}; {}", shape(&general), d.agent_trace());
}

#[test]
fn clearing_a_stopped_apps_data_starts_no_simctl() {
    // clearState stops the app first. For an app with no process (a flow's first launch, the
    // app stopped before it) `simctl terminate` was a process and a CoreSimulator round trip
    // for nothing: the Mac's process table says the app does not run.
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    // The first clear remembers where the app's data and its bundle are.
    d.clear_state(FIXTURE).unwrap();
    let n = virtuoso::ios::simctl_runs();
    d.clear_state(FIXTURE).unwrap();
    assert_eq!(virtuoso::ios::simctl_runs(), n, "a stopped app is not stopped again");
}

#[test]
fn a_running_app_is_still_stopped_before_its_data_is_cleared() {
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    d.clear_state(FIXTURE).unwrap();
    fresh(&mut d, FIXTURE);
    // The launch waited for: the app has a process.
    assert!(!d.screen().unwrap().elements.is_empty());
    let n = virtuoso::ios::simctl_runs();
    d.clear_state(FIXTURE).unwrap();
    assert_eq!(virtuoso::ios::simctl_runs(), n + 1, "the running app is stopped by simctl");
}

#[test]
fn typing_into_an_empty_field_waits_for_its_echo_not_half_a_second() {
    // R15-I-01 (r4 M054): typing into a field that showed no value got the first key, a blind
    // half second, then the rest at 30 a second; a field that showed one is watched for the first
    // key's echo. In run 48160930974, app/profile's phone, code and bio steps took 1.2-2.3 s
    // against speedrun's 0.7-1.1, while its email, a single-line field that starts empty too,
    // took 595-736 ms with its settle: too quick for the blind path. So the Code screen has an
    // empty field in each of those shapes (single-line, multiline, a phone number's with a
    // placeholder formatted as it goes, a one-time code's hidden over digit boxes), each timed
    // and printed with what the agent's read shows of it before typing, and every key must land.
    let Some(mut d) = device() else { return };
    fresh(&mut d, FIXTURE);
    tap_on(&mut d, "Code");
    // Each shape: its id, what is typed, what the screen shows then, and once it is cleared.
    let shapes = [
        ("code-field", "123456", "Code: 123456", "No code"),
        ("bio-field", "Runner and coffee", "Bio: Runner and coffee", "No bio"),
        ("phone-field", "5550101234", "Phone: 5550101234", "No phone"),
        ("otp-field", "123456", "OTP: 123456", "No OTP"),
    ];
    let mut medians = Vec::new();
    for (id, text, typed, cleared) in shapes {
        let mut took = Vec::new();
        for round in 0..3 {
            let s = d.screen().unwrap();
            let Some(field) = s.elements.iter().find(|e| e.id == id) else { panic!("no {id}; on screen: {}", seen(&mut d, "code-fields")) };
            let (x, y) = field.bounds.center();
            d.tap(x, y).unwrap();
            settled(&mut d);
            if round == 0 {
                // What the agent reads of the field with focus before typing: its kind, its text
                // (its value, unless that is its placeholder) and its placeholder. None with focus
                // means typing has no field to watch.
                let s = d.screen().unwrap();
                let focused: Vec<String> = s.elements.iter().filter(|e| e.has(virtuoso::screen::FOCUSED)).map(|e| format!("{} id={} text={:?} hint={:?} desc={:?}", e.class, e.id, e.text, e.hint, e.desc)).collect();
                println!("EMPTY FIELD {id}: focused before typing: {focused:?}");
            }
            let start = std::time::Instant::now();
            d.input_text(text).unwrap();
            took.push(start.elapsed().as_millis());
            settled(&mut d);
            if wait_for(&mut d, typed, 5).is_none() {
                panic!("{id} round {round}: the full value was not typed (typing took {took:?} ms); on screen: {}", seen(&mut d, "code-typed"));
            }
            tap_on(&mut d, "Clear");
            assert!(wait_for(&mut d, cleared, 5).is_some(), "{id} round {round}: not cleared; on screen: {}", seen(&mut d, "code-cleared"));
        }
        println!("EMPTY FIELD {id}: typing {text:?} took {took:?} ms");
        took.sort();
        medians.push((id, took[1]));
    }
    // The blind half second alone was 500 ms (with the first key and the rest at 30 a second,
    // 700 ms and more); a first key's echo comes in ~100-200 ms.
    assert!(medians.iter().all(|(_, ms)| *ms < 450), "median typing times (ms): {medians:?}");
}

//! Running flows against a scripted fake device.

use virtuoso::flow::parse_flow;
use virtuoso::runner::{FlowStatus, RunOptions, Runner};
use virtuoso::testing::{node, FakeDevice, FakeScreen};
use std::time::Duration;

fn opts() -> RunOptions {
    RunOptions {
        lookup_timeout: Duration::from_millis(300),
        optional_lookup_timeout: Duration::from_millis(150),
        condition_timeout: Duration::from_millis(150),
        ..Default::default()
    }
}

fn run(dev: &mut FakeDevice, yaml: &str) -> virtuoso::runner::FlowResult {
    let flow = parse_flow(yaml, None).unwrap();
    Runner::new(dev, opts()).run_flow(&flow)
}

/// Home has a "Sign in" button that leads to a "Welcome" screen.
fn app() -> FakeDevice {
    let mut d = FakeDevice::new();
    d.add_screen("home", FakeScreen::new(vec![node("Sign in", [100, 100, 300, 160]).goes_to("welcome")]));
    d.add_screen("welcome", FakeScreen::new(vec![node("Welcome", [100, 100, 300, 160])]));
    d.show("home");
    d
}

#[test]
fn a_flow_launches_taps_and_asserts() {
    let mut d = app();
    let r = run(&mut d, "appId: com.app\n---\n- launchApp\n- tapOn: Sign in\n- assertVisible: Welcome\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert_eq!(d.log, vec!["launch com.app", "tap 200,130"]);
    assert_eq!(r.steps.len(), 3);
}

#[test]
fn a_missing_element_fails_the_flow_with_a_clear_error() {
    let mut d = app();
    let r = run(&mut d, "appId: com.app\n---\n- tapOn: Register\n- back\n");
    assert_eq!(r.status, FlowStatus::Failed);
    let err = r.error.unwrap();
    assert!(err.contains("Register"), "{err}");
    assert!(d.log.is_empty(), "nothing after the failure runs: {:?}", d.log);
}

#[test]
fn a_missing_element_error_says_what_was_on_screen() {
    let mut d = app();
    let r = run(&mut d, "appId: com.app\n---\n- tapOn: Register\n");
    let err = r.error.unwrap();
    assert!(err.contains("on screen: \"Sign in\""), "{err}");
}

#[test]
fn an_optional_step_that_fails_does_not_fail_the_flow() {
    let mut d = app();
    let r = run(&mut d, "appId: com.app\n---\n- tapOn:\n    text: Allow\n    optional: true\n- tapOn: Sign in\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert_eq!(d.log, vec!["tap 200,130"]);
}

#[test]
fn an_element_that_appears_late_is_waited_for() {
    let mut d = app();
    d.show_after_reads("welcome", 3);
    let r = run(&mut d, "appId: com.app\n---\n- assertVisible: Welcome\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
}

fn passes(d: &mut FakeDevice, cmds: &str) {
    let r = run(d, &format!("appId: com.app\n---\n{cmds}"));
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
}

fn fails(d: &mut FakeDevice, cmds: &str) -> String {
    let r = run(d, &format!("appId: com.app\n---\n{cmds}"));
    assert_eq!(r.status, FlowStatus::Failed);
    r.error.unwrap()
}

#[test]
fn input_text_types_with_variables_expanded() {
    let mut d = app();
    passes(&mut d, "- evalScript: ${output.user = 'ann'}\n- inputText: hi ${output.user}\n");
    assert_eq!(d.log, vec!["text hi ann"]);
}

#[test]
fn erase_text_defaults_to_fifty_characters() {
    let mut d = app();
    passes(&mut d, "- eraseText\n- eraseText: 3\n");
    assert_eq!(d.log, vec!["erase 50", "erase 3"]);
}

#[test]
fn random_input_has_the_requested_shape() {
    let mut d = app();
    passes(&mut d, "- inputRandomEmail\n- inputRandomNumber:\n    length: 6\n- inputRandomText:\n    length: 5\n- inputRandomPersonName\n");
    let typed: Vec<&str> = d.log.iter().map(|l| l.strip_prefix("text ").unwrap()).collect();
    assert!(typed[0].contains('@'), "{}", typed[0]);
    assert!(typed[1].len() == 6 && typed[1].chars().all(|c| c.is_ascii_digit()), "{}", typed[1]);
    assert_eq!(typed[2].chars().count(), 5);
    assert!(typed[3].contains(' '));
}

#[test]
fn copy_text_from_then_paste_types_the_copied_text() {
    let mut d = app();
    passes(&mut d, "- copyTextFrom: Sign in\n- pasteText\n- assertTrue: ${maestro.copiedText == 'Sign in'}\n");
    assert_eq!(d.log, vec!["text Sign in"]);
}

#[test]
fn set_clipboard_feeds_paste() {
    let mut d = app();
    passes(&mut d, "- setClipboard: code-42\n- pasteText\n");
    assert_eq!(d.log, vec!["clipboard code-42", "text code-42"]);
}

#[test]
fn assert_not_visible_passes_once_the_element_is_gone() {
    let mut d = app();
    d.show_after_reads("welcome", 3);
    passes(&mut d, "- assertNotVisible: Sign in\n");
    let err = fails(&mut app(), "- assertNotVisible: Sign in\n");
    assert!(err.contains("Sign in"), "{err}");
}

#[test]
fn extended_wait_until_uses_its_own_timeout() {
    let mut d = app();
    d.show_after_reads("welcome", 2);
    passes(&mut d, "- extendedWaitUntil:\n    visible: Welcome\n    timeout: 2000\n");
    let mut d = app();
    let start = std::time::Instant::now();
    fails(&mut d, "- extendedWaitUntil:\n    visible: Never\n    timeout: 100\n");
    assert!(start.elapsed() < Duration::from_millis(280), "used the lookup timeout instead");
}

#[test]
fn assert_true_checks_a_javascript_condition() {
    passes(&mut app(), "- assertTrue: ${1 + 1 == 2}\n");
    let err = fails(&mut app(), "- assertTrue: ${1 + 1 == 3}\n");
    assert!(err.contains("1 + 1 == 3"), "{err}");
}

#[test]
fn each_step_is_told_whether_the_step_after_it_types() {
    // A key or text after a key or text: the device need not wait for the page to go quiet
    // between them (the web: Chrome hands the page its input in order).
    let mut d = app();
    passes(&mut d, "- tapOn: Sign in
- pressKey: Tab
- inputText: hi
- eraseText: 1
- assertVisible: Welcome
");
    assert_eq!(d.next_types, [true, true, true, false, false]);
}

#[test]
fn wait_for_animation_to_end_settles_from_a_mark() {
    passes(&mut app(), "- waitForAnimationToEnd\n- waitForAnimationToEnd:\n    timeout: 500\n");
}

#[test]
fn tap_on_a_point_takes_pixels_or_percent_of_the_screen() {
    let mut d = app();
    passes(&mut d, "- tapOn:\n    point: 50%,90%\n- tapOn:\n    point: 10, 20\n");
    assert_eq!(d.log, vec!["tap 540,2160", "tap 10,20"]);
}

#[test]
fn a_point_with_a_selector_is_relative_to_the_element() {
    let mut d = FakeDevice::new();
    d.add_screen("s", FakeScreen::new(vec![node("Sign in", [100, 100, 300, 160])]));
    d.show("s");
    passes(&mut d, "- tapOn:\n    text: Sign in\n    point: 0%,0%\n- tapOn:\n    text: Sign in\n    point: 100%,50%\n");
    assert_eq!(d.log, vec!["tap 100,100", "tap 300,130"]);
}

#[test]
fn repeat_taps_several_times_as_one_gesture() {
    // One gesture to the device, its taps `delay` apart: iOS plays them as one (an app's
    // double-tap handler sees them evenly spaced), Android taps one after another.
    let mut d = FakeDevice::new();
    d.add_screen("s", FakeScreen::new(vec![node("Add", [0, 0, 100, 100])]));
    d.show("s");
    passes(&mut d, "- tapOn:
    text: Add
    repeat: 3
    delay: 1
- doubleTapOn: Add
");
    assert_eq!(d.log, vec!["taps 50,50 3x 1ms", "taps 50,50 2x 100ms"]);
}

#[test]
fn long_press_holds_the_element() {
    let mut d = app();
    passes(&mut d, "- longPressOn: Sign in\n");
    assert_eq!(d.log, vec!["long press 200,130 1000ms"]);
}

#[test]
fn index_chooses_among_matches() {
    let mut d = FakeDevice::new();
    d.add_screen("s", FakeScreen::new(vec![node("Row", [0, 0, 100, 100]), node("Row", [0, 200, 100, 300])]));
    d.show("s");
    passes(&mut d, "- tapOn:\n    text: Row\n    index: 1\n");
    assert_eq!(d.log, vec!["tap 50,250"]);
}

#[test]
fn retry_tap_if_no_change_taps_again_when_nothing_happened() {
    let mut d = FakeDevice::new();
    d.add_screen("s", FakeScreen::new(vec![node("Dead", [0, 0, 100, 100])]));
    d.show("s");
    passes(&mut d, "- tapOn:\n    text: Dead\n    retryTapIfNoChange: true\n");
    assert_eq!(d.log, vec!["tap 50,50", "tap 50,50"]);
    let mut d = app();
    passes(&mut d, "- tapOn:\n    text: Sign in\n    retryTapIfNoChange: true\n");
    assert_eq!(d.log.len(), 1, "the screen changed: no second tap");
}

#[test]
fn swipe_directions_cross_the_screen() {
    let mut d = app();
    passes(&mut d, "- swipe:\n    direction: LEFT\n- swipe:\n    direction: UP\n    duration: 200\n");
    assert_eq!(d.log, vec!["swipe 972,1200 -> 108,1200 400ms fling", "swipe 540,1200 -> 540,240 200ms fling"]);
}

#[test]
fn swipe_start_and_end_take_percent_or_pixels() {
    let mut d = app();
    passes(&mut d, "- swipe:\n    start: 90%, 50%\n    end: 10%, 50%\n- swipe:\n    start: 100, 200\n    end: 300, 400\n");
    assert_eq!(d.log, vec!["swipe 972,1200 -> 108,1200 400ms fling", "swipe 100,200 -> 300,400 400ms fling"]);
}

#[test]
fn a_swipe_between_points_in_pixels_does_not_ask_for_the_screens_size() {
    // Only a percent is of the screen: on the web the size is a wait on Chrome of its own.
    let mut d = app();
    passes(&mut d, "- swipe:
    start: 100, 200
    end: 300, 400
");
    assert_eq!(d.rect_reads, 0);
    passes(&mut d, "- swipe:
    start: 100, 200
    end: 50%, 400
");
    assert_eq!(d.rect_reads, 1);
    assert_eq!(d.log, vec!["swipe 100,200 -> 300,400 400ms fling", "swipe 100,200 -> 540,400 400ms fling"]);
}

#[test]
fn a_step_before_a_scroll_to_an_element_is_told_a_lookup_comes_next() {
    // scrollUntilVisible looks for its element before it scrolls: the step before it brings the
    // screen it settled on (on the web, in the settle's own wait on Chrome), as before a tap or
    // an assert.
    let mut d = FakeDevice::new();
    d.add_screen("top", FakeScreen::new(vec![node("Header", [0, 0, 100, 100])]).scrolls_to("end"));
    d.add_screen("end", FakeScreen::new(vec![node("Footer", [0, 1000, 100, 1100])]));
    d.show("top");
    passes(&mut d, "- tapOn: Header
- scrollUntilVisible:
    element: Footer
- pressKey: Enter
");
    assert_eq!(d.next_reads, [true, false, false]);
}

#[test]
fn a_scroll_to_an_element_first_looks_at_a_screen_to_act_on() {
    // Its first look decides whether to scroll at all, and where: as a tap's, not a read a
    // check made (iOS: an Apple app just launched still adding rows above the element).
    let mut d = FakeDevice::new();
    d.add_screen("top", FakeScreen::new(vec![node("Header", [0, 0, 100, 100])]).scrolls_to("end"));
    d.add_screen("end", FakeScreen::new(vec![node("Footer", [0, 1000, 100, 1100])]));
    d.show("top");
    passes(&mut d, "- scrollUntilVisible:\n    element: Footer\n");
    assert_eq!(d.looks_to_act_on, 1);
}

#[test]
fn swipe_from_an_element_starts_at_its_center() {
    let mut d = app();
    passes(&mut d, "- swipe:\n    from: Sign in\n    direction: RIGHT\n");
    assert_eq!(d.log, vec!["swipe 200,130 -> 1080,130 400ms fling"]);
}

#[test]
fn scroll_until_visible_scrolls_until_the_element_shows() {
    let mut d = FakeDevice::new();
    d.add_screen("top", FakeScreen::new(vec![node("Header", [0, 0, 100, 100])]).scrolls_to("mid"));
    d.add_screen("mid", FakeScreen::new(vec![node("Body", [0, 0, 100, 100])]).scrolls_to("end"));
    d.add_screen("end", FakeScreen::new(vec![node("Footer", [0, 1000, 100, 1100])]));
    d.show("top");
    passes(&mut d, "- scrollUntilVisible:\n    element: Footer\n");
    assert_eq!(d.log.iter().filter(|l| l.starts_with("swipe")).count(), 2, "{:?}", d.log);
    assert!(!d.log[0].ends_with("fling"), "scrolling to an element drags without flinging");
}

#[test]
fn a_scroll_to_an_element_ends_once_the_page_has_stopped_and_the_element_is_where_it_landed() {
    // Chrome on a phone can keep a page moving after the drag: the element was seen passing, and
    // a tap there 115 ms later only stopped the page (web-android-bench 46172311110,
    // control_inventory). The scroll waits until the page is still, and looks again where it moved.
    let mut d = FakeDevice::new();
    d.add_screen("top", FakeScreen::new(vec![node("Header", [0, 0, 100, 100])]).scrolls_to("passing"));
    d.add_screen("passing", FakeScreen::new(vec![node("Open details", [0, 600, 200, 650])]).coasts_to("landed"));
    d.add_screen("landed", FakeScreen::new(vec![node("Open details", [0, 300, 200, 350]).goes_to("details")]));
    d.add_screen("details", FakeScreen::new(vec![node("Details", [0, 0, 100, 100])]));
    d.show("top");
    passes(&mut d, "- scrollUntilVisible:\n    element: Open details\n- tapOn: Open details\n- assertVisible: Details\n");
    assert!(d.log.contains(&"tap 100,325".to_string()), "{:?}", d.log);
    // Waited for once: still when it was looked at again.
    assert_eq!(d.log, ["swipe 540,1800 -> 540,480 50ms cancel", "scroll still (moved)", "tap 100,325"]);
}

#[test]
fn an_element_on_the_screen_from_the_start_is_not_waited_for_a_scroll_to_stop() {
    // No scroll, nothing to wait out.
    let mut d = FakeDevice::new();
    d.add_screen("top", FakeScreen::new(vec![node("Footer", [0, 100, 100, 200])]));
    d.show("top");
    passes(&mut d, "- scrollUntilVisible:\n    element: Footer\n");
    assert!(!d.log.iter().any(|l| l.starts_with("scroll still")), "{:?}", d.log);
}

/// An iOS list that keeps rows mounted below the screen (React Native's FlatList): row 1 on the
/// screen, row 9 mounted under it (an off-screen row has its place and no size).
fn mounting_list() -> FakeDevice {
    let mut d = FakeDevice::new();
    d.platform = "ios";
    d.add_screen("top", FakeScreen::new(vec![node("Row 1", [0, 100, 1080, 200]), node("Row 9", [0, 2600, 0, 2600])]).scrolls_to("mounted"));
    d.show("top");
    d
}

#[test]
fn on_ios_a_list_that_mounts_rows_ahead_is_flung_until_the_row_is_mounted_then_dragged_to() {
    let mut d = mounting_list();
    // Flung on: Row 512 mounted below the screen; dragged on: on the screen.
    d.add_screen("mounted", FakeScreen::new(vec![node("Row 500", [0, 100, 1080, 200]), node("Row 512", [0, 3000, 0, 3000])]).scrolls_to("shown"));
    d.add_screen("shown", FakeScreen::new(vec![node("Row 512", [0, 1000, 1080, 1100])]));
    passes(&mut d, "- scrollUntilVisible:\n    element: Row 512\n");
    let swipes: Vec<&String> = d.log.iter().filter(|l| l.starts_with("swipe")).collect();
    assert_eq!(swipes.len(), 2, "{swipes:?}");
    assert!(swipes[0].ends_with("fling"), "not mounted: flung: {swipes:?}");
    assert!(swipes[1].ends_with("cancel"), "mounted: dragged, no fling: {swipes:?}");
}

#[test]
fn on_ios_a_row_a_fling_carried_past_is_dragged_back_to() {
    let mut d = mounting_list();
    // The fling went past Row 512: mounted above the screen. The drag goes back up (the finger
    // moves down), whatever direction the flow asked for.
    d.add_screen("mounted", FakeScreen::new(vec![node("Row 590", [0, 100, 1080, 200]), node("Row 512", [0, -900, 0, -900])]).scrolls_back("shown"));
    d.add_screen("shown", FakeScreen::new(vec![node("Row 512", [0, 1000, 1080, 1100])]));
    passes(&mut d, "- scrollUntilVisible:\n    element: Row 512\n");
    let swipes: Vec<&String> = d.log.iter().filter(|l| l.starts_with("swipe")).collect();
    assert_eq!(swipes.len(), 2, "{swipes:?}");
    let ys: Vec<i32> = swipes[1].split(['>', ',', ' ']).filter_map(|p| p.parse().ok()).collect();
    assert!(ys.len() >= 4 && ys[3] > ys[1], "dragged back up (the finger moving down): {swipes:?}");
}

#[test]
fn on_ios_a_list_still_moving_when_its_row_is_mounted_is_stopped_with_a_still_touch() {
    let mut d = mounting_list();
    // Read after the fling: Row 512 mounted, the list still going (the next read differs).
    d.add_screen("mounted", FakeScreen::new(vec![node("Row 505", [0, 100, 1080, 200]), node("Row 512", [0, 3000, 0, 3000])]));
    d.add_screen("moving", FakeScreen::new(vec![node("Row 512", [0, 1000, 1080, 1100])]));
    d.show_after_reads("moving", 3);
    passes(&mut d, "- scrollUntilVisible:\n    element: Row 512\n");
    let swipes: Vec<&String> = d.log.iter().filter(|l| l.starts_with("swipe")).collect();
    assert!(swipes.len() >= 2 && swipes[0].ends_with("fling"), "{swipes:?}");
    let still: Vec<i32> = swipes[1].split(['>', ',', ' ']).filter_map(|p| p.parse().ok()).collect();
    assert!(swipes[1].ends_with("cancel") && still[0] == still[2] && still[1] == still[3], "stopped by a touch that does not move: {swipes:?}");
}

#[test]
fn on_ios_a_list_a_fling_does_not_move_is_dragged_from_then_on() {
    // An infinite feed that took the quick flick as nothing: flinging it again and again would
    // never reach the row. Dragged instead.
    let mut d = FakeDevice::new();
    d.platform = "ios";
    d.add_screen("top", FakeScreen::new(vec![node("Post 1", [0, 100, 1080, 200]), node("Post 9", [0, 2600, 0, 2600])]));
    d.show("top");
    let r = run(&mut d, "appId: com.app
---
- scrollUntilVisible:
    element: Post 30
    timeout: 300
");
    assert_eq!(r.status, FlowStatus::Failed);
    let swipes: Vec<&String> = d.log.iter().filter(|l| l.starts_with("swipe")).collect();
    assert!(swipes[0].ends_with("fling"), "{swipes:?}");
    assert!(swipes.len() >= 2 && swipes[1..].iter().all(|l| l.ends_with("cancel")), "after a fling that moved nothing, drags: {swipes:?}");
}

#[test]
fn on_ios_a_fling_is_caught_for_a_moment_at_most_on_a_screen_that_never_reads_the_same() {
    // A feed whose counters change at every read: never two reads the same. The fling is read
    // for a moment, and the scroll goes on.
    let mut d = FakeDevice::new();
    d.platform = "ios";
    d.add_screen("a", FakeScreen::new(vec![node("Like 1", [0, 100, 1080, 200]), node("Post 9", [0, 2600, 0, 2600])]));
    d.add_screen("b", FakeScreen::new(vec![node("Like 2", [0, 100, 1080, 201]), node("Post 9", [0, 2600, 0, 2600])]));
    d.flicker("a", "b");
    let r = run(&mut d, "appId: com.app
---
- scrollUntilVisible:
    element: Post 30
    timeout: 6000
");
    assert_eq!(r.status, FlowStatus::Failed);
    let swipes = d.log.iter().filter(|l| l.starts_with("swipe")).count();
    assert!(swipes >= 2, "the scroll went on after the fling: {:?}", d.log);
}

#[test]
fn on_ios_a_list_that_mounts_nothing_ahead_is_dragged_not_flung() {
    // A list with no rows beyond the screen (SwiftUI's): a fling would carry the row past unseen.
    let mut d = FakeDevice::new();
    d.platform = "ios";
    d.add_screen("top", FakeScreen::new(vec![node("Row 1", [0, 100, 1080, 200])]).scrolls_to("shown"));
    d.add_screen("shown", FakeScreen::new(vec![node("Row 512", [0, 1000, 1080, 1100])]));
    d.show("top");
    passes(&mut d, "- scrollUntilVisible:\n    element: Row 512\n");
    assert!(d.log.iter().filter(|l| l.starts_with("swipe")).all(|l| l.ends_with("cancel")), "{:?}", d.log);
}

/// The Tap button, pushed down by a banner that came late, as the tap lands where it was.
fn shifted(platform: &'static str) -> FakeDevice {
    let mut d = FakeDevice::new();
    d.platform = platform;
    d.add_screen("before", FakeScreen::new(vec![node("Intro", [0, 0, 1080, 90]), node("Tap", [0, 100, 100, 200]).goes_to("after")]));
    d.add_screen("after", FakeScreen::new(vec![node("Intro", [0, 0, 1080, 90]), node("Banner", [0, 100, 1080, 290]), node("Tap", [0, 300, 100, 400])]));
    d.show("before");
    d
}

#[test]
fn on_ios_a_tap_the_element_moved_away_from_is_tapped_again_where_it_is() {
    let mut d = shifted("ios");
    passes(&mut d, "- tapOn: Tap\n");
    assert_eq!(d.log, vec!["tap 50,150", "tap 50,350"]);
    // Android is left as it was: one tap.
    let mut d = shifted("android");
    passes(&mut d, "- tapOn: Tap\n");
    assert_eq!(d.log, vec!["tap 50,150"]);
}

/// A popup's button, over a screen with an endless spinner: the app still animating the popup
/// in takes no touch.
fn popup(busy_taps: u32) -> FakeDevice {
    let mut d = FakeDevice::new();
    d.platform = "ios";
    d.add_screen("popup", FakeScreen::new(vec![node("Badge unlocked", [0, 0, 1080, 90]), node("Nice", [0, 100, 100, 200]).goes_to("closed")]));
    d.add_screen("closed", FakeScreen::new(vec![node("Shop", [0, 0, 1080, 90])]));
    d.show("popup");
    d.busy_taps = busy_taps;
    d
}

#[test]
fn on_ios_a_tap_the_app_took_while_animating_and_ignored_is_made_again() {
    let mut d = popup(1);
    passes(&mut d, "- tapOn: Nice\n- assertVisible: Shop\n");
    assert_eq!(d.log, vec!["tap 50,150", "tap 50,150"]);
}

#[test]
fn a_tap_that_changed_nothing_on_an_idle_app_is_not_made_again() {
    let mut d = FakeDevice::new();
    d.platform = "ios";
    d.add_screen("s", FakeScreen::new(vec![node("Label", [0, 100, 100, 200])]));
    d.show("s");
    passes(&mut d, "- tapOn: Label\n");
    assert_eq!(d.log, vec!["tap 50,150"]);
}

#[test]
fn center_element_drags_its_list_not_what_covers_the_element() {
    // The element sits under a header (iOS reports a clipped element's whole frame): the drag
    // that centres it starts in its list, and goes as far as the element has to.
    let mut d = FakeDevice::new();
    d.add_screen(
        "s",
        FakeScreen::new(vec![
            node("Header", [0, 0, 1080, 400]),
            node("", [0, 400, 1080, 2400]).flags(virtuoso::screen::VISIBLE | virtuoso::screen::ENABLED | virtuoso::screen::SCROLLABLE),
            node("Product", [0, 150, 500, 450]).depth(2),
        ]),
    );
    d.show("s");
    passes(&mut d, "- scrollUntilVisible:\n    element: Product\n    centerElement: true\n");
    assert_eq!(d.log, vec!["swipe 540,1400 -> 540,2300 500ms cancel"]);
}

#[test]
fn scroll_until_visible_fails_at_its_timeout() {
    let mut d = app();
    let start = std::time::Instant::now();
    let err = fails(&mut d, "- scrollUntilVisible:\n    element: Nowhere\n    timeout: 200\n");
    assert!(err.contains("Nowhere"), "{err}");
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn scroll_until_visible_up_swipes_down() {
    let mut d = app();
    let _ = run(&mut d, "appId: a\n---\n- scrollUntilVisible:\n    element: Nowhere\n    direction: UP\n    timeout: 50\n");
    let (from, to) = d.log[0].strip_prefix("swipe ").unwrap().split_once(" -> ").unwrap();
    let y = |p: &str| p.split(',').nth(1).unwrap().split(' ').next().unwrap().parse::<i32>().unwrap();
    assert!(y(to) > y(from), "{}", d.log[0]);
}

#[test]
fn scroll_swipes_up_from_the_middle() {
    let mut d = app();
    passes(&mut d, "- scroll\n");
    assert_eq!(d.log, vec!["swipe 540,1200 -> 540,240 400ms fling"]);
}

#[test]
fn app_control_commands_use_the_flow_app_or_their_own() {
    let mut d = app();
    passes(&mut d, "- stopApp\n- killApp: com.other\n- clearState\n- launchApp:\n    appId: com.b\n    clearState: true\n    stopApp: false\n    arguments:\n      mode: test\n");
    assert_eq!(d.log, vec!["stop com.app", "kill com.other", "clear com.app", "launch com.b clearState noStop mode=test"]);
}

#[test]
fn launch_app_permissions_are_applied() {
    let mut d = app();
    passes(&mut d, "- launchApp:\n    permissions:\n      all: deny\n");
    assert_eq!(d.log, vec!["permissions com.app all=deny", "launch com.app"]);
}

#[test]
fn a_launchs_own_permissions_go_with_the_launch_on_ios() {
    // The iOS launch sets them itself, alongside clearState and the keychain reset (each
    // `simctl privacy` ~0.3 s), instead of in a step of their own before it.
    let mut d = app();
    d.platform = "ios";
    passes(&mut d, "- launchApp:\n    clearState: true\n    permissions:\n      all: deny\n");
    assert_eq!(d.log, vec!["launch com.app clearState permissions all=deny"]);
}

#[test]
fn launch_app_clears_the_keychain_when_asked() {
    let mut d = app();
    passes(&mut d, "- launchApp:\n    clearState: true\n    clearKeychain: true\n");
    // With the launch: iOS resets it while it clears the app's data and sets its permissions.
    assert_eq!(d.log, vec!["launch com.app clearState clearKeychain"]);
}

#[test]
fn a_run_with_fast_animations_launches_with_them() {
    // As a run turns Android's animations off: each launch asks for UIKit's at a tenth of their
    // length, unless --keep-animations (the run's default here: off).
    let mut d = app();
    let r = Runner::new(&mut d, RunOptions { fast_animations: true, ..opts() }).run_flow(&parse_flow("appId: com.app
---
- launchApp
", None).unwrap());
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert_eq!(d.log, vec!["launch com.app fastAnimations"]);
    let mut d = app();
    passes(&mut d, "- launchApp
");
    assert_eq!(d.log, vec!["launch com.app"]);
}

#[test]
fn an_app_id_may_come_from_a_variable() {
    let mut d = app();
    let r = Runner::new(&mut d, RunOptions { env: vec![("APP".into(), "com.var".into())], ..opts() })
        .run_flow(&parse_flow("appId: ${APP}\n---\n- launchApp\n", None).unwrap());
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert_eq!(d.log, vec!["launch com.var"]);
}

#[test]
fn backspace_taps_the_keyboards_delete_key_when_one_shows() {
    use virtuoso::screen::{CLICKABLE, ENABLED, KEYBOARD, VISIBLE};
    let mut d = FakeDevice::new();
    d.add_screen(
        "typing",
        FakeScreen::new(vec![
            node("hello", [0, 100, 1080, 200]),
            node("", [914, 1963, 1075, 2118]).desc("Delete").flags(VISIBLE | ENABLED | CLICKABLE | KEYBOARD),
        ]),
    );
    d.show("typing");
    passes(&mut d, "- pressKey: Backspace\n");
    assert_eq!(d.log, vec!["tap 994,2040"]);
    // A field just tapped has focus before its keyboard is back up: wait for the keyboard.
    use virtuoso::screen::{EDITABLE, FOCUSED};
    let mut d = FakeDevice::new();
    d.add_screen("focused", FakeScreen::new(vec![node("hello", [0, 100, 1080, 200]).flags(VISIBLE | ENABLED | EDITABLE | FOCUSED)]));
    d.add_screen(
        "keyboard up",
        FakeScreen::new(vec![
            node("hello", [0, 100, 1080, 200]).flags(VISIBLE | ENABLED | EDITABLE | FOCUSED),
            node("", [914, 1963, 1075, 2118]).desc("Delete").flags(VISIBLE | ENABLED | CLICKABLE | KEYBOARD),
        ]),
    );
    d.show("focused");
    d.show_after_reads("keyboard up", 3);
    passes(&mut d, "- pressKey: Backspace\n");
    assert_eq!(d.log, vec!["tap 994,2040"]);
    // With no keyboard up there is no key to tap: the key event.
    let mut d = app();
    passes(&mut d, "- pressKey: Backspace\n");
    assert_eq!(d.log, vec!["key Backspace"]);
}

#[test]
fn a_key_the_keyboard_shown_lacks_is_pressed_without_waiting() {
    // iOS labels its keys "delete" and "return": with its keyboard up and a field focused, the
    // wait for a keyboard to come up waited 1.5 s for one that was already there.
    use virtuoso::screen::{CLICKABLE, EDITABLE, ENABLED, FOCUSED, KEYBOARD, VISIBLE};
    let key = |label: &str, b| node(label, b).flags(VISIBLE | ENABLED | CLICKABLE | KEYBOARD);
    let mut d = FakeDevice::new();
    d.add_screen(
        "typing",
        FakeScreen::new(vec![
            node("hello", [0, 100, 1080, 200]).flags(VISIBLE | ENABLED | EDITABLE | FOCUSED),
            key("delete", [914, 1963, 1075, 2118]),
            key("return", [914, 2118, 1075, 2274]),
        ]),
    );
    d.show("typing");
    let start = std::time::Instant::now();
    passes(&mut d, "- pressKey: Backspace\n- pressKey: Enter\n");
    assert!(start.elapsed() < std::time::Duration::from_millis(500), "{:?}", start.elapsed());
    assert_eq!(d.log, vec!["key Backspace", "key Enter"]);
    assert_eq!(d.fresh_reads, 2, "one look a key");
}

#[test]
fn enter_taps_the_keyboards_action_key_whatever_it_is_labelled() {
    // A keyboard composes what is typed and corrects it on an Enter key event ("hello" became
    // "Hello"); its own action key submits the text as it is.
    use virtuoso::screen::{CLICKABLE, ENABLED, KEYBOARD, VISIBLE};
    let mut d = FakeDevice::new();
    let key = |label: &str, id: &str, b| node("", b).desc(label).id(id).flags(VISIBLE | ENABLED | CLICKABLE | KEYBOARD);
    d.add_screen(
        "typing",
        FakeScreen::new(vec![
            node("hello", [0, 100, 1080, 200]),
            key("Emoji button", "com.google.android.inputmethod.latin:id/key_pos_switch_to_next_language", [272, 2118, 379, 2274]),
            key("Done", "com.google.android.inputmethod.latin:id/key_pos_ime_action", [914, 2118, 1075, 2274]),
        ]),
    );
    d.show("typing");
    passes(&mut d, "- pressKey: Enter\n");
    assert_eq!(d.log, vec!["tap 994,2196"]);
    // A keyboard that has just come up may not be in the agent's cached read yet.
    d.log.clear();
    d.add_screen("no keyboard yet", FakeScreen::new(vec![node("hello", [0, 100, 1080, 200])]));
    d.cache_stale("no keyboard yet");
    passes(&mut d, "- pressKey: Enter\n");
    assert_eq!(d.log, vec!["tap 994,2196"]);
}

#[test]
fn an_android_key_the_cached_read_shows_is_tapped_without_a_fresh_read() {
    // Each Backspace or Enter read the screen past the cache (on Android the agent walks the
    // whole keyboard again) though the keyboard that was up was in the cached read already.
    use virtuoso::screen::{CLICKABLE, EDITABLE, ENABLED, FOCUSED, KEYBOARD, VISIBLE};
    let mut d = FakeDevice::new();
    let key = |label: &str, b| node("", b).desc(label).flags(VISIBLE | ENABLED | CLICKABLE | KEYBOARD);
    d.add_screen(
        "typing",
        FakeScreen::new(vec![
            node("hello", [0, 100, 1080, 200]).flags(VISIBLE | ENABLED | EDITABLE | FOCUSED),
            key("Delete", [914, 1963, 1075, 2118]),
        ]),
    );
    d.show("typing");
    passes(&mut d, "- pressKey: Backspace\n- pressKey: Backspace\n");
    assert_eq!(d.log, vec!["tap 994,2040", "tap 994,2040"]);
    assert_eq!(d.fresh_reads, 0);
}

#[test]
fn open_link_passes_the_app_unless_a_browser_is_asked_for() {
    let mut d = app();
    passes(&mut d, "- openLink: https://x.test/a\n- openLink:\n    link: https://x.test/b\n    browser: true\n");
    assert_eq!(d.log, vec!["open https://x.test/a in com.app", "open https://x.test/b browser"]);
}

#[test]
fn press_key_maps_maestro_key_names() {
    let mut d = app();
    passes(&mut d, "- pressKey: Enter\n- pressKey: volume up\n- pressKey: Remote Dpad Down\n");
    assert_eq!(d.log, vec!["key Enter", "key VolumeUp", "key DpadDown"]);
    let err = fails(&mut app(), "- pressKey: Teleport\n");
    assert!(err.contains("Teleport"), "{err}");
}

#[test]
fn hide_keyboard_asks_the_device() {
    let mut d = app();
    d.keyboard = true;
    passes(&mut d, "- hideKeyboard\n");
    assert_eq!(d.log, vec!["hide keyboard"]);
}

#[test]
fn hide_keyboard_waits_for_a_focused_fields_keyboard_still_coming_up() {
    // A field just tapped has focus before its keyboard is up: a hideKeyboard right after found
    // no keyboard, did nothing, and the keyboard came up over the next step's list.
    use virtuoso::screen::{EDITABLE, ENABLED, FOCUSED, KEYBOARD, VISIBLE};
    let field = || node("Name", [0, 100, 1080, 200]).flags(VISIBLE | ENABLED | EDITABLE | FOCUSED);
    let mut d = FakeDevice::new();
    d.add_screen("typing", FakeScreen::new(vec![field()]));
    d.add_screen("keyboard", FakeScreen::new(vec![field(), node("Q", [0, 1800, 100, 1900]).flags(VISIBLE | ENABLED | KEYBOARD)]).back_to("typed"));
    d.add_screen("typed", FakeScreen::new(vec![field()]));
    d.show("typing");
    d.show_after_reads("keyboard", 2);
    passes(&mut d, "- hideKeyboard\n");
    assert_eq!(d.current, "typed", "the keyboard that came up is hidden");
}

#[test]
fn clear_keychain_is_a_no_op_on_android() {
    let mut d = app();
    passes(&mut d, "- clearKeychain\n");
}

fn run_file(d: &mut FakeDevice, dir: &std::path::Path, main: &str) -> virtuoso::runner::FlowResult {
    let path = dir.join("main.yaml");
    std::fs::write(&path, main).unwrap();
    let flow = parse_flow(main, Some(&path)).unwrap();
    Runner::new(d, opts()).run_flow(&flow)
}

#[test]
fn flows_of_one_run_share_the_subflows_they_parsed() {
    // A shared login.yaml, run by every flow: parsed once a run, not once a flow (or a retry),
    // and again only when its text changes.
    use virtuoso::runner::Subflows;
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("login.yaml");
    std::fs::write(&sub, "appId: com.app\n---\n- inputText: hi\n").unwrap();
    let main = dir.path().join("main.yaml");
    let text = "appId: com.app\n---\n- runFlow: login.yaml\n";
    std::fs::write(&main, text).unwrap();
    let flow = parse_flow(text, Some(&main)).unwrap();
    let subflows = Subflows::default();
    let mut d = app();
    let parsed = |s: &Subflows| s.borrow().get(&sub).map(|(_, f)| f.clone()).expect("parsed");
    assert_eq!(Runner::new(&mut d, opts()).with_subflows(subflows.clone()).run_flow(&flow).status, FlowStatus::Passed);
    let first = parsed(&subflows);
    assert_eq!(Runner::new(&mut d, opts()).with_subflows(subflows.clone()).run_flow(&flow).status, FlowStatus::Passed);
    assert!(std::rc::Rc::ptr_eq(&first, &parsed(&subflows)), "the second flow took the first's parse");
    std::fs::write(&sub, "appId: com.app\n---\n- inputText: bye\n").unwrap();
    assert_eq!(Runner::new(&mut d, opts()).with_subflows(subflows.clone()).run_flow(&flow).status, FlowStatus::Passed);
    assert!(!std::rc::Rc::ptr_eq(&first, &parsed(&subflows)), "a changed file is parsed again");
    assert_eq!(d.log, vec!["text hi", "text hi", "text bye"]);
}

#[test]
fn run_flow_runs_a_file_next_to_the_flow_with_its_env() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    std::fs::write(dir.path().join("sub/type.yaml"), "appId: com.app\n---\n- inputText: ${WORD}\n").unwrap();
    let mut d = app();
    let r = run_file(&mut d, dir.path(), "appId: com.app\n---\n- runFlow:\n    file: sub/type.yaml\n    env:\n      WORD: nested\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert_eq!(d.log, vec!["text nested"]);
    assert!(r.steps.len() >= 2, "nested steps are reported too");
    assert_eq!(r.steps[1].depth, 2);
}

#[test]
fn run_flow_when_skips_unless_the_condition_holds() {
    let mut d = app();
    passes(
        &mut d,
        "- runFlow:\n    when:\n      visible: Sign in\n    commands:\n      - inputText: a\n- runFlow:\n    when:\n      visible: Cookies\n    commands:\n      - inputText: b\n- runFlow:\n    when:\n      notVisible: Cookies\n    commands:\n      - inputText: c\n- runFlow:\n    when:\n      platform: iOS\n    commands:\n      - inputText: d\n- runFlow:\n    when:\n      true: ${1 == 1}\n    commands:\n      - inputText: e\n",
    );
    assert_eq!(d.log, vec!["text a", "text c", "text e"]);
}

#[test]
fn a_skipped_run_flow_is_reported_as_skipped() {
    let mut d = app();
    let r = run(&mut d, "appId: a\n---\n- runFlow:\n    when:\n      platform: iOS\n    commands:\n      - back\n");
    assert_eq!(r.steps[0].status, virtuoso::runner::StepStatus::Skipped);
}

#[test]
fn a_failure_inside_run_flow_fails_the_flow() {
    let err = fails(&mut app(), "- runFlow:\n    commands:\n      - tapOn: Missing\n");
    assert!(err.contains("Missing"), "{err}");
}

#[test]
fn repeat_runs_commands_a_number_of_times_or_while_a_condition_holds() {
    let mut d = app();
    passes(&mut d, "- repeat:\n    times: 3\n    commands:\n      - inputText: x\n");
    assert_eq!(d.log, vec!["text x"; 3]);
    let mut d = FakeDevice::new();
    d.add_screen("a", FakeScreen::new(vec![node("Next", [0, 0, 100, 100]).goes_to("b")]));
    d.add_screen("b", FakeScreen::new(vec![node("Next", [0, 0, 100, 100]).goes_to("c")]));
    d.add_screen("c", FakeScreen::new(vec![node("Done", [0, 0, 100, 100])]));
    d.show("a");
    passes(&mut d, "- repeat:\n    while:\n      visible: Next\n    commands:\n      - tapOn: Next\n");
    assert_eq!(d.log.len(), 2);
}

#[test]
fn repeat_times_and_while_together_stop_at_whichever_ends_first() {
    let mut d = app();
    passes(&mut d, "- repeat:\n    times: 2\n    while:\n      visible: Sign in\n    commands:\n      - inputText: x\n");
    assert_eq!(d.log, vec!["text x"; 2]);
}

#[test]
fn retry_runs_commands_again_until_they_pass() {
    let mut d = app();
    d.show_after_reads("welcome", 12);
    passes(&mut d, "- retry:\n    maxRetries: 3\n    commands:\n      - assertVisible:\n          text: Welcome\n          optional: false\n");
    let err = fails(&mut app(), "- retry:\n    maxRetries: 1\n    commands:\n      - tapOn: Never\n");
    assert!(err.contains("Never"), "{err}");
}

#[test]
fn run_script_runs_a_file_and_its_output_is_visible_to_later_steps() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("setup.js"), "output.user = PREFIX + '-1'").unwrap();
    let mut d = app();
    let r = run_file(&mut d, dir.path(), "appId: a\n---\n- runScript:\n    file: setup.js\n    env:\n      PREFIX: u\n- inputText: ${output.user}\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert_eq!(d.log, vec!["text u-1"]);
}

#[test]
fn hooks_run_around_the_flow_and_on_flow_complete_runs_after_a_failure() {
    let mut d = app();
    let r = run(&mut d, "appId: a\nonFlowStart:\n  - inputText: start\nonFlowComplete:\n  - inputText: end\n---\n- tapOn: Missing\n");
    assert_eq!(r.status, FlowStatus::Failed);
    assert_eq!(d.log, vec!["text start", "text end"]);
}

#[test]
fn flow_env_wins_over_command_line_env_and_can_use_it() {
    let mut d = app();
    let r = Runner::new(&mut d, RunOptions { env: vec![("A".into(), "cli".into()), ("B".into(), "cli".into())], ..opts() })
        .run_flow(&parse_flow("appId: a\nenv:\n  A: flow\n  C: ${B}-x\n---\n- inputText: ${A} ${B} ${C}\n", None).unwrap());
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert_eq!(d.log, vec!["text flow cli cli-x"]);
}

#[test]
fn maestro_variables_are_set_for_every_flow() {
    let dir = tempfile::tempdir().unwrap();
    let mut d = app();
    let r = run_file(&mut d, dir.path(), "appId: a\n---\n- inputText: ${MAESTRO_FILENAME} ${MAESTRO_DEVICE_UDID}\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert_eq!(d.log, vec!["text main fake-1"]);
}

#[test]
fn orientation_location_and_modes_reach_the_device() {
    let mut d = app();
    passes(
        &mut d,
        "- setOrientation: LANDSCAPE_LEFT\n- setLocation:\n    latitude: 52.37\n    longitude: 4.89\n- setAirplaneMode: enabled\n- toggleAirplaneMode\n- setDarkMode: true\n- assertDarkMode\n- toggleDarkMode\n- assertLightMode\n",
    );
    assert_eq!(
        d.log,
        vec!["orientation LandscapeLeft", "location 52.37,4.89", "airplane true", "airplane false", "dark true", "dark false"]
    );
    let err = fails(&mut app(), "- assertDarkMode\n");
    assert!(err.to_lowercase().contains("dark"), "{err}");
    assert!(fails(&mut app(), "- setOrientation: SIDEWAYS\n").contains("SIDEWAYS"));
}

#[test]
fn travel_moves_the_location_along_its_points() {
    let mut d = app();
    passes(&mut d, "- travel:\n    points:\n      - 0.0,0.0\n      - 0.0,0.001\n    speed: 100000\n");
    assert_eq!(d.log.first().unwrap(), "location 0,0");
    assert_eq!(d.log.last().unwrap(), "location 0,0.001");
}

#[test]
fn travel_keeps_to_its_speed_however_long_an_update_takes() {
    // Each update is a simctl call on iOS (~0.1-0.2 s): it is taken out of the pause before
    // the next, not added to it. ~111 m at 55.66 m/s: updates at 1 s and 2 s.
    let mut d = app();
    d.location_takes = Duration::from_millis(400);
    let start = std::time::Instant::now();
    passes(&mut d, "- travel:\n    points:\n      - 0.0,0.0\n      - 0.0,0.001\n    speed: 55.66\n");
    let took = start.elapsed();
    assert_eq!(d.log.iter().filter(|l| l.starts_with("location")).count(), 3, "{:?}", d.log);
    // The last update starts at 2 s and takes 0.4 s; the old pauses made it 3.2 s.
    assert!(took >= Duration::from_secs(2) && took < Duration::from_millis(2800), "took {took:?}");
}

#[test]
fn set_permissions_uses_the_flow_app() {
    let mut d = app();
    passes(&mut d, "- setPermissions:\n    permissions:\n      camera: allow\n      location: deny\n");
    assert_eq!(d.log, vec!["permissions com.app camera=allow,location=deny"]);
}

#[test]
fn add_media_sends_files_next_to_the_flow() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("cat.png"), b"png").unwrap();
    let mut d = app();
    let r = run_file(&mut d, dir.path(), "appId: a\n---\n- addMedia:\n    - cat.png\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert_eq!(d.log, vec!["media cat.png"]);
    let r = run_file(&mut app(), dir.path(), "appId: a\n---\n- addMedia:\n    - missing.png\n");
    assert!(r.error.unwrap().contains("missing.png"));
}

fn run_with_output(d: &mut FakeDevice, flow_dir: &std::path::Path, out: &std::path::Path, yaml: &str) -> virtuoso::runner::FlowResult {
    let path = flow_dir.join("main.yaml");
    let flow = parse_flow(yaml, Some(&path)).unwrap();
    Runner::new(d, RunOptions { output_dir: Some(out.to_path_buf()), ..opts() }).run_flow(&flow)
}

#[test]
fn take_screenshot_writes_a_png_into_the_output_folder() {
    let flows = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let mut d = app();
    let r = run_with_output(&mut d, flows.path(), out.path(), "appId: a\n---\n- takeScreenshot: home\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    let png = std::fs::read(out.path().join("home.png")).unwrap();
    assert_eq!(&png[1..4], b"PNG");
}

#[test]
fn assert_screenshot_compares_with_a_reference_image() {
    let flows = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    std::fs::write(flows.path().join("same.png"), virtuoso::image_util::solid_png(4, 8, [200, 200, 200])).unwrap();
    std::fs::write(flows.path().join("other.png"), virtuoso::image_util::solid_png(4, 8, [10, 10, 10])).unwrap();
    let r = run_with_output(&mut app(), flows.path(), out.path(), "appId: a\n---\n- assertScreenshot: same.png\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    let r = run_with_output(&mut app(), flows.path(), out.path(), "appId: a\n---\n- assertScreenshot: other.png\n");
    assert!(r.error.unwrap().contains('%'));
}

#[test]
fn assert_screenshot_without_a_reference_saves_one() {
    let flows = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let r = run_with_output(&mut app(), flows.path(), out.path(), "appId: a\n---\n- assertScreenshot: new.png\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert!(flows.path().join("new.png").exists());
}

#[test]
fn recordings_start_and_stop() {
    let flows = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let mut d = app();
    let r = run_with_output(&mut d, flows.path(), out.path(), "appId: a\n---\n- startRecording: demo\n- stopRecording\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert_eq!(d.log, vec!["record demo.mp4", "stop recording"]);
}

#[test]
fn hide_keyboard_does_not_settle_again_once_the_keyboard_is_gone() {
    let mut d = app();
    d.keyboard = true;
    passes(&mut d, "- hideKeyboard\n");
    assert_eq!(d.log, vec!["hide keyboard"]);
    assert_eq!(d.settles, 0, "the device already waited for the keyboard to go");
}

#[test]
fn scroll_until_visible_drags_over_half_the_screen_per_step() {
    let mut d = app();
    let _ = run(&mut d, "appId: a\n---\n- scrollUntilVisible:\n    element: Nowhere\n    timeout: 50\n");
    let (from, to) = d.log[0].strip_prefix("swipe ").unwrap().split_once(" -> ").unwrap();
    let y = |p: &str| p.split(',').nth(1).unwrap().split(' ').next().unwrap().parse::<i32>().unwrap();
    let dragged = y(from) - y(to);
    assert!(dragged * 100 >= 2400 * 55, "dragged {dragged} of 2400: {}", d.log[0]);
    assert!(y(to) >= 2400 * 20 / 100, "stays clear of the status bar: {}", d.log[0]);
}

#[test]
fn an_ios_scroll_drags_the_whole_list_box_less_its_tallest_row() {
    // A drag without a fling moves the list about as far as the finger goes: each step goes as
    // far as the box allows, with its tallest row of overlap so nothing goes by unseen, rather
    // than 55% of the screen (59 steps through Tester Army's 512-row list, each a settle).
    use virtuoso::screen::{ENABLED, SCROLLABLE, VISIBLE};
    let mut d = FakeDevice::new();
    d.platform = "ios";
    // The rows in the list, as iOS's tree has them (under the scroll view).
    let mut nodes = vec![node("", [0, 200, 1080, 2200]).depth(0).flags(VISIBLE | ENABLED | SCROLLABLE)];
    for i in 0..25 {
        nodes.push(node(&format!("Row {i}"), [0, 200 + i * 80, 1080, 280 + i * 80]).depth(1));
    }
    d.add_screen("list", FakeScreen::new(nodes));
    d.show("list");
    let _ = run(&mut d, "appId: a
---
- scrollUntilVisible:
    element: Nowhere
    timeout: 50
");
    let swipe = d.log.iter().find(|l| l.starts_with("swipe")).expect("a drag");
    let (from, to) = swipe.strip_prefix("swipe ").unwrap().split_once(" -> ").unwrap();
    let y = |p: &str| p.split(',').nth(1).unwrap().split(' ').next().unwrap().parse::<i32>().unwrap();
    let (from, to) = (y(from), y(to));
    assert!(from < 2200 && to > 200, "inside the box: {swipe}");
    let dragged = from - to;
    assert!(dragged >= 2000 - 80 - 220, "dragged {dragged} of the box's 2000 (rows 80): {swipe}");
}

#[test]
fn an_ios_scroll_starts_clear_of_a_footer_floating_over_the_list() {
    // Tester Army's Sticky Chrome Target: the agreement scrolls under a footer (a note and the
    // Continue button, a Pressable with no role) kept over the bottom of its list. A drag that
    // started on the footer went to it, and the list never moved. The drag keeps to the part of
    // the box nothing floats over.
    use virtuoso::screen::{ENABLED, SCROLLABLE, VISIBLE};
    let mut d = FakeDevice::new();
    d.platform = "ios";
    let mut nodes = vec![node("", [0, 260, 1080, 2400]).depth(0).flags(VISIBLE | ENABLED | SCROLLABLE)];
    // Rows to the screen's bottom and no further: none mounted beyond it (no fling first).
    for i in 0..18 {
        nodes.push(node(&format!("Section {i}"), [40, 260 + i * 120, 1040, 380 + i * 120]).depth(1));
    }
    nodes.push(node("Accept the terms at the bottom first", [40, 2150, 1040, 2190]).depth(0));
    nodes.push(node("Continue", [40, 2200, 1040, 2340]).id("continue-button").depth(0));
    d.add_screen("terms", FakeScreen::new(nodes));
    d.show("terms");
    let _ = run(&mut d, "appId: a
---
- scrollUntilVisible:
    element: Nowhere
    timeout: 50
");
    let y = |p: &str| p.split(',').nth(1).unwrap().split(' ').next().unwrap().parse::<i32>().unwrap();
    let swipes: Vec<&String> = d.log.iter().filter(|l| l.starts_with("swipe")).collect();
    assert!(!swipes.is_empty(), "{:?}", d.log);
    for swipe in swipes {
        let (from, to) = swipe.strip_prefix("swipe ").unwrap().split_once(" -> ").unwrap();
        assert!(y(from) < 2150 && y(to) < 2150, "clear of the footer: {swipe}");
        assert!(y(from) - y(to) > 1000, "still most of the box: {swipe}");
    }
}

#[test]
fn an_ios_scroll_stays_clear_of_a_bar_floating_over_the_top_of_the_list() {
    // A bar over the top of the list (a filter row kept over it) is kept clear of too: a drag
    // up that ended on it was taken by it.
    use virtuoso::screen::{CLICKABLE, ENABLED, SCROLLABLE, VISIBLE};
    let mut d = FakeDevice::new();
    d.platform = "ios";
    let mut nodes = vec![node("", [0, 200, 1080, 2200]).depth(0).flags(VISIBLE | ENABLED | SCROLLABLE)];
    for i in 0..25 {
        nodes.push(node(&format!("Row {i}"), [0, 200 + i * 80, 1080, 280 + i * 80]).depth(1));
    }
    nodes.push(node("Filters", [0, 200, 1080, 320]).depth(0).flags(VISIBLE | ENABLED | CLICKABLE));
    d.add_screen("list", FakeScreen::new(nodes));
    d.show("list");
    let _ = run(&mut d, "appId: a
---
- scrollUntilVisible:
    element: Nowhere
    direction: UP
    timeout: 50
");
    let y = |p: &str| p.split(',').nth(1).unwrap().split(' ').next().unwrap().parse::<i32>().unwrap();
    let swipe = d.log.iter().find(|l| l.starts_with("swipe")).expect("a drag");
    let (from, to) = swipe.strip_prefix("swipe ").unwrap().split_once(" -> ").unwrap();
    assert!(y(from) > 320 && y(to) > 320, "clear of the bar over the top: {swipe}");
}

#[test]
fn an_ios_scroll_keeps_the_whole_box_when_what_floats_over_it_would_leave_too_little() {
    // Bars over most of the box: what is left is too short to drag in, and the box is used whole.
    use virtuoso::screen::{CLICKABLE, ENABLED, SCROLLABLE, VISIBLE};
    let mut d = FakeDevice::new();
    d.platform = "ios";
    let mut nodes = vec![node("", [0, 200, 1080, 2200]).depth(0).flags(VISIBLE | ENABLED | SCROLLABLE)];
    for i in 0..25 {
        nodes.push(node(&format!("Row {i}"), [0, 200 + i * 80, 1080, 280 + i * 80]).depth(1));
    }
    nodes.push(node("Top", [0, 200, 1080, 790]).depth(0).flags(VISIBLE | ENABLED | CLICKABLE));
    nodes.push(node("Bottom", [0, 1610, 1080, 2200]).depth(0).flags(VISIBLE | ENABLED | CLICKABLE));
    d.add_screen("list", FakeScreen::new(nodes));
    d.show("list");
    let _ = run(&mut d, "appId: a
---
- scrollUntilVisible:
    element: Nowhere
    timeout: 50
");
    let swipe = d.log.iter().find(|l| l.starts_with("swipe")).expect("a drag");
    let (from, to) = swipe.strip_prefix("swipe ").unwrap().split_once(" -> ").unwrap();
    let y = |p: &str| p.split(',').nth(1).unwrap().split(' ').next().unwrap().parse::<i32>().unwrap();
    assert!(y(from) - y(to) > 1000, "the whole box: {swipe}");
}

#[test]
fn scrolling_up_and_down_ends_each_drag_with_a_cancel_so_no_list_flings() {
    // A React Native list flung now and then on a lift, however still the finger had been.
    let mut d = app();
    let _ = run(&mut d, "appId: a
---
- scrollUntilVisible:
    element: Nowhere
    timeout: 50
");
    let _ = run(&mut d, "appId: a
---
- scrollUntilVisible:
    element: Nowhere
    direction: UP
    timeout: 50
");
    let swipes: Vec<&String> = d.log.iter().filter(|l| l.starts_with("swipe")).collect();
    assert!(swipes.len() >= 2 && swipes.iter().all(|l| l.ends_with("50ms cancel")), "{swipes:?}");
}

#[test]
fn commands_without_their_own_wording_are_described_by_name() {
    let flow = parse_flow("appId: a\n---\n- back\n- hideKeyboard\n- waitForAnimationToEnd\n- dismissAlert\n- scrollUntilVisible:\n    element: X\n", None).unwrap();
    let names: Vec<String> = flow.commands.iter().map(|s| virtuoso::runner::describe(&s.cmd)).collect();
    assert_eq!(names, ["Back", "HideKeyboard", "WaitForAnimationToEnd", "Alert", "ScrollUntilVisible"]);
}

#[test]
fn a_png_written_by_virtuoso_reads_back_pixel_for_pixel() {
    use virtuoso::image_util::{crop, decode, encode, Rgba};
    // 300x300 RGBA is 360 KB of pixels: several deflate blocks.
    let pixels: Vec<u8> = (0..300 * 300).flat_map(|i: u32| [(i % 251) as u8, (i / 300) as u8, (i * 7 % 256) as u8, 255]).collect();
    let img = Rgba { width: 300, height: 300, pixels };
    assert_eq!(decode(&encode(&img)).unwrap(), img);
    let part = crop(&img, 10, 20, 110, 70);
    assert_eq!(decode(&encode(&part)).unwrap(), part);
}

/// A `w`x`h` PNG of `color` at `depth` bits, its samples from `f(x, y, channel)`.
fn png_of(w: u32, h: u32, color: png::ColorType, depth: png::BitDepth, f: impl Fn(u32, u32, usize) -> u8) -> Vec<u8> {
    let channels = color.samples();
    let bytes = if depth == png::BitDepth::Sixteen { 2 } else { 1 };
    let data: Vec<u8> = (0..h).flat_map(|y| (0..w).flat_map(move |x| (0..channels).map(move |c| (x, y, c)))).flat_map(|(x, y, c)| vec![f(x, y, c); bytes]).collect();
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(color);
    e.set_depth(depth);
    if color == png::ColorType::Indexed {
        e.set_palette((0..=255u8).flat_map(|i| [i, 255 - i, i / 2]).collect::<Vec<u8>>());
    }
    e.write_header().unwrap().write_image_data(&data).unwrap();
    out
}

#[test]
fn screenshots_compare_and_crop_row_by_row_as_they_did_whole() {
    // Decoding a screenshot whole is ~10 MB of pixels (two for assertScreenshot): the largest
    // memory any flow used. Read a row at a time, the answers are the same.
    use png::{BitDepth, ColorType};
    use virtuoso::image_util::{crop, crop_png, decode, similarity, similarity_png};
    let (w, h) = (37, 23);
    let images = [
        png_of(w, h, ColorType::Rgba, BitDepth::Eight, |x, y, c| (x * 7 + y * 3 + c as u32 * 40) as u8),
        png_of(w, h, ColorType::Rgba, BitDepth::Eight, |x, y, c| (x * 7 + y * 3 + c as u32 * 40 + (x % 3) * 9) as u8),
        png_of(w, h, ColorType::GrayscaleAlpha, BitDepth::Eight, |x, y, c| if c == 1 { 200 } else { (x * 5 + y) as u8 }),
        png_of(w, h, ColorType::Grayscale, BitDepth::Eight, |x, y, _| (x * 5 + y) as u8),
        png_of(w, h, ColorType::Rgb, BitDepth::Eight, |x, y, c| (x * 7 + y * 3 + c as u32 * 40) as u8),
        png_of(w, h, ColorType::Rgba, BitDepth::Sixteen, |x, y, c| (x * 7 + y * 3 + c as u32 * 40) as u8),
        png_of(w, h, ColorType::Indexed, BitDepth::Eight, |x, y, _| (x * 6 + y) as u8),
        png_of(w + 1, h, ColorType::Rgba, BitDepth::Eight, |_, _, _| 9),
        virtuoso::image_util::solid_png(w, h, [9, 9, 9]),
    ];
    for (i, a) in images.iter().enumerate() {
        for (j, b) in images.iter().enumerate() {
            let whole = similarity(&decode(a).unwrap(), &decode(b).unwrap());
            assert_eq!(similarity_png(a, b).unwrap(), whole, "images {i} and {j}");
        }
        for (l, t, r, b) in [(3, 4, 20, 15), (-5, -5, 100, 100), (10, 10, 10, 20), (30, 20, 5, 2), (0, 22, 37, 23)] {
            assert_eq!(crop_png(a, l, t, r, b).unwrap(), crop(&decode(a).unwrap(), l, t, r, b), "image {i} cropped to {l},{t},{r},{b}");
        }
    }
}

#[test]
fn a_when_true_condition_on_the_flows_env_is_false_when_it_does_not_hold() {
    let mut d = app();
    let r = run(&mut d, "appId: a\nenv:\n  GREETING: Hello\n---\n- runFlow:\n    when:\n      true: ${GREETING == 'Hello'}\n    commands:\n      - inputText: yes\n- runFlow:\n    when:\n      true: ${GREETING == 'Bye'}\n    commands:\n      - inputText: no\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert_eq!(d.log, vec!["text yes"]);
}


fn with_condition_timeout(ms: u64) -> RunOptions {
    RunOptions { condition_timeout: std::time::Duration::from_millis(ms), ..opts() }
}

#[test]
fn checks_for_popups_that_never_show_share_one_wait_from_the_last_change() {
    // As in speedrun: a `when: visible:` waits until the condition timeout has passed since
    // the last command that may have changed the app, not the whole timeout each.
    let mut d = app();
    let flow = parse_flow(
        "appId: a\n---\n- evalScript: ${1}\n- runFlow:\n    when:\n      visible: Cookies\n    commands:\n      - back\n- runFlow:\n    when:\n      visible: Promo\n    commands:\n      - back\n- runFlow:\n    when:\n      visible: Survey\n    commands:\n      - back\n",
        None,
    )
    .unwrap();
    let start = std::time::Instant::now();
    let r = Runner::new(&mut d, with_condition_timeout(400)).run_flow(&flow);
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert!(start.elapsed() < std::time::Duration::from_millis(800), "three checks took {:?}", start.elapsed());
}

#[test]
fn a_check_after_a_tap_waits_the_whole_condition_timeout_again() {
    let mut d = app();
    let flow = parse_flow(
        "appId: a\n---\n- runFlow:\n    when:\n      visible: Cookies\n    commands:\n      - back\n- tapOn: Sign in\n- runFlow:\n    when:\n      visible: Promo\n    commands:\n      - back\n",
        None,
    )
    .unwrap();
    let start = std::time::Instant::now();
    let r = Runner::new(&mut d, with_condition_timeout(300)).run_flow(&flow);
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert!(start.elapsed() >= std::time::Duration::from_millis(550), "only {:?}", start.elapsed());
}

/// How long a check for an absent popup takes when `between` runs after a first check has
/// used up the whole condition timeout (300 ms).
fn a_second_check_after(between: &str) -> std::time::Duration {
    let mut d = app();
    let flow = parse_flow(
        &format!("appId: a\n---\n- runFlow:\n    when:\n      visible: Cookies\n    commands:\n      - back\n{between}- runFlow:\n    when:\n      visible: Promo\n    commands:\n      - back\n"),
        None,
    )
    .unwrap();
    let r = Runner::new(&mut d, with_condition_timeout(300)).run_flow(&flow);
    assert_eq!(r.status, FlowStatus::Passed, "{between}: {:?}", r.error);
    // The last top-level step is the second check.
    r.steps.iter().rev().find(|s| s.depth == 1).unwrap().duration
}

#[test]
fn a_check_after_a_command_maestro_does_not_count_as_a_change_shares_the_window_before() {
    // Maestro (Orchestra.kt, executeCommand) restarts an optional lookup's window only after a
    // command whose handler returns "mutating": setPermissions, clearKeychain, setClipboard,
    // startRecording and stopRecording return false.
    for between in [
        "- setPermissions:\n    permissions:\n      camera: allow\n",
        "- clearKeychain\n",
        "- setClipboard: hello\n",
        "- startRecording: clip\n- stopRecording\n",
    ] {
        let took = a_second_check_after(between);
        assert!(took < std::time::Duration::from_millis(150), "after {between:?} the check took {took:?}");
    }
}

#[test]
fn a_check_after_wait_for_animation_to_end_waits_a_fresh_window() {
    // Maestro's waitForAnimationToEnd returns true ("mutating"), so the window starts again.
    let took = a_second_check_after("- waitForAnimationToEnd\n");
    assert!(took >= std::time::Duration::from_millis(250), "only {took:?}");
}

#[test]
fn a_tap_under_a_loading_overlay_waits_for_it_to_go() {
    let key = || node("1", [60, 650, 360, 780]).goes_to("next digit");
    let mut d = FakeDevice::new();
    let mut spinner = node("", [500, 1100, 580, 1180]).depth(2);
    spinner.el.class = "android.widget.ProgressBar".into();
    d.add_screen("loading", FakeScreen::new(vec![key(), node("", [0, 136, 1080, 2400]).covers(), spinner]));
    d.add_screen("ready", FakeScreen::new(vec![key()]));
    d.add_screen("next digit", FakeScreen::new(vec![node("Confirm your PIN", [0, 300, 1080, 400])]));
    d.show("loading");
    d.show_after_reads("ready", 4);
    passes(&mut d, "- tapOn: \"1\"\n- assertVisible: Confirm your PIN\n");
}

#[test]
fn a_tap_waits_for_its_element_to_stop_moving() {
    // A banner growing in above it pushes the button down: the tap goes where it comes to rest.
    let mut d = FakeDevice::new();
    for (name, top) in [("shifting", 1000), ("pushed", 1200)] {
        d.add_screen(name, FakeScreen::new(vec![node("Like", [80, top, 220, top + 50])]));
    }
    d.show("shifting");
    d.show_after_reads("pushed", 2);
    passes(&mut d, "- tapOn: Like\n");
    assert_eq!(d.log, vec!["tap 150,1225"], "tapped where it rests, not where it was first seen");
}

#[test]
fn a_tap_takes_an_element_a_pixel_apart_from_one_read_to_the_next_as_still() {
    // A phone's sub-pixel layout rounds to bounds a pixel apart from read to read (an emulated
    // Pixel 7's 2.625 scale): the tap took that for movement and waited its whole 2 s.
    let mut d = FakeDevice::new();
    d.add_screen("a", FakeScreen::new(vec![node("Like", [80, 1000, 220, 1050])]));
    d.add_screen("b", FakeScreen::new(vec![node("Like", [80, 1001, 220, 1051])]));
    d.flicker("a", "b");
    let began = std::time::Instant::now();
    passes(&mut d, "- tapOn: Like
");
    assert!(began.elapsed() < std::time::Duration::from_millis(500), "took {:?}", began.elapsed());
    assert_eq!(d.log.len(), 1);
}

#[test]
fn a_tap_checks_where_its_element_is_with_one_fresh_read() {
    // A cached read can hold bounds a layout change made stale without an event (a Reanimated
    // height animation): the check before the tap reads past the cache, once on a still screen.
    let mut d = app();
    passes(&mut d, "- tapOn: Sign in\n");
    assert_eq!(d.log, vec!["tap 200,130"]);
    assert_eq!(d.fresh_reads, 1);
}

#[test]
fn scrolling_to_an_element_not_yet_on_the_screen_keeps_to_cached_reads() {
    // A read past the cache costs a whole tree from the app: a scroll down a long list to a
    // row reads it only when the row shows in a state the selector does not want.
    let mut d = FakeDevice::new();
    d.add_screen("top", FakeScreen::new(vec![node("Row 1", [0, 400, 1080, 525])]).scrolls_to("middle"));
    d.add_screen("middle", FakeScreen::new(vec![node("Row 60", [0, 400, 1080, 525])]).scrolls_to("end"));
    d.add_screen("end", FakeScreen::new(vec![node("Row 120", [0, 400, 1080, 525])]));
    d.show("top");
    passes(&mut d, "- scrollUntilVisible:\n    element: Row 120\n");
    assert_eq!(d.fresh_reads, 0);
}

#[test]
fn a_tap_drags_a_row_out_from_under_a_sticky_header_first() {
    // Scrolled up to it, the row sits under its section's sticky header, which would take the
    // tap: as a user would, the list is dragged down until the row shows, and the row tapped.
    let mut d = FakeDevice::new();
    let list = || node("", [0, 387, 1080, 2400]).flags(virtuoso::screen::VISIBLE | virtuoso::screen::ENABLED | virtuoso::screen::SCROLLABLE);
    let header = || node("Section A", [42, 413, 1038, 464]).depth(2).covers();
    d.add_screen("under", FakeScreen::new(vec![list(), node("Row 3", [0, 387, 1080, 455]).depth(2).goes_to("picked"), header()]).scrolls_back("clear"));
    d.add_screen("clear", FakeScreen::new(vec![list(), header(), node("Row 3", [0, 700, 1080, 825]).depth(2).goes_to("picked")]));
    d.add_screen("picked", FakeScreen::new(vec![node("Picked row 3", [0, 272, 1080, 386])]));
    d.show("under");
    passes(&mut d, "- tapOn: Row 3\n- assertVisible: Picked row 3\n");
    assert!(d.log.first().is_some_and(|l| l.starts_with("swipe")), "dragged clear first: {:?}", d.log);
}

#[test]
fn a_rows_own_views_listed_after_its_label_do_not_count_as_a_bar_over_it() {
    // iOS 26's Settings lists a cell's backgrounds after its label, at the cell's bounds: they
    // are the row itself, not a header over it, and nothing is dragged.
    let mut d = FakeDevice::new();
    let list = || node("", [0, 102, 414, 862]).flags(virtuoso::screen::VISIBLE | virtuoso::screen::ENABLED | virtuoso::screen::SCROLLABLE);
    d.add_screen(
        "list",
        FakeScreen::new(vec![
            list(),
            node("", [20, 451, 394, 504]).depth(2),
            node("Display & Text Size", [38, 464, 224, 492]).depth(3).goes_to("display"),
            node("", [20, 451, 394, 504]).depth(3),
            node("", [20, 451, 394, 504]).depth(3),
        ]),
    );
    d.add_screen("display", FakeScreen::new(vec![node("Bold Text", [0, 300, 414, 350])]));
    d.show("list");
    passes(&mut d, "- tapOn: Display & Text Size
- assertVisible: Bold Text
");
    assert!(!d.log.iter().any(|l| l.starts_with("swipe")), "no drag: {:?}", d.log);
}

#[test]
fn a_view_behind_a_row_does_not_count_as_a_bar_over_it() {
    // iOS lists a section's background before its cells: it overlaps the row, but it is drawn
    // behind it, so the tap lands on the row and nothing is dragged.
    let mut d = FakeDevice::new();
    let list = || node("", [0, 100, 1080, 2400]).flags(virtuoso::screen::VISIBLE | virtuoso::screen::ENABLED | virtuoso::screen::SCROLLABLE);
    let background = || node("", [40, 280, 1040, 900]).depth(2);
    d.add_screen("list", FakeScreen::new(vec![list(), background(), node("General", [40, 300, 1040, 400]).depth(2).goes_to("general")]));
    d.add_screen("general", FakeScreen::new(vec![node("About", [0, 300, 1080, 400])]));
    d.show("list");
    passes(&mut d, "- tapOn: General
- assertVisible: About
");
    assert!(!d.log.iter().any(|l| l.starts_with("swipe")), "no drag: {:?}", d.log);
}

#[test]
fn scrolling_until_an_element_is_in_a_state_reads_past_a_stale_cache_before_scrolling_on() {
    // A double tap likes the post, but the cached read still shows its button unselected (the
    // state changed without an event): scrolling on would carry the button off the screen.
    let mut d = FakeDevice::new();
    let liked = |selected: bool| {
        let n = node("Like", [80, 1800, 220, 1850]).id("like-2");
        if selected { n.flags(virtuoso::screen::VISIBLE | virtuoso::screen::ENABLED | virtuoso::screen::SELECTED) } else { n }
    };
    d.add_screen("unliked", FakeScreen::new(vec![liked(false)]));
    d.add_screen("liked", FakeScreen::new(vec![liked(true)]));
    d.show("liked");
    d.cache_stale("unliked");
    passes(&mut d, "- scrollUntilVisible:\n    element:\n      id: like-2\n      selected: true\n");
    assert!(d.log.is_empty(), "no scroll past the liked button: {:?}", d.log);
}

#[test]
fn an_element_its_scrolling_box_cuts_off_is_not_yet_wholly_in_view() {
    // Inside the window but half below its feed's bottom edge: a tap at its middle would land
    // outside the feed. It is scrolled on until all of it shows.
    use virtuoso::screen::{CLIPPED, ENABLED, SCROLLABLE, VISIBLE};
    let mut d = FakeDevice::new();
    let feed = || node("", [0, 300, 1080, 1500]).flags(VISIBLE | ENABLED | SCROLLABLE);
    d.add_screen("cut", FakeScreen::new(vec![feed(), node("Claim", [400, 1480, 680, 1540]).depth(2).flags(VISIBLE | ENABLED | CLIPPED)]).scrolls_to("whole"));
    d.add_screen("whole", FakeScreen::new(vec![feed(), node("Claim", [400, 1000, 680, 1060]).depth(2)]));
    d.show("cut");
    passes(&mut d, "- scrollUntilVisible:\n    element: Claim\n");
    assert_eq!(d.log.iter().filter(|l| l.starts_with("swipe")).count(), 1, "{:?}", d.log);
    // Asked to show only half of it, a cut-off element will do.
    d.show("cut");
    d.log.clear();
    passes(&mut d, "- scrollUntilVisible:\n    element: Claim\n    visibilityPercentage: 50\n");
    assert!(d.log.is_empty(), "{:?}", d.log);
}

#[test]
fn on_the_web_a_scroll_in_a_box_drags_all_of_it_but_the_tallest_row_it_holds() {
    // A table in a 500 px box, under the window's middle. Each screen overlaps the last by its
    // tallest row and a little (so each row shows whole on one of them), but by at least a
    // tenth of the box, and at most a fifth (Playwright's and Puppeteer's wheel steps are 80% of
    // it). 40 px rows: 90% a drag. Elsewhere it stays 85% to 15%.
    let swipe = |platform: &'static str, row: i32| {
        let mut d = FakeDevice::new();
        d.platform = platform;
        d.height = 1300;
        let table = node("", [0, 400, 1080, 900]).flags(virtuoso::screen::VISIBLE | virtuoso::screen::ENABLED | virtuoso::screen::SCROLLABLE);
        d.add_screen("table", FakeScreen::new(vec![table, node("Row 1", [0, 400, 1080, 400 + row]).depth(2), node("Row 2", [0, 400 + row, 1080, 400 + 2 * row]).depth(2)]));
        d.show("table");
        let r = run(&mut d, "appId: a
---
- scrollUntilVisible:
    element: Row 900
    timeout: 1
");
        assert_eq!(r.status, FlowStatus::Failed);
        d.log.iter().find(|l| l.starts_with("swipe")).expect("a swipe").clone()
    };
    assert_eq!(swipe("web", 40), "swipe 540,875 -> 540,425 50ms cancel", "40 px rows: a tenth of the box over");
    assert_eq!(swipe("web", 70), "swipe 540,863 -> 540,437 50ms cancel", "70 px rows: the row and 4 px over");
    assert_eq!(swipe("web", 120), "swipe 540,850 -> 540,450 50ms cancel", "120 px rows: a fifth of the box at most");
    assert_eq!(swipe("android", 40), "swipe 540,825 -> 540,475 50ms cancel");
}

#[test]
fn scrolling_sideways_drags_across_the_list_that_scrolls_sideways() {
    let mut d = FakeDevice::new();
    let mut cards = node("", [0, 300, 1080, 600]).flags(virtuoso::screen::VISIBLE | virtuoso::screen::ENABLED | virtuoso::screen::SCROLLABLE);
    cards.el.class = "android.widget.HorizontalScrollView".into();
    d.add_screen("cards", FakeScreen::new(vec![cards, node("Card 1", [0, 300, 500, 600]).depth(2), node("Card 2", [520, 300, 1020, 600]).depth(2)]));
    d.show("cards");
    let r = run(&mut d, "appId: a\n---\n- scrollUntilVisible:\n    element: Card 25\n    direction: RIGHT\n    timeout: 1\n");
    assert_eq!(r.status, FlowStatus::Failed);
    let swipe = d.log.iter().find(|l| l.starts_with("swipe")).expect("a swipe");
    assert!(swipe.contains(",450 -> ") && swipe.ends_with(",450 50ms"), "{swipe}");
}

#[test]
fn a_swipe_or_scroll_takes_the_screen_size_without_reading_the_screen() {
    // A whole tree costs ~130 ms on an iOS simulator: where a swipe goes needs only the size.
    let mut d = app();
    passes(&mut d, "- swipe:\n    direction: UP\n- scroll\n- swipe:\n    start: 50%, 80%\n    end: 50%, 20%\n- tapOn:\n    point: 50%, 50%\n");
    assert_eq!(d.reads + d.fresh_reads, 0, "{:?}", d.log);
    assert_eq!(d.log[0], "swipe 540,1200 -> 540,240 400ms fling");
}

#[test]
fn waiting_for_an_alert_reads_afresh_after_the_first_look() {
    // A device keeps its last read for the next command's first look (iOS): a wait polls past it.
    let mut d = FakeDevice::new();
    d.add_screen("plain", FakeScreen::new(vec![node("Hello", [100, 100, 300, 160])]));
    d.add_screen("alert", FakeScreen::new(vec![node("Allow", [100, 500, 300, 560])]));
    d.show("alert");
    d.cache_stale("plain");
    passes(&mut d, "- acceptAlert\n");
    assert_eq!(d.log, vec!["tap 200,530"]);
}

#[test]
fn erasing_on_ios_sends_no_more_deletes_than_the_focused_field_holds() {
    // iOS types each delete as a key event, 10 ms apart: 50 for a 5-letter field is 450 ms lost.
    use virtuoso::screen::{EDITABLE, ENABLED, FOCUSED, PASSWORD, VISIBLE};
    let field = |text: &str, extra: u32| node(text, [0, 100, 1080, 200]).flags(VISIBLE | ENABLED | EDITABLE | FOCUSED | extra);
    let mut d = FakeDevice::new();
    d.platform = "ios";
    d.add_screen("form", FakeScreen::new(vec![field("hello", 0)]));
    d.add_screen("secret", FakeScreen::new(vec![field("•••", PASSWORD)]));
    d.add_screen("empty", FakeScreen::new(vec![field("", 0)]));
    d.show("form");
    passes(&mut d, "- eraseText\n- eraseText: 3\n");
    assert_eq!(d.log, vec!["erase 5", "erase 3"]);
    // A secure field hides its length, and an empty one may only not show its value: as asked.
    for s in ["secret", "empty"] {
        d.log.clear();
        d.show(s);
        passes(&mut d, "- eraseText\n");
        assert_eq!(d.log, vec!["erase 50"], "{s}");
    }
    // Android erases in one call: as asked.
    let mut a = FakeDevice::new();
    a.add_screen("form", FakeScreen::new(vec![field("hello", 0)]));
    a.show("form");
    passes(&mut a, "- eraseText\n");
    assert_eq!(a.log, vec!["erase 50"]);
}

#[test]
fn a_tap_on_a_still_screen_checks_and_taps_in_one_request() {
    // On iOS, the check that the element has not moved and the tap are one agent request.
    let mut d = app();
    passes(&mut d, "- tapOn: Sign in\n");
    assert_eq!(d.log, vec!["tap 200,130"]);
    assert_eq!(d.taps_if_unchanged, 1);
}

#[test]
fn a_tap_looks_for_its_element_on_a_screen_to_act_on() {
    // Not a read a check just made (a modal fading in can be in it, and takes no touch yet).
    let mut d = app();
    passes(&mut d, "- assertVisible: Sign in\n- tapOn: Sign in\n");
    assert_eq!(d.looks_to_act_on, 1);
}

/// The reads one command makes: (screen reads, of them fresh ones, looks to act on, screen
/// size asks). Each is an agent request on a device.
fn reads_of(d: &mut FakeDevice, cmds: &str) -> (usize, usize, usize, usize) {
    (d.reads, d.fresh_reads, d.looks_to_act_on, d.rect_reads) = (0, 0, 0, 0);
    passes(d, cmds);
    (d.reads, d.fresh_reads, d.looks_to_act_on, d.rect_reads)
}

#[test]
fn each_command_makes_the_reads_it_makes_today() {
    // A benchmark guard: a read brought back into a command fails no flow, it only makes the
    // benchmark slower. These are the counts as they stand; a change that removes a read
    // lowers its number here, and one that adds a read has to say why.
    use virtuoso::screen::{CLICKABLE, EDITABLE, ENABLED, FOCUSED, KEYBOARD, VISIBLE};
    let mut d = app();
    let check = |d: &mut FakeDevice, cmds: &str, want: (usize, usize, usize, usize)| {
        assert_eq!(reads_of(d, cmds), want, "(reads, fresh, to act on, size) for {cmds:?}");
    };
    check(&mut d, "- assertVisible: Sign in\n", (1, 0, 0, 0));
    // Already in view: the one look, a look to act on (it decides the scroll).
    check(&mut d, "- scrollUntilVisible:\n    element: Sign in\n", (1, 0, 1, 0));
    // The lookup, then the fresh read the tap goes with (tap_if_unchanged: one request).
    check(&mut d, "- tapOn: Sign in\n", (2, 1, 1, 0));
    check(&mut d, "- assertNotVisible: Sign in\n", (1, 0, 0, 0));
    check(&mut d, "- back\n", (0, 0, 0, 0));
    // A swipe reads no screen, only its size.
    check(&mut d, "- swipe:\n    direction: LEFT\n", (0, 0, 0, 1));
    check(&mut d, "- scroll\n", (0, 0, 0, 1));
    check(&mut d, "- inputText: hello\n", (0, 0, 0, 0));
    check(&mut d, "- tapOn:\n    point: 50%,50%\n", (0, 0, 0, 1));

    // A field with focus and its keyboard up.
    let key = |label: &str, b| node(label, b).flags(VISIBLE | ENABLED | CLICKABLE | KEYBOARD);
    d.add_screen(
        "typing",
        FakeScreen::new(vec![
            node("hello", [0, 100, 1080, 200]).flags(VISIBLE | ENABLED | EDITABLE | FOCUSED),
            key("q", [0, 1963, 100, 2118]),
        ]),
    );
    d.show("typing");
    // hideKeyboard looks afresh once, for a keyboard still coming up.
    check(&mut d, "- inputText: hello\n- hideKeyboard\n", (1, 1, 0, 0));
    d.show("typing");
    // The keyboard shown has no Delete key: the cached look (Android's, a miss here), one
    // fresh look, then the key event.
    check(&mut d, "- pressKey: Backspace\n", (2, 1, 1, 0));
    check(&mut d, "- pressKey: Back\n", (0, 0, 0, 0));
}

#[test]
fn waiting_for_an_element_to_turn_enabled_reads_past_a_stale_cache_now_and_then() {
    // The app enabled Next without an event (app/sign_in on a slow runner): reads that only
    // follow events kept showing it disabled for 17 s. A wait on a state reads afresh at times.
    let mut d = FakeDevice::new();
    let next = |enabled: bool| {
        let n = node("Next", [100, 1800, 980, 1900]);
        if enabled { n } else { n.flags(virtuoso::screen::VISIBLE) }
    };
    d.add_screen("disabled", FakeScreen::new(vec![next(false)]));
    d.add_screen("enabled", FakeScreen::new(vec![next(true)]));
    d.show("enabled");
    d.cache_stale("disabled");
    let opts = RunOptions { lookup_timeout: Duration::from_secs(3), ..opts() };
    let wait = |d: &mut FakeDevice, cmd: &str| {
        let flow = parse_flow(&format!("appId: com.app\n---\n{cmd}"), None).unwrap();
        let start = std::time::Instant::now();
        let r = Runner::new(d, opts.clone()).run_flow(&flow);
        (r, start.elapsed())
    };
    let (r, took) = wait(&mut d, "- assertVisible:\n    text: Next\n    enabled: true\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert!(took < Duration::from_millis(2000), "took {took:?}");
    assert_eq!(d.fresh_reads, 1);
    // The same for waiting until the disabled one is gone.
    d.fresh_reads = 0;
    d.cache_stale("disabled");
    let (r, _) = wait(&mut d, "- assertNotVisible:\n    text: Next\n    enabled: false\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert_eq!(d.fresh_reads, 1);
    // A wait on no state reads as before: no fresh reads (a whole tree each).
    d.fresh_reads = 0;
    let (r, _) = wait(&mut d, "- assertVisible: Missing\n");
    assert_eq!(r.status, FlowStatus::Failed);
    assert_eq!(d.fresh_reads, 0);
}

#[test]
fn an_ios_key_is_pressed_without_a_read_when_the_settled_screen_shows_the_keyboard() {
    // iOS's keys are never found by their labels ("return", "delete"): the read past the cache
    // was only to wait for a keyboard coming up, and the screen the last settle held still on
    // shows it up already.
    use virtuoso::screen::{CLICKABLE, EDITABLE, ENABLED, FOCUSED, KEYBOARD, VISIBLE};
    let key = |label: &str, b| node(label, b).flags(VISIBLE | ENABLED | CLICKABLE | KEYBOARD);
    let field = || node("hello", [0, 100, 1080, 200]).flags(VISIBLE | ENABLED | EDITABLE | FOCUSED);
    let mut d = FakeDevice::new();
    d.platform = "ios";
    d.add_screen("typing", FakeScreen::new(vec![field(), key("delete", [914, 1963, 1075, 2118]), key("return", [914, 2118, 1075, 2274])]));
    d.show("typing");
    passes(&mut d, "- pressKey: Enter\n- pressKey: Backspace\n");
    assert_eq!(d.log, vec!["key Enter", "key Backspace"]);
    assert_eq!(d.fresh_reads, 0, "no read past the settled screen");
    // A focused field whose keyboard is not up yet: waited for, by reads past the cache.
    let mut d = FakeDevice::new();
    d.platform = "ios";
    d.add_screen("focused", FakeScreen::new(vec![field()]));
    d.add_screen("keyboard up", FakeScreen::new(vec![field(), key("return", [914, 2118, 1075, 2274])]));
    d.show("focused");
    d.show_after_reads("keyboard up", 3);
    passes(&mut d, "- pressKey: Enter\n");
    assert_eq!(d.log, vec!["key Enter"]);
    assert!(d.fresh_reads >= 1, "waited for the keyboard");
}

#[test]
fn a_tap_on_the_field_that_has_the_keyboard_waits_less_for_quiet() {
    // Tapping the focused field moves only its caret: no layout to wait out, so its settle
    // asks for a shorter quiet. Any other tap keeps the usual one.
    use virtuoso::screen::{CLICKABLE, EDITABLE, ENABLED, FOCUSED, KEYBOARD, VISIBLE};
    let mut d = FakeDevice::new();
    d.add_screen(
        "typing",
        FakeScreen::new(vec![
            node("Email", [0, 100, 1080, 200]).flags(VISIBLE | ENABLED | CLICKABLE | EDITABLE | FOCUSED),
            node("Phone", [0, 300, 1080, 400]).flags(VISIBLE | ENABLED | CLICKABLE | EDITABLE),
            node("", [914, 1963, 1075, 2118]).desc("Delete").flags(VISIBLE | ENABLED | CLICKABLE | KEYBOARD),
        ]),
    );
    d.show("typing");
    passes(&mut d, "- tapOn: Email
- tapOn: Phone
");
    assert_eq!(d.quiets, [Duration::from_millis(100), Duration::from_millis(300)]);
}

/// How long a flow takes on `d`, its conditions given 1 s.
fn timed(d: &mut FakeDevice, yaml: &str) -> Duration {
    let flow = parse_flow(yaml, None).unwrap();
    let start = std::time::Instant::now();
    let r = Runner::new(d, with_condition_timeout(1000)).run_flow(&flow);
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    start.elapsed()
}

#[test]
fn after_a_link_that_cannot_prompt_the_check_for_the_prompt_reads_the_screen_once() {
    // H03 (M058): on iOS a link into the flow's own app goes through XCTest's open, which never
    // asks "Open in “App”?", yet app/deep_links' confirm-link.yaml check for it waited its whole
    // window after each of the 3 links (7.1 s each, traced run 48432334005). The device says
    // so, and the check reads the screen once.
    let check = "- runFlow:\n    when:\n      visible: \"Open in .*\"\n    commands:\n      - tapOn: Open\n";
    let flow = format!("appId: com.app\n---\n- openLink: app://item/42\n{check}- assertVisible: Sign in\n");
    let mut d = app();
    d.platform = "ios";
    d.link_cannot_prompt = true;
    let took = timed(&mut d, &flow);
    assert!(took < Duration::from_millis(500), "the check waited: {took:?}");
    assert!(!d.log.iter().any(|l| l.starts_with("tap")), "{:?}", d.log);
    // A device that cannot say waits the window, as before.
    let mut d = app();
    d.platform = "ios";
    assert!(timed(&mut d, &flow) >= Duration::from_millis(900), "no proof, no shortcut");
    // A check for another text waits its window: only the prompt is ruled out.
    let mut d = app();
    d.platform = "ios";
    d.link_cannot_prompt = true;
    let other = "appId: com.app\n---\n- openLink: app://item/42\n- runFlow:\n    when:\n      visible: Cookies\n    commands:\n      - tapOn: Open\n";
    assert!(timed(&mut d, other) >= Duration::from_millis(900), "a popup of the app's own may still come");
    // A step between the link and the check ends the proof: that step may bring a prompt.
    let mut d = app();
    d.platform = "ios";
    d.link_cannot_prompt = true;
    let between = format!("appId: com.app\n---\n- openLink: app://item/42\n- tapOn: Sign in\n{check}");
    assert!(timed(&mut d, &between) >= Duration::from_millis(900), "the tap could have opened a link");
}

/// A deep link, then a `when:` check for a dialog that may come up over it (app/deep_links:
/// "Open in" when two apps take the link).
fn link_then(next: &str) -> (FakeDevice, virtuoso::runner::FlowResult) {
    let mut d = app();
    d.platform = "android";
    let r = run(&mut d, &format!("appId: com.app\n---\n- openLink: app://item/42\n{next}"));
    (d, r)
}

#[test]
fn on_android_a_link_with_a_when_visible_check_next_is_not_settled_first() {
    // The check watches the screen for its whole window anyway: the link's settle (300 ms of
    // quiet, 0.35-0.6 s a link on the emulator) only moved the window later.
    let (d, r) = link_then("- runFlow:\n    when:\n      visible: Open in\n    commands:\n      - tapOn: Open in\n- assertVisible: Sign in\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert!(d.log.iter().any(|l| l.starts_with("open app://item/42")), "{:?}", d.log);
    assert_eq!(d.settles, 0, "the link was settled: {:?}", d.quiets);
    // A runScript's `when: visible:` is the same check.
    let (d, r) = link_then("- runScript:\n    file: absent.js\n    when:\n      visible: Open in\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert_eq!(d.settles, 0, "the link was settled: {:?}", d.quiets);
}

#[test]
fn a_link_whose_next_runflow_starts_with_a_when_visible_goes_straight_to_the_check() {
    // speedrun's deep_links: each link is followed by `runFlow: _shared/confirm-link.yaml`,
    // whose first step is the `when: visible: "Open in .*"` check (#145 looked only at the next
    // step's own `when:`, so it never fired there). An inline runFlow is seen through the same way.
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("_shared")).unwrap();
    let confirm = "appId: com.app\n---\n- runFlow:\n    when:\n      visible: \"Open in .*\"\n    commands:\n      - tapOn: \"Open\"\n";
    std::fs::write(dir.path().join("_shared/confirm-link.yaml"), confirm).unwrap();
    // A file run from a file: its path is the inner file's own folder's.
    std::fs::write(dir.path().join("_shared/outer.yaml"), "appId: com.app\n---\n- runFlow: confirm-link.yaml\n").unwrap();
    for next in [
        "- runFlow: _shared/confirm-link.yaml\n",
        "- runFlow: _shared/outer.yaml\n",
        "- runFlow:\n    commands:\n      - runFlow:\n          when:\n            visible: Open in\n          commands:\n            - tapOn: Open in\n",
    ] {
        let mut d = app();
        d.platform = "android";
        let r = run_file(&mut d, dir.path(), &format!("appId: com.app\n---\n- openLink: app://item/42\n{next}- assertVisible: Sign in\n"));
        assert_eq!(r.status, FlowStatus::Passed, "{next}: {:?}", r.error);
        assert_eq!(d.settles, 0, "{next}: the link was settled: {:?}", d.quiets);
    }
}

#[test]
fn a_link_whose_next_runflow_starts_with_anything_else_is_still_settled() {
    // A file whose first step is no `when: visible:`, one that cannot be read, one named by a
    // variable (not expanded ahead of its step), or one with steps of its own to run first.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("plain.yaml"), "appId: com.app\n---\n- assertVisible: Sign in\n").unwrap();
    std::fs::write(dir.path().join("start.yaml"), "appId: com.app\nonFlowStart:\n  - assertVisible: Sign in\n---\n- runFlow:\n    when:\n      visible: Open in\n    commands:\n      - tapOn: Open in\n").unwrap();
    for next in [
        "- runFlow: plain.yaml\n",
        "- runFlow:\n    file: missing.yaml\n    optional: true\n",
        "- runFlow:\n    file: ${NAME}.yaml\n    env:\n      NAME: plain\n",
        "- runFlow: start.yaml\n",
        "- runFlow:\n    commands:\n      - assertVisible: Sign in\n",
        "- runFlow:\n    commands: []\n",
        // Nested past the look-ahead's depth (a file that runs itself would never end).
        "- runFlow:\n    commands:\n    - runFlow:\n        commands:\n        - runFlow:\n            commands:\n            - runFlow:\n                commands:\n                - runFlow:\n                    commands:\n                    - runFlow:\n                        when:\n                          visible: Open in\n                        commands:\n                        - tapOn: Open in\n",
    ] {
        let mut d = app();
        d.platform = "android";
        let _ = run_file(&mut d, dir.path(), &format!("appId: com.app\n---\n- openLink: app://item/42\n{next}"));
        assert_eq!(d.quiets.first(), Some(&Duration::from_millis(300)), "{next}: {:?}", d.quiets);
    }
}

#[test]
fn a_link_with_a_when_not_visible_check_next_is_still_settled() {
    // Right after the link the old screen still shows: "not visible" would hold at once.
    let (d, r) = link_then("- runFlow:\n    when:\n      notVisible: Open in\n    commands:\n      - assertVisible: Sign in\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert_eq!(d.quiets.first(), Some(&Duration::from_millis(300)), "{:?}", d.quiets);
}

#[test]
fn a_link_with_any_other_step_next_is_still_settled() {
    // A `when:` that also asks for a platform or a truth may be false at once, with the screen
    // not yet settled for the step after it.
    for next in [
        "- assertVisible: Sign in\n",
        "- tapOn: Sign in\n",
        "- runFlow:\n    when:\n      platform: android\n    commands:\n      - assertVisible: Sign in\n",
        "- runFlow:\n    when:\n      platform: ios\n      visible: Open in\n    commands:\n      - tapOn: Open in\n",
        "- runFlow:\n    when:\n      true: ${false}\n      visible: Open in\n    commands:\n      - tapOn: Open in\n",
    ] {
        let (d, r) = link_then(next);
        assert_eq!(r.status, FlowStatus::Passed, "{next}: {:?}", r.error);
        assert_eq!(d.quiets.first(), Some(&Duration::from_millis(300)), "{next}: {:?}", d.quiets);
    }
    // And a link that is the flow's last step.
    let (d, _) = link_then("");
    assert_eq!(d.quiets, [Duration::from_millis(300)]);
}

#[test]
fn on_ios_a_link_with_a_when_visible_check_next_is_still_settled() {
    // iOS sends the link and its settle in one request: nothing to skip there.
    let mut d = app();
    d.platform = "ios";
    let r = run(&mut d, "appId: com.app\n---\n- openLink: app://item/42\n- runFlow:\n    when:\n      visible: Open in\n    commands:\n      - tapOn: Open in\n");
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert_eq!(d.quiets, [Duration::from_millis(300)]);
}

#[test]
fn a_step_is_told_the_text_the_next_step_waits_to_see() {
    // A settle may end once the screen shows what the next step asserts, rather than waiting for
    // a still-loading screen to go quiet. Only a plain text, seen positively: a pattern, an
    // `assertNotVisible` or a tap leave the settle as it was.
    let mut d = FakeDevice::new();
    d.add_screen("settings", FakeScreen::new(vec![node("Network & internet", [0, 100, 1080, 200]), node("Internet", [0, 300, 1080, 400]), node("Pair new device", [0, 500, 1080, 600])]));
    d.show("settings");
    passes(&mut d, "- tapOn: Network & internet
- assertVisible: Internet
- tapOn: Internet
- extendedWaitUntil:
    visible: Pair new device
- assertVisible: Pair.*
- assertNotVisible: Gone
");
    let want: Vec<Option<String>> = vec![Some("Internet".into()), None, Some("Pair new device".into()), None, None, None];
    assert_eq!(d.expects, want);
}

#[test]
fn a_step_is_told_an_escaped_literal_the_next_step_waits_to_see() {
    // A text that escapes every regex metacharacter matches one string only, as a plain text
    // does: the settle before it may end on that string (speedrun's gestures asserts
    // `Last swipe: LEFT \(1\)` after each swipe). A real pattern (`\$.*`, `\d+`) still gets none.
    let mut d = FakeDevice::new();
    d.add_screen(
        "pad",
        FakeScreen::new(vec![
            node("Pad", [0, 0, 1080, 100]),
            node("Last swipe: LEFT (1)", [0, 100, 1080, 200]),
            node("Total $5.00", [0, 200, 1080, 300]),
            node("42", [0, 300, 1080, 400]),
            node(r"C:\temp", [0, 400, 1080, 500]),
        ]),
    );
    d.show("pad");
    passes(
        &mut d,
        r#"- tapOn: Pad
- assertVisible: 'Last swipe: LEFT \(1\)'
- tapOn: Pad
- assertVisible: 'Total \$.*'
- tapOn: Pad
- assertVisible: '\d+'
- tapOn: Pad
- assertVisible: 'C:\\temp'
"#,
    );
    let want: Vec<Option<String>> =
        vec![Some("Last swipe: LEFT (1)".into()), None, None, None, None, None, Some(r"C:\temp".into()), None];
    assert_eq!(d.expects, want);
}

#[test]
fn a_step_is_told_no_text_when_the_next_lookup_asks_for_more_than_a_text() {
    // A lookup with more than its text (here, enabled) may not match the first element that
    // shows the text, so the settle before it gets no text to end on.
    let mut d = FakeDevice::new();
    d.add_screen("pad", FakeScreen::new(vec![node("Pad", [0, 0, 1080, 100]), node("Done", [0, 100, 1080, 200])]));
    d.show("pad");
    passes(
        &mut d,
        r#"- tapOn: Pad
- assertVisible:
    text: Done
    enabled: true
"#,
    );
    assert_eq!(d.expects, vec![None::<String>, None]);
}

#[test]
fn a_step_is_told_the_id_the_next_step_waits_to_see() {
    // Every speedrun app flow's guest tap waits for `id: tab-home` next: on iOS its settle took
    // ~2.35 s, almost all of it waiting for the home screen to stop changing, with tab-home long
    // there. The settle may end once an element with the id shows; the step's own lookup still
    // checks the rest (its text, its state). An id that is a pattern or a variable tells nothing,
    // and nor does a tap or an `assertNotVisible`.
    let mut d = FakeDevice::new();
    d.add_screen(
        "home",
        FakeScreen::new(vec![
            node("Guest", [0, 100, 1080, 200]).id("guest"),
            node("Home", [0, 300, 540, 400]).id("tab-home"),
            node("Alex", [0, 500, 1080, 600]).id("profile-name"),
            node("Total (3)", [0, 700, 1080, 800]).id("cart(3)"),
        ]),
    );
    d.show("home");
    passes(
        &mut d,
        r#"- tapOn:
    id: guest
- extendedWaitUntil:
    visible:
      id: tab-home
    timeout: 10000
- tapOn:
    id: guest
- assertVisible:
    id: profile-name
    text: Alex
- assertVisible:
    id: profile-.*
- assertVisible:
    id: profile-name
    enabled: true
- assertVisible:
    id: 'cart\(3\)'
- assertNotVisible:
    id: gone
- tapOn:
    id: guest
"#,
    );
    let want: Vec<Option<String>> = vec![
        Some("tab-home".into()),
        None,
        Some("profile-name".into()),
        None,
        Some("profile-name".into()),
        Some("cart(3)".into()),
        None,
        None,
        None,
    ];
    assert_eq!(d.expected_ids, want);
    // The text hint is as it was: only for a plain text.
    assert!(d.expects.iter().all(Option::is_none), "{:?}", d.expects);
}

#[test]
fn an_ios_tap_on_the_field_that_has_the_keyboard_waits_less_for_quiet_too() {
    // As on Android: it moves only the caret (Tester Army's onboarding taps its focused fields
    // three times, 0.2 s each of waiting for a change that never comes).
    use virtuoso::screen::{CLICKABLE, EDITABLE, ENABLED, FOCUSED, KEYBOARD, VISIBLE};
    let mut d = FakeDevice::new();
    d.platform = "ios";
    d.add_screen(
        "typing",
        FakeScreen::new(vec![
            node("Email", [0, 100, 1080, 200]).flags(VISIBLE | ENABLED | CLICKABLE | EDITABLE | FOCUSED),
            node("Phone", [0, 300, 1080, 400]).flags(VISIBLE | ENABLED | CLICKABLE | EDITABLE),
            node("", [914, 1963, 1075, 2118]).desc("Delete").flags(VISIBLE | ENABLED | CLICKABLE | KEYBOARD),
        ]),
    );
    d.show("typing");
    passes(&mut d, "- tapOn: Email
- tapOn: Phone
");
    assert_eq!(d.quiets, [Duration::from_millis(100), Duration::from_millis(300)]);
}

/// Home's tree has "Sign in" only; `drawn` is the text recognition finds in its pixels.
fn drawn_app(drawn: &[(&str, [i32; 4])]) -> FakeDevice {
    let mut d = app();
    d.drawn = Some(drawn.iter().map(|(t, b)| line(t, *b)).collect());
    d
}

fn line(text: &str, b: [i32; 4]) -> virtuoso::recognize::Line {
    virtuoso::recognize::Line { text: text.into(), bounds: virtuoso::screen::Rect { left: b[0], top: b[1], right: b[2], bottom: b[3] } }
}

#[test]
fn a_text_drawn_only_in_pixels_is_tapped_at_its_centre_once_the_tree_lookup_has_timed_out() {
    let mut d = drawn_app(&[("Coupon", [100, 200, 300, 240])]);
    let start = std::time::Instant::now();
    passes(&mut d, "- tapOn: Coupon\n");
    assert!(start.elapsed() >= opts().lookup_timeout, "the tree had the step's whole wait first");
    assert_eq!(d.log, ["recognize", "tap 200,220"], "one recognition, then a tap at the text's centre");
}

#[test]
fn a_text_the_tree_has_is_never_looked_for_in_the_pixels() {
    // Drawn elsewhere too: the tree's element is the one tapped, with no recognition.
    let mut d = drawn_app(&[("Sign in", [0, 1000, 100, 1040])]);
    passes(&mut d, "- tapOn: Sign in\n- assertVisible: Welcome\n");
    assert_eq!(d.log, ["tap 200,130"]);
}

#[test]
fn recognised_text_matches_with_the_selectors_own_rules() {
    let mut d = drawn_app(&[("Sequence Complete", [100, 900, 500, 960])]);
    passes(&mut d, "- assertVisible: sequence complete\n- assertVisible: \"Sequence (Done|Complete)\"\n");
    let err = fails(&mut d, "- assertVisible: Sequence\n");
    assert!(err.contains("Element not found: \"Sequence\""), "a part of a line is not the whole text: {err}");
    assert!(err.contains("recognised on screen: \"Sequence Complete\""), "{err}");
}

#[test]
fn a_part_of_a_merged_label_is_tapped_where_it_is_drawn_inside_that_element() {
    // As the flattened login: the tree has the form as one element; "SIGN IN" is drawn in it,
    // and once more above it.
    let mut d = FakeDevice::new();
    d.add_screen("form", FakeScreen::new(vec![node("Use tester, Email, Password, SIGN IN", [0, 400, 1080, 1400])]));
    d.show("form");
    d.drawn = Some(vec![line("SIGN IN", [100, 100, 300, 140]), line("SIGN IN", [400, 1200, 600, 1260])]);
    passes(&mut d, "- tapOn: SIGN IN\n");
    assert_eq!(d.log, ["recognize", "tap 500,1230"]);
}

/// `cmds` run with a lookup's wait of `wait`: long enough for a merged label to hold still
/// (the runner's MERGED_QUIET) well before its end.
fn run_waiting(d: &mut FakeDevice, cmds: &str, wait: Duration) -> virtuoso::runner::FlowResult {
    let flow = parse_flow(&format!("appId: com.app\n---\n{cmds}"), None).unwrap();
    Runner::new(d, RunOptions { lookup_timeout: wait, ..opts() }).run_flow(&flow)
}

#[test]
fn a_part_of_a_merged_label_is_recognised_once_it_holds_still_not_after_the_whole_wait() {
    // The tree shows "SIGN IN" as a whole part of the form's one label, and holds still: the
    // text is drawn and merged, not still loading, so the pixels are read well before the wait
    // ends. In the flattened login each such step waited the whole 17 s first.
    let mut d = FakeDevice::new();
    d.add_screen("form", FakeScreen::new(vec![node("Use tester, Email, Password, SIGN IN", [0, 400, 1080, 1400])]));
    d.show("form");
    d.drawn = Some(vec![line("SIGN IN", [400, 1200, 600, 1260])]);
    let wait = Duration::from_secs(3);
    let start = std::time::Instant::now();
    let r = run_waiting(&mut d, "- tapOn: SIGN IN\n", wait);
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert!(start.elapsed() < wait / 2, "recognised early: {:?}", start.elapsed());
    assert_eq!(d.log, ["recognize", "tap 500,1230"]);
}

#[test]
fn a_merged_part_the_pixels_do_not_show_yet_is_waited_for_and_looked_for_again_at_the_end() {
    // Merged in the tree but not recognised (drawn later, or Vision misses it): the early look
    // does not end the wait; the tree has its whole wait, and the pixels one more look at its end.
    let mut d = FakeDevice::new();
    d.add_screen("form", FakeScreen::new(vec![node("Use tester, Email, Password, SIGN IN", [0, 400, 1080, 1400])]));
    d.show("form");
    d.drawn = Some(vec![line("Email", [400, 600, 600, 660])]);
    let wait = Duration::from_secs(1);
    let start = std::time::Instant::now();
    let r = run_waiting(&mut d, "- tapOn: SIGN IN\n", wait);
    assert_eq!(r.status, FlowStatus::Failed);
    let err = r.error.unwrap();
    assert!(start.elapsed() >= wait, "{:?}", start.elapsed());
    assert!(err.contains("recognised on screen: \"Email\""), "{err}");
    assert_eq!(d.log, ["recognize", "recognize"], "once early, once at the end");
}

#[test]
fn a_merged_label_the_tree_splits_a_moment_later_costs_no_recognition() {
    // iOS 26's Settings as it starts: a read shows "General" only inside a merged label, and
    // the next reads show it as a row of its own. The early look in the pixels waits for the
    // merged label to hold still, so the tree finds it first and no recognition is paid for
    // (each costs a screenshot and a Vision pass, ~0.5 s on CI).
    let mut d = FakeDevice::new();
    d.add_screen("starting", FakeScreen::new(vec![node("General, Accessibility, Camera", [0, 400, 1080, 1400])]));
    d.add_screen("rows", FakeScreen::new(vec![node("General", [0, 400, 1080, 500]), node("Accessibility", [0, 500, 1080, 600])]));
    d.show("starting");
    d.show_after_reads("rows", 3);
    d.drawn = Some(vec![line("General", [40, 420, 300, 480])]);
    passes(&mut d, "- assertVisible: General\n");
    assert!(d.log.is_empty(), "the tree found it; no recognition: {:?}", d.log);
}

#[test]
fn a_merged_label_that_keeps_changing_is_looked_for_in_the_pixels_only_at_the_end_of_the_wait() {
    // The tree never holds still with the text merged: no early look, the tree has its whole
    // wait, then the pixels their one look as before.
    let mut d = FakeDevice::new();
    d.add_screen("a", FakeScreen::new(vec![node("Use tester, Email, Password, SIGN IN", [0, 400, 1080, 1400])]));
    d.add_screen("b", FakeScreen::new(vec![node("Use tester, Email, Password, SIGN IN", [0, 401, 1080, 1401])]));
    d.flicker("a", "b");
    d.drawn = Some(vec![line("SIGN IN", [400, 1200, 600, 1260])]);
    let start = std::time::Instant::now();
    passes(&mut d, "- assertVisible: SIGN IN\n");
    assert!(start.elapsed() >= opts().lookup_timeout, "not before the wait's end: {:?}", start.elapsed());
    assert_eq!(d.log, ["recognize"], "one look, at the end");
}

/// tam/broken_accessibility's code screen, 200x400 points: one element for the whole form, its
/// label "Enter the code 7291 and press the arrow, →". Vision reads the words, never the arrow;
/// the device renders the arrow as `arrow(20, 2)`. With `drawn_at`, the screenshot (1x) has that
/// arrow white on a green button centred there.
fn code_screen(drawn_at: Option<(usize, usize)>) -> FakeDevice {
    use virtuoso::testing::{arrow, draw_glyph, fill_rect, filled};
    let mut d = FakeDevice::new();
    (d.width, d.height) = (200, 400);
    d.add_screen("code", FakeScreen::new(vec![node("Enter the code 7291 and press the arrow, →", [0, 100, 200, 300])]));
    d.show("code");
    d.drawn = Some(vec![line("Enter the code 7291 and press the arrow", [10, 110, 190, 130])]);
    let a = arrow(20, 2);
    let mut img = filled(200, 400, [255, 255, 255]);
    fill_rect(&mut img, virtuoso::screen::Rect { left: 10, top: 118, right: 190, bottom: 126 }, [30, 30, 30]);
    fill_rect(&mut img, virtuoso::screen::Rect { left: 120, top: 170, right: 176, bottom: 226 }, [42, 157, 42]);
    if let Some((x, y)) = drawn_at {
        draw_glyph(&mut img, &a, x - a.width / 2, y - a.height / 2, 1, [255, 255, 255]);
    }
    d.shot = Some(virtuoso::image_util::encode(&img));
    d.glyphs = Some(vec![arrow(14, 1), a, arrow(26, 2)]);
    d
}

#[test]
fn a_lone_symbol_vision_cannot_read_is_tapped_where_its_rendering_is_drawn() {
    // The arrow's renderings, one screenshot, and a tap where the arrow is drawn: early, once the
    // merged label has held still. No Vision pass: it returns no line for a lone arrow.
    let mut d = code_screen(Some((148, 198)));
    let wait = Duration::from_secs(3);
    let start = std::time::Instant::now();
    let r = run_waiting(&mut d, "- tapOn: →\n", wait);
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert!(start.elapsed() < wait / 2, "found early: {:?}", start.elapsed());
    assert_eq!(d.log[..2], ["glyph →", "screenshot"]);
    let tap: Vec<i32> = d.log[2].strip_prefix("tap ").expect("a tap").split(',').map(|n| n.parse().unwrap()).collect();
    assert!((tap[0] - 148).abs() <= 1 && (tap[1] - 198).abs() <= 1, "tapped at {tap:?}");
    assert_eq!(d.log.len(), 3, "{:?}", d.log);
}

#[test]
fn a_symbol_is_rendered_once_a_run() {
    let mut d = code_screen(Some((148, 198)));
    let r = run_waiting(&mut d, "- tapOn: →\n- tapOn: →\n", Duration::from_secs(3));
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert_eq!(d.log.iter().filter(|l| l.starts_with("glyph")).count(), 1, "{:?}", d.log);
    assert_eq!(d.log.iter().filter(|l| *l == "screenshot").count(), 2, "{:?}", d.log);
}

#[test]
fn a_lone_symbol_its_rendering_does_not_find_is_still_looked_for_in_the_recognised_text() {
    // Not where a rendering finds it, but a line Vision reads: tapped there, as before.
    let mut d = code_screen(None);
    d.drawn = Some(vec![line("→", [140, 190, 156, 206])]);
    passes(&mut d, "- tapOn: →\n");
    assert_eq!(d.log.last().map(String::as_str), Some("tap 148,198"), "{:?}", d.log);
    assert!(d.log.contains(&"recognize".to_string()), "{:?}", d.log);
}

#[test]
fn a_lone_symbol_is_not_looked_for_in_the_pixels_with_recognition_off() {
    let mut d = code_screen(Some((148, 198)));
    let flow = parse_flow("appId: com.app\n---\n- tapOn: →\n", None).unwrap();
    let r = Runner::new(&mut d, RunOptions { text_recognition: false, ..opts() }).run_flow(&flow);
    assert_eq!(r.status, FlowStatus::Failed);
    assert!(d.log.is_empty(), "{:?}", d.log);
}

#[test]
fn a_lone_symbol_not_drawn_fails_the_step_as_before() {
    let mut d = code_screen(None);
    let r = run_waiting(&mut d, "- tapOn: →\n", Duration::from_secs(1));
    assert_eq!(r.status, FlowStatus::Failed);
    let err = r.error.unwrap();
    assert!(err.contains("Element not found: \"→\""), "{err}");
    assert!(err.contains("recognised on screen: \"Enter the code 7291 and press the arrow\""), "{err}");
    // Rendered once; each look a screenshot for the renderings, then Vision's.
    assert_eq!(d.log, ["glyph →", "screenshot", "recognize", "screenshot", "recognize"], "once early, once at the end");
}

#[test]
fn a_device_that_cannot_render_a_symbol_takes_no_screenshot_for_it() {
    let mut d = code_screen(Some((148, 198)));
    d.glyphs = None;
    fails(&mut d, "- tapOn: →\n");
    assert_eq!(d.log, ["recognize", "recognize"]);
}

#[test]
fn a_word_vision_cannot_read_is_never_looked_for_as_a_symbol() {
    let mut d = code_screen(Some((148, 198)));
    d.add_screen("code", FakeScreen::new(vec![node("Enter the code 7291 and press the arrow, Go", [0, 100, 200, 300])]));
    fails(&mut d, "- tapOn: Go\n");
    assert_eq!(d.log, ["recognize", "recognize"]);
}

#[test]
fn a_recognised_text_can_be_copied() {
    let mut d = drawn_app(&[("TA-BENCH-50", [100, 200, 300, 240])]);
    passes(&mut d, "- copyTextFrom: \"TA-BENCH-[0-9]+\"\n- inputText: ${maestro.copiedText}\n");
    assert_eq!(d.log, ["recognize", "text TA-BENCH-50"]);
}

#[test]
fn an_absence_check_looks_only_in_the_tree_never_in_the_pixels() {
    // The tree has no "pad: none" but the screen draws it: an absence check agrees it is gone,
    // as Maestro's (which reads the tree alone) does, with no recognition. Recognition is for
    // positive lookups only; on a negative check it cost each assertNotVisible a screenshot.
    let mut d = drawn_app(&[("pad: none", [100, 200, 300, 240])]);
    passes(&mut d, "- assertNotVisible: \"pad: none\"\n- extendedWaitUntil:\n    notVisible: \"pad: none\"\n    timeout: 200\n- runFlow:\n    when:\n      notVisible: \"pad: none\"\n    commands:\n      - back\n");
    assert_eq!(d.log, ["key Back"], "no recognition for any absence check");
}

#[test]
fn an_element_still_in_the_tree_fails_assert_not_visible_without_a_recognition() {
    let mut d = drawn_app(&[]);
    let err = fails(&mut d, "- assertNotVisible: Sign in\n");
    assert!(err.contains("\"Sign in\" is still visible"), "{err}");
    assert!(d.log.is_empty(), "{:?}", d.log);
}

#[test]
fn a_condition_looks_only_in_the_tree() {
    // A `when:` waits for popups that mostly never show: no recognition for each.
    let mut d = drawn_app(&[("Allow", [100, 200, 300, 240])]);
    passes(&mut d, "- runFlow:\n    when:\n      visible: Allow\n    commands:\n      - tapOn: Sign in\n- runFlow:\n    when:\n      notVisible: Allow\n    commands:\n      - back\n");
    assert_eq!(d.log, ["key Back"]);
}

#[test]
fn a_selector_recognition_cannot_see_fails_as_before() {
    let mut d = drawn_app(&[("Coupon", [100, 200, 300, 240])]);
    let err = fails(&mut d, "- tapOn:\n    id: coupon\n");
    assert!(!err.contains("recognised"), "{err}");
    fails(&mut d, "- tapOn:\n    text: Coupon\n    enabled: true\n");
    fails(&mut d, "- tapOn:\n    text: Coupon\n    below: Sign in\n");
    assert!(d.log.is_empty(), "{:?}", d.log);
}

#[test]
fn text_recognition_turned_off_leaves_lookups_to_the_tree() {
    let mut d = drawn_app(&[("Coupon", [100, 200, 300, 240])]);
    let off = || RunOptions { text_recognition: false, ..opts() };
    let r = Runner::new(&mut d, off()).run_flow(&parse_flow("appId: com.app\n---\n- tapOn: Coupon\n", None).unwrap());
    assert_eq!(r.status, FlowStatus::Failed);
    let r = Runner::new(&mut d, off()).run_flow(&parse_flow("appId: com.app\n---\n- assertNotVisible: Coupon\n", None).unwrap());
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert!(d.log.is_empty(), "{:?}", d.log);
}

#[test]
fn a_device_that_cannot_recognise_text_fails_the_lookup_as_before() {
    let mut d = app();
    let err = fails(&mut d, "- tapOn: Coupon\n");
    assert!(err.contains("Element not found: \"Coupon\"") && !err.contains("recognised"), "{err}");
    passes(&mut d, "- assertNotVisible: Coupon\n");
}

#[test]
fn after_a_wheel_step_went_past_rows_the_steps_go_as_far_as_the_longest_that_landed() {
    // On the Pixel 7 emulator a scroll stepped 645, 824 and 860 px, went back once, and then
    // took 337 steps of the box alone (440 px): the steps go as far as 824 px, the longest that
    // landed with rows in common.
    use virtuoso::runner::WheelSteps;
    let mut w = WheelSteps::default();
    assert_eq!(w.step(860, 440), 860, "nothing went past yet: the box and the rows kept");
    w.landed(645);
    w.landed(824);
    w.went_past(860, 440);
    assert_eq!(w.step(860, 440), 824);
    assert_eq!(w.step(700, 440), 700, "a shorter full step is taken as it is");
    // Straight after, before any step landed, a step that long went past rows too: two in a row,
    // the box alone from then on.
    w.went_past(824, 440);
    assert_eq!(w.step(860, 440), 440);
}

#[test]
fn a_capped_wheel_step_that_went_past_rows_after_others_landed_halves_toward_the_box() {
    // The emulator's list kept 60 rows at one landing and 62 at the next: 824 px landed 11 times,
    // then went past rows once, and the box alone (440 px) took the other 318 steps. Halfway
    // between instead; the box alone only after two in a row.
    use virtuoso::runner::WheelSteps;
    let mut w = WheelSteps::default();
    w.landed(824);
    w.went_past(860, 440);
    for _ in 0..11 {
        w.landed(824);
    }
    w.went_past(824, 440);
    assert_eq!(w.step(860, 440), 632);
    w.landed(632);
    w.went_past(632, 440);
    assert_eq!(w.step(860, 440), 536, "after a landing, halfway again");
    w.went_past(536, 440);
    assert_eq!(w.step(860, 440), 440, "two in a row: the box alone");
}

/// A browser on a 1080 x 1300 screen whose wheel steps go as far as asked (`reach`: each a finger
/// drag that far at most), over a 500 px box (y 400..900, middle 650) of 40 px rows from its top
/// to `rows_end`, which the page keeps below the box: a step of the box and the rows below it,
/// less the tallest row and 4 px; never less than the box alone (456 px). It scrolls to "past",
/// rows none of which it had. The swipes of a scroll to a row it never finds.
fn wheel_swipes(reach: Option<i32>, rows_end: i32) -> Vec<String> {
    use virtuoso::screen::{ENABLED, SCROLLABLE, VISIBLE};
    let mut d = FakeDevice::new();
    d.platform = "web";
    d.height = 1300;
    d.any_distance = true;
    d.drag_reach = reach;
    let rows = |name: &str| {
        let mut nodes = vec![node("", [0, 400, 1080, 900]).flags(VISIBLE | ENABLED | SCROLLABLE)];
        nodes.extend((0..(rows_end - 400) / 40).map(|i| node(&format!("{name} {i}"), [0, 400 + i * 40, 1080, 440 + i * 40]).depth(2)));
        nodes
    };
    d.add_screen("table", FakeScreen::new(rows("Row")).scrolls_to("past"));
    d.add_screen("past", FakeScreen::new(rows("Past")));
    d.show("table");
    let r = run(&mut d, "appId: a
---
- scrollUntilVisible:
    element: Nowhere
    timeout: 50
");
    assert_eq!(r.status, FlowStatus::Failed);
    d.log.iter().filter(|l| l.starts_with("swipe")).take(2).cloned().collect()
}

#[test]
fn a_device_that_drags_its_wheel_steps_takes_each_in_whole_drags_when_the_step_allows_it() {
    // Chrome on a phone drags a wheel step from the box's middle, each drag as far as the room to
    // the screen's edge: 956 px at 400 a drag is two whole drags and a part. 800 px is two, and
    // still more than the box alone, so no row goes by unseen.
    let swipes = wheel_swipes(Some(400), 1400);
    assert_eq!(swipes[0], "swipe 540,650 -> 540,-150 50ms cancel");
}

#[test]
fn a_wheel_step_shortened_to_whole_drags_is_the_step_a_scroll_goes_back_half_of() {
    // The step taken (800 px, not 956) is the one a landing with no row in common goes back
    // half of, and the one later steps are measured against.
    let swipes = wheel_swipes(Some(400), 1400);
    assert_eq!(swipes[1], "swipe 540,650 -> 540,1050 50ms cancel");
}

#[test]
fn a_wheel_step_is_never_shortened_to_whole_drags_below_the_box_alone() {
    // 476 px at 300 a drag: one whole drag (300 px) is less than the box alone (456 px), and a
    // step that short could go past a row: the step stays as it is.
    let swipes = wheel_swipes(Some(300), 920);
    assert_eq!(swipes[0], "swipe 540,650 -> 540,174 50ms cancel");
}

#[test]
fn a_device_without_a_drag_reach_keeps_its_wheel_steps_as_they_are() {
    let swipes = wheel_swipes(None, 1400);
    assert_eq!(swipes[0], "swipe 540,650 -> 540,-306 50ms cancel");
    assert_eq!(swipes[1], "swipe 540,650 -> 540,1128 50ms cancel");
}

#[test]
fn a_wheel_step_within_one_drag_is_taken_as_it_is() {
    let swipes = wheel_swipes(Some(1000), 1400);
    assert_eq!(swipes[0], "swipe 540,650 -> 540,-306 50ms cancel");
}

#[test]
fn a_wheel_step_already_in_whole_drags_is_taken_as_it_is() {
    // 956 px at 478 a drag: two whole drags, none of them a part.
    let swipes = wheel_swipes(Some(478), 1400);
    assert_eq!(swipes[0], "swipe 540,650 -> 540,-306 50ms cancel");
}

#[test]
fn a_device_whose_drag_has_no_room_keeps_its_wheel_steps_as_they_are() {
    let swipes = wheel_swipes(Some(0), 1400);
    assert_eq!(swipes[0], "swipe 540,650 -> 540,-306 50ms cancel");
}

#[test]
fn a_first_wheel_step_that_went_past_rows_leaves_the_box_alone() {
    use virtuoso::runner::WheelSteps;
    let mut w = WheelSteps::default();
    w.went_past(860, 440);
    assert_eq!(w.step(860, 440), 440, "no step landed: the box alone");
}

#[test]
fn a_swipe_from_an_element_is_traced_with_its_frame_points_and_screen() {
    // tam/control_inventory: a RIGHT swipe from the swipe pad left the example list on screen
    // in every iOS run, and nothing said where the touch started or ended. The trace names the
    // element's frame, the start and end points, the screen and the length.
    use virtuoso::screen::Rect;
    let pad = Rect { left: 16, top: 700, right: 386, bottom: 780 };
    let screen = Rect { left: 0, top: 0, right: 402, bottom: 874 };
    let line = virtuoso::runner::swipe_trace("RIGHT", Some(&pad), &screen, (201, 740), (402, 740), 400);
    assert_eq!(line, "swipe RIGHT from [16,700][386,780] (201,740) -> (402,740) on 402x874, 400 ms (ends on the right edge)");
    let line = virtuoso::runner::swipe_trace("UP", None, &screen, (201, 437), (201, 87), 400);
    assert_eq!(line, "swipe UP (201,437) -> (201,87) on 402x874, 400 ms");
    let ends = |to| virtuoso::runner::swipe_trace("x", Some(&pad), &screen, (201, 740), to, 400);
    assert!(ends((0, 740)).ends_with("(ends on the left edge)"));
    assert!(ends((201, 0)).ends_with("(ends on the top edge)"));
    assert!(ends((201, 874)).ends_with("(ends on the bottom edge)"));
}

/// How long a check for an absent popup takes when `between` runs after a first check that
/// used up the whole condition timeout (300 ms), and the flow's result.
fn the_check_after(between: &str) -> (FlowStatus, std::time::Duration) {
    let mut d = app();
    let flow = parse_flow(
        &format!("appId: a\n---\n- runFlow:\n    when:\n      visible: Cookies\n    commands:\n      - back\n{between}- runFlow:\n    when:\n      visible: Promo\n    commands:\n      - back\n"),
        None,
    )
    .unwrap();
    let r = Runner::new(&mut d, with_condition_timeout(300)).run_flow(&flow);
    // The last top-level step is the second check.
    (r.status, r.steps.iter().rev().find(|s| s.depth == 1).unwrap().duration)
}

#[test]
fn a_command_skipped_by_its_when_does_not_restart_the_window() {
    // Maestro (Orchestra.kt, executeCommand) sets timeMsOfLastInteraction only when a command's
    // handler returns; a skipped command throws CommandSkipped first.
    let (status, took) = the_check_after("- runScript:\n    file: never.js\n    when:\n      true: ${false}\n");
    assert_eq!(status, FlowStatus::Passed);
    assert!(took < std::time::Duration::from_millis(150), "the check took {took:?}");
}

#[test]
fn an_optional_command_that_fails_does_not_restart_the_window() {
    // A failed command throws before Maestro sets timeMsOfLastInteraction, optional or not.
    let (status, took) = the_check_after("- tapOn:\n    text: Missing\n    optional: true\n");
    assert_eq!(status, FlowStatus::Passed);
    assert!(took < std::time::Duration::from_millis(150), "the check took {took:?}");
}

#[test]
fn a_mutating_command_that_completes_restarts_the_window() {
    let (status, took) = the_check_after("- back\n");
    assert_eq!(status, FlowStatus::Passed);
    assert!(took >= std::time::Duration::from_millis(250), "only {took:?}");
}

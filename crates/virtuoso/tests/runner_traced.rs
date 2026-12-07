//! Running flows with VIRTUOSO_IOS_TRACE on. A test binary of its own: the trace switch is read
//! once per process, so it's set here before anything reads it.

use virtuoso::flow::parse_flow;
use virtuoso::runner::{FlowStatus, RunOptions, Runner};
use virtuoso::testing::{node, FakeDevice, FakeScreen};

#[test]
fn a_traced_swipe_from_an_element_moves_as_an_untraced_one_does() {
    // The swipe trace only prints: with it on, a swipe in a direction from an element still
    // starts at the element's center and goes the same way (swipe_from_an_element_starts_at_its_center).
    std::env::set_var("VIRTUOSO_IOS_TRACE", "1");
    let mut d = FakeDevice::new();
    d.add_screen("home", FakeScreen::new(vec![node("Sign in", [100, 100, 300, 160])]));
    d.show("home");
    let flow = parse_flow("appId: com.app\n---\n- swipe:\n    from: Sign in\n    direction: RIGHT\n- swipe:\n    direction: UP\n", None).unwrap();
    let r = Runner::new(&mut d, RunOptions::default()).run_flow(&flow);
    assert_eq!(r.status, FlowStatus::Passed, "{:?}", r.error);
    assert_eq!(d.log, vec!["swipe 200,130 -> 1080,130 400ms fling", "swipe 540,1200 -> 540,240 400ms fling"]);
}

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

#[test]
fn a_traced_glyph_look_finds_what_an_untraced_one_does() {
    // The glyph trace (each part's time) only prints: the arrow is still tapped where it is
    // drawn, and a symbol not drawn still fails the step.
    use virtuoso::testing::{arrow, draw_glyph, fill_rect, filled};
    std::env::set_var("VIRTUOSO_IOS_TRACE", "1");
    for drawn in [true, false] {
        let mut d = FakeDevice::new();
        (d.width, d.height) = (200, 400);
        d.add_screen("code", FakeScreen::new(vec![node("Enter the code 7291 and press the arrow, →", [0, 100, 200, 300])]));
        d.show("code");
        d.drawn = Some(vec![]);
        let a = arrow(20, 2);
        let mut img = filled(200, 400, [255, 255, 255]);
        fill_rect(&mut img, virtuoso::screen::Rect { left: 120, top: 170, right: 176, bottom: 226 }, [42, 157, 42]);
        if drawn {
            draw_glyph(&mut img, &a, 148 - a.width / 2, 198 - a.height / 2, 1, [255, 255, 255]);
        }
        d.shot = Some(virtuoso::image_util::encode(&img));
        d.glyphs = Some(vec![a]);
        let flow = parse_flow("appId: com.app\n---\n- tapOn: →\n", None).unwrap();
        let opts = RunOptions { lookup_timeout: std::time::Duration::from_millis(300), ..RunOptions::default() };
        let r = Runner::new(&mut d, opts).run_flow(&flow);
        let want = if drawn { FlowStatus::Passed } else { FlowStatus::Failed };
        assert_eq!(r.status, want, "{:?}", r.error);
        assert_eq!(d.log.iter().any(|l| l.starts_with("tap ")), drawn, "{:?}", d.log);
    }
}

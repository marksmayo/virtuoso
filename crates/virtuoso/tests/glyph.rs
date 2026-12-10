//! A lone symbol merged into a container's label, found in the pixels by its rendering: the
//! tam/broken_accessibility arrow.

use serde_json::json;
use virtuoso::flow::Selector;
use virtuoso::glyph::{locate, locate_counted, parse, target, Gray, PAD, SIZES};
use virtuoso::image_util::Rgba;
use virtuoso::screen::{Element, Rect, ScreenTree, ENABLED, VISIBLE};
use virtuoso::testing::{arrow, draw_glyph, fill_rect, filled};

fn text(t: &str) -> Selector {
    Selector { text: Some(t.into()), ..Default::default() }
}

fn r(l: i32, t: i32, rt: i32, b: i32) -> Rect {
    Rect { left: l, top: t, right: rt, bottom: b }
}

/// A 200x400 point screen of these labelled elements.
fn tree(labels: &[(&str, Rect)]) -> ScreenTree {
    let root = Element { bounds: r(0, 0, 200, 400), flags: VISIBLE | ENABLED, ..Default::default() };
    let els = std::iter::once(root).chain(labels.iter().map(|(t, b)| Element { depth: 1, text: t.to_string(), bounds: *b, flags: VISIBLE | ENABLED, ..Default::default() }));
    ScreenTree::new(els.collect(), 200, 400)
}

const LABEL: &str = "Enter the code 7291 and press the arrow, →";
const FORM: Rect = Rect { left: 0, top: 100, right: 200, bottom: 300 };
const GREEN: [u8; 3] = [42, 157, 42];
const WHITE: [u8; 3] = [255, 255, 255];
const BLACK: [u8; 3] = [0, 0, 0];

/// The arrow's renderings at a few sizes, in points.
fn renderings() -> Vec<Gray> {
    vec![arrow(10, 1), arrow(14, 1), arrow(20, 2), arrow(26, 2), arrow(32, 3)]
}

/// The code screen at 2x (400x800 pixels), as tam/broken_accessibility draws it: words, the
/// code field's border, and a green button at points [120,170][176,226], with no arrow on it yet.
fn code_screen() -> Rgba {
    let mut img = filled(400, 800, WHITE);
    let px = |r: Rect| Rect { left: r.left * 2, top: r.top * 2, right: r.right * 2, bottom: r.bottom * 2 };
    // "Enter the code 7291 and press the arrow": a word a bar.
    for (l, rt) in [(20, 60), (66, 100), (106, 150), (156, 180)] {
        fill_rect(&mut img, px(r(l, 120, rt, 128)), [30, 30, 30]);
    }
    // The code field's border, one point wide.
    for side in [r(20, 180, 90, 181), r(20, 219, 90, 220), r(20, 180, 21, 220), r(89, 180, 90, 220)] {
        fill_rect(&mut img, px(side), [204, 204, 204]);
    }
    fill_rect(&mut img, px(r(120, 170, 176, 226)), GREEN);
    img
}

/// A white arrow about 20 points long drawn at the screen's 2x (strokes 1.5 points thick: not
/// one of the renderings exactly), centred on point (`cx`, `cy`).
fn white_arrow(img: &mut Rgba, cx: usize, cy: usize, rgb: [u8; 3]) {
    let a = arrow(40, 3);
    draw_glyph(img, &a, cx * 2 - a.width / 2, cy * 2 - a.height / 2, 1, rgb);
}

fn centre(b: Rect) -> (i32, i32) {
    b.center()
}

#[test]
fn a_lone_symbol_merged_into_a_label_is_found_where_it_is_drawn() {
    let screen = tree(&[("Title", r(0, 40, 200, 100)), (LABEL, FORM)]);
    let mut img = code_screen();
    white_arrow(&mut img, 148, 198, WHITE);
    // The same arrow outside the form, dark on white: never looked at.
    white_arrow(&mut img, 60, 350, BLACK);
    assert_eq!(target(&screen, &text("→")), Some((2, "→".to_string())));
    let found = locate(&img, &screen, 2, &renderings()).expect("the arrow on the button");
    let (x, y) = centre(found);
    assert!((x - 148).abs() <= 1 && (y - 198).abs() <= 1, "found at {found}, its centre ({x},{y})");
    assert!(r(120, 170, 176, 226).contains(x, y));
}

#[test]
fn a_dark_symbol_on_white_is_found_too() {
    let screen = tree(&[(LABEL, FORM)]);
    let mut img = code_screen();
    white_arrow(&mut img, 60, 260, BLACK);
    let found = locate(&img, &screen, 1, &renderings()).expect("the dark arrow");
    let (x, y) = centre(found);
    assert!((x - 60).abs() <= 1 && (y - 260).abs() <= 1, "found at {found}");
}

#[test]
fn a_symbol_not_drawn_is_not_found() {
    // The words, the field's border and the empty button: nothing is the arrow.
    let screen = tree(&[(LABEL, FORM)]);
    assert_eq!(locate(&code_screen(), &screen, 1, &renderings()), None);
}

#[test]
fn a_symbol_drawn_only_outside_the_frame_is_not_found() {
    let screen = tree(&[(LABEL, FORM)]);
    let mut img = code_screen();
    white_arrow(&mut img, 60, 350, BLACK);
    white_arrow(&mut img, 100, 60, BLACK);
    assert_eq!(locate(&img, &screen, 1, &renderings()), None);
}

#[test]
fn two_equally_good_matches_are_none() {
    let screen = tree(&[(LABEL, FORM)]);
    let mut img = code_screen();
    white_arrow(&mut img, 148, 198, WHITE);
    fill_rect(&mut img, r(40, 480, 152, 592), GREEN);
    white_arrow(&mut img, 48, 268, WHITE);
    assert_eq!(locate(&img, &screen, 1, &renderings()), None, "which arrow is not clear");
}

#[test]
fn another_elements_frame_over_the_form_is_not_looked_in() {
    // The keyboard over the form's lower part: an arrow drawn under it is the keyboard's.
    let keyboard = r(0, 230, 200, 300);
    let mut img = code_screen();
    fill_rect(&mut img, r(40, 480, 152, 592), GREEN);
    white_arrow(&mut img, 48, 268, WHITE);
    let screen = tree(&[(LABEL, FORM), ("", keyboard)]);
    assert_eq!(locate(&img, &screen, 1, &renderings()), None, "only drawn under the keyboard");
    white_arrow(&mut img, 148, 198, WHITE);
    let found = locate(&img, &screen, 1, &renderings()).expect("the arrow on the button");
    assert!(r(120, 170, 176, 226).contains(centre(found).0, centre(found).1), "found at {found}");
    // A container around the form (its screen, the app's view) covers nothing.
    let screen = tree(&[("", r(0, 0, 200, 400)), (LABEL, FORM), ("", keyboard)]);
    assert!(locate(&img, &screen, 2, &renderings()).is_some());
}

#[test]
fn nothing_is_found_with_nothing_to_match() {
    let mut img = code_screen();
    white_arrow(&mut img, 148, 198, WHITE);
    let screen = tree(&[(LABEL, FORM), (LABEL, r(0, 500, 200, 600))]);
    // A rendering larger than the frame, and one of a single level: no match to weigh.
    let flat = Gray { width: 8, height: 8, px: vec![255.0; 64] };
    let huge = Gray { width: 300, height: 10, px: arrow(20, 2).px.repeat(20)[..3000].to_vec() };
    assert_eq!(locate(&img, &screen, 1, &[huge, flat]), None);
    assert_eq!(locate(&img, &screen, 1, &[]), None);
    assert_eq!(locate(&img, &screen, 2, &renderings()), None, "a frame off the screen");
    assert_eq!(locate(&img, &screen, 9, &renderings()), None, "no such element");
}

#[test]
fn only_a_lone_symbol_merged_into_a_label_is_looked_for() {
    let screen = tree(&[("Use tester, Email, SIGN IN", r(0, 0, 200, 100)), (LABEL, FORM), ("+", r(0, 300, 50, 350))]);
    assert_eq!(target(&screen, &text("→")), Some((2, "→".into())));
    assert_eq!(target(&screen, &text("SIGN IN")), None, "words are Vision's");
    assert_eq!(target(&screen, &text("7291")), None);
    assert_eq!(target(&screen, &text("←")), None, "no such part");
    assert_eq!(target(&screen, &text("+")), None, "a label of its own is no merged part");
    assert_eq!(target(&tree(&[("Count, 7", FORM)]), &text("7")), None, "a digit is a word");
    assert_eq!(target(&screen, &Selector { index: Some("0".into()), ..text("→") }), None, "text alone");
    assert_eq!(target(&screen, &Selector { id: Some("go".into()), ..text("→") }), None);
}

#[test]
fn the_agents_renderings_are_averaged_to_points_and_cut_to_their_ink() {
    // 2x: a 6x4 pixel rendering whose ink is the 2x2 pixels at (2,0), point (1,0).
    let mut ink = vec![0u8; 24];
    for (x, y) in [(2, 0), (3, 0), (2, 1), (3, 1)] {
        ink[y * 6 + x] = 255;
    }
    let b64 = |b: &[u8]| virtuoso::mcp::base64(b);
    let reply = json!({"ok": true, "scale": 2.0, "glyphs": [
        {"pt": 12, "w": 6, "h": 4, "a": b64(&ink)},
        {"pt": 14, "w": 6, "h": 4, "a": b64(&[0u8; 24])},
        {"pt": 16, "w": 6, "h": 4, "a": b64(&[255u8; 10])},
        {"pt": 18, "w": 6}
    ]});
    let glyphs = parse(&reply);
    let side = 1 + 2 * PAD;
    let mut want = vec![0f32; side * side];
    want[PAD * side + PAD] = 255.0;
    assert_eq!(glyphs, vec![Gray { width: side, height: side, px: want }], "no ink, too few bytes, and no bytes are left out");
    assert_eq!(parse(&json!({"ok": true})), vec![]);
}

/// tam/broken_accessibility's code step as an iPhone 11 Pro Max shows it: 414x896 points at 3x,
/// the form's one element [0,102][414,896], the keyboard over its lower part, the words, the code
/// field, and a green button at [245,490][301,546] with a white arrow about 17 points long on it
/// (not one of the renderings exactly). With `twin`, a second such button at [60,300][116,356].
fn phone(twin: bool) -> (Rgba, ScreenTree) {
    let keyboard = r(0, 578, 414, 896);
    let root = Element { bounds: r(0, 0, 414, 896), flags: VISIBLE | ENABLED, ..Default::default() };
    let els = [("", r(0, 48, 414, 102)), (LABEL, r(0, 102, 414, 896)), ("", keyboard)];
    let all = std::iter::once(root).chain(els.iter().map(|(t, b)| Element { depth: 1, text: t.to_string(), bounds: *b, flags: VISIBLE | ENABLED, ..Default::default() }));
    let screen = ScreenTree::new(all.collect(), 414, 896);
    let mut img = filled(1242, 2688, WHITE);
    let px = |r: Rect| Rect { left: r.left * 3, top: r.top * 3, right: r.right * 3, bottom: r.bottom * 3 };
    for (l, rt) in [(40, 90), (96, 130), (136, 190), (196, 240), (246, 290), (296, 374)] {
        fill_rect(&mut img, px(r(l, 440, rt, 452)), [30, 30, 30]);
    }
    for side in [r(113, 494, 233, 495), r(113, 541, 233, 542), r(113, 494, 114, 542), r(232, 494, 233, 542)] {
        fill_rect(&mut img, px(side), [204, 204, 204]);
    }
    fill_rect(&mut img, px(keyboard), [210, 212, 218]);
    let a = arrow(50, 5);
    let mut button = |cx: usize, cy: usize| {
        fill_rect(&mut img, px(r(cx as i32 - 28, cy as i32 - 28, cx as i32 + 28, cy as i32 + 28)), GREEN);
        draw_glyph(&mut img, &a, cx * 3 - a.width / 2, cy * 3 - a.height / 2, 1, WHITE);
    };
    button(273, 518);
    if twin {
        button(88, 328);
    }
    (img, screen)
}

/// The arrow's renderings at each size the agent is asked for.
fn phone_renderings() -> Vec<Gray> {
    SIZES.iter().map(|&s| arrow(s as usize * 7 / 10, (s as usize / 12).max(1))).collect()
}

#[test]
fn a_phone_sized_form_is_searched_coarse_then_fine() {
    // Every rendering over every point of the form summed 168.8M products here (the device
    // test's tap took 7.7 s past its wait in a debug build on CI). A search at half the points
    // over every other size, then at full points only around its best few places, is under a
    // twentieth of that, and finds the same arrow.
    let (img, screen) = phone(false);
    let glyphs = phone_renderings();
    let start = std::time::Instant::now();
    let (found, work) = locate_counted(&img, &screen, 2, &glyphs);
    println!("locate: {work} products in {:?}", start.elapsed());
    let found = found.expect("the arrow on the button");
    let (x, y) = centre(found);
    assert!((x - 273).abs() <= 1 && (y - 518).abs() <= 1, "found at {found}");
    assert!(work < 168_800_000 / 20, "{work} products");
}

#[test]
fn a_twin_found_in_the_coarse_search_is_weighed_in_the_fine_one() {
    let (img, screen) = phone(true);
    assert_eq!(locate(&img, &screen, 2, &phone_renderings()), None, "which arrow is not clear");
}

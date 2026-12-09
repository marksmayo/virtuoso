//! A lone symbol merged into a container's label, found where it is drawn: the last look for a
//! text selector once the tree and Vision have both missed it.
//!
//! React Native's `accessible={true}` on a container makes it one element whose label joins its
//! texts ("Enter the code 7291 and press the arrow, →"); no element is left for the button that
//! draws "→", and Vision reads the words but returns no line for a lone arrow. The device renders
//! the symbol in the system font (React Native's Text default) at a range of sizes, and each
//! rendering is matched against the screenshot inside that element's frame alone.
//!
//! - Only a selector of text alone, matching a whole part of a merged label wholly, whose part is
//!   one symbol (no letter or digit: words are Vision's).
//! - The match is normalized cross-correlation, either way round (a white glyph on a green
//!   button, a black one on white), in screen points: a window over one flat colour says nothing
//!   and is skipped, and so is one over another element's frame (the keyboard over the form).
//! - What it finds must be clear: a score of at least [`THRESHOLD`], and the best elsewhere (any
//!   size, past the winner's own size from its centre) [`MARGIN`] below it. Otherwise nothing,
//!   and the step fails as it did.

use crate::flow::Selector;
use crate::image_util::Rgba;
use crate::screen::{Rect, ScreenTree};
use crate::select::Pattern;
use serde_json::Value;

/// The point sizes a symbol is rendered at: React Native's default text is 14, a button's
/// glyph often 20-32. Below 12 a rendering is a few points of blur that matches any stroke.
pub const SIZES: [u32; 15] = [12, 14, 16, 18, 20, 22, 24, 26, 28, 30, 32, 34, 36, 38, 40];

/// The least score a match must have. The arrow on tam/broken_accessibility's button scores
/// ~0.9-0.99 against renderings of its own shape (an offline check on the CI screenshot, with
/// sizes and sub-point offsets off by up to 10%); a different font's arrow ~0.77-0.82.
pub const THRESHOLD: f64 = 0.8;

/// How far the best match elsewhere must be below the winner's score. On that screen the best
/// elsewhere (the code field's border, the words) is ~0.55-0.7 against the arrow's renderings.
pub const MARGIN: f64 = 0.15;

/// The empty points around a rendering's ink, so a match weighs its background too.
pub const PAD: usize = 2;

/// A gray image in screen points, row by row: a rendered symbol (its ink bright on black) or
/// a screenshot's part.
#[derive(Debug, Clone, PartialEq)]
pub struct Gray {
    pub width: usize,
    pub height: usize,
    pub px: Vec<f32>,
}

/// The merged element `sel` looks for a lone symbol in, and that symbol: the first matchable
/// element one of whose label's parts the selector's text matches wholly and is one character
/// that is no letter, digit or space. None for any other selector or label.
pub fn target(screen: &ScreenTree, sel: &Selector) -> Option<(usize, String)> {
    if *sel != (Selector { text: sel.text.clone(), ..Default::default() }) {
        return None;
    }
    let p = Pattern::cached(sel.text.as_deref()?);
    (0..screen.elements.len()).filter(|&i| screen.matchable(i)).find_map(|i| {
        let e = &screen.elements[i];
        [&e.text, &e.desc, &e.hint]
            .into_iter()
            .filter(|v| v.contains(','))
            .flat_map(|v| v.split(',').map(str::trim))
            .find(|part| lone_symbol(part) && p.matches(part))
            .map(|part| (i, part.to_string()))
    })
}

/// One character, no letter, digit or space.
fn lone_symbol(s: &str) -> bool {
    let mut c = s.chars();
    matches!((c.next(), c.next()), (Some(ch), None) if !ch.is_alphanumeric() && !ch.is_whitespace())
}

/// The renderings of an agent's `glyph` reply, in screen points: `{"scale": s, "glyphs": [{"w":
/// w, "h": h, "a": base64 of w*h gray bytes}]}` at the screen's scale, each averaged down to
/// points and cut to its ink with PAD points around it. One with no ink, or the wrong number of
/// bytes, is left out.
pub fn parse(reply: &Value) -> Vec<Gray> {
    let scale = reply["scale"].as_f64().map_or(1, |s| (s.round() as usize).max(1));
    let empty = vec![];
    reply["glyphs"]
        .as_array()
        .unwrap_or(&empty)
        .iter()
        .filter_map(|g| {
            let (w, h) = (g["w"].as_u64()? as usize, g["h"].as_u64()? as usize);
            let bytes = crate::websocket::base64_decode(g["a"].as_str()?);
            if bytes.len() != w * h {
                return None;
            }
            let (pw, ph) = (w.div_ceil(scale), h.div_ceil(scale));
            let px = average(pw, ph, scale, |x, y| (x < w && y < h).then(|| bytes[y * w + x] as f32));
            cut(&Gray { width: pw, height: ph, px })
        })
        .collect()
}

/// A `w` by `h` point image, each point the mean of the `scale` by `scale` pixels `at` gives
/// (None: a pixel past the image's edge, not counted).
fn average(w: usize, h: usize, scale: usize, at: impl Fn(usize, usize) -> Option<f32>) -> Vec<f32> {
    let mut px = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let (mut sum, mut n) = (0f32, 0u32);
            for dy in 0..scale {
                for dx in 0..scale {
                    if let Some(v) = at(x * scale + dx, y * scale + dy) {
                        sum += v;
                        n += 1;
                    }
                }
            }
            px[y * w + x] = if n > 0 { sum / n as f32 } else { 0.0 };
        }
    }
    px
}

/// `g` cut to its ink, with PAD empty points around it; None when it has none.
fn cut(g: &Gray) -> Option<Gray> {
    let inked = |x: usize, y: usize| g.px[y * g.width + x] > 0.0;
    let xs: Vec<usize> = (0..g.width).filter(|&x| (0..g.height).any(|y| inked(x, y))).collect();
    let ys: Vec<usize> = (0..g.height).filter(|&y| (0..g.width).any(|x| inked(x, y))).collect();
    let (&x0, &x1, &y0, &y1) = (xs.first()?, xs.last()?, ys.first()?, ys.last()?);
    let (w, h) = (x1 - x0 + 1 + 2 * PAD, y1 - y0 + 1 + 2 * PAD);
    let mut px = vec![0f32; w * h];
    for y in y0..=y1 {
        for x in x0..=x1 {
            px[(y - y0 + PAD) * w + x - x0 + PAD] = g.px[y * g.width + x];
        }
    }
    Some(Gray { width: w, height: h, px })
}

/// Sums over boxes of an image, from its summed-area table.
struct Integral {
    w: usize,
    sums: Vec<f64>,
}

impl Integral {
    fn new(w: usize, h: usize, v: impl Fn(usize) -> f64) -> Integral {
        let mut sums = vec![0f64; (w + 1) * (h + 1)];
        for y in 0..h {
            let mut row = 0f64;
            for x in 0..w {
                row += v(y * w + x);
                sums[(y + 1) * (w + 1) + x + 1] = sums[y * (w + 1) + x + 1] + row;
            }
        }
        Integral { w, sums }
    }

    /// The sum over the `bw` by `bh` box at (`x`, `y`).
    fn sum(&self, x: usize, y: usize, bw: usize, bh: usize) -> f64 {
        let s = |x: usize, y: usize| self.sums[y * (self.w + 1) + x];
        s(x + bw, y + bh) - s(x, y + bh) - s(x + bw, y) + s(x, y)
    }
}

/// Where one of `glyphs` is drawn inside element `element`'s frame on `shot` (a screenshot of
/// `screen`, any whole multiple of its size): the ink's frame, in screen points. None when no
/// match is clear (see the module's notes).
pub fn locate(shot: &Rgba, screen: &ScreenTree, element: usize, glyphs: &[Gray]) -> Option<Rect> {
    let frame = screen.elements.get(element)?.bounds.intersect(&screen.screen_rect());
    if frame.area() == 0 {
        return None;
    }
    let scale = ((shot.width as f64 / screen.width.max(1) as f64).round() as usize).max(1);
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    let (iw, ih) = (shot.width as usize, shot.height as usize);
    let (fx, fy) = (frame.left as usize * scale, frame.top as usize * scale);
    let img = average(w, h, scale, |x, y| {
        let (x, y) = (fx + x, fy + y);
        let o = (y * iw + x) * 4;
        (x < iw && y < ih).then(|| 0.299 * shot.pixels[o] as f32 + 0.587 * shot.pixels[o + 1] as f32 + 0.114 * shot.pixels[o + 2] as f32)
    });
    // Another element's frame over this one's (not one around it: the screen, a container).
    let mut covered = vec![0f64; w * h];
    for (j, e) in screen.elements.iter().enumerate() {
        let b = e.bounds;
        let around = b.left <= frame.left && b.top <= frame.top && b.right >= frame.right && b.bottom >= frame.bottom;
        let over = b.intersect(&frame);
        if j == element || around || over.area() == 0 || !screen.matchable(j) {
            continue;
        }
        for y in over.top..over.bottom {
            for x in over.left..over.right {
                covered[(y - frame.top) as usize * w + (x - frame.left) as usize] = 1.0;
            }
        }
    }
    let sums = Integral::new(w, h, |i| img[i] as f64);
    let squares = Integral::new(w, h, |i| (img[i] as f64).powi(2));
    let covers = Integral::new(w, h, |i| covered[i]);
    // Each centre's best score over the renderings, and which rendering had it.
    let mut best = vec![-1f64; w * h];
    let mut which = vec![0usize; w * h];
    for (gi, g) in glyphs.iter().enumerate() {
        let (tw, th) = (g.width, g.height);
        if tw > w || th > h || tw * th == 0 {
            continue;
        }
        let n = (tw * th) as f64;
        let mean = g.px.iter().map(|&v| v as f64).sum::<f64>() / n;
        let t: Vec<f32> = g.px.iter().map(|&v| (v as f64 - mean) as f32).collect();
        let tn2: f64 = t.iter().map(|&v| (v as f64).powi(2)).sum();
        if tn2 <= 0.0 {
            continue;
        }
        for y in 0..=h - th {
            for x in 0..=w - tw {
                if covers.sum(x, y, tw, th) > 0.0 {
                    continue;
                }
                let s = sums.sum(x, y, tw, th);
                let var = squares.sum(x, y, tw, th) - s * s / n;
                // One flat colour (under a gray level's spread a point) says nothing.
                if var < n {
                    continue;
                }
                let mut num = 0f32;
                for j in 0..th {
                    let row = &img[(y + j) * w + x..(y + j) * w + x + tw];
                    num += row.iter().zip(&t[j * tw..(j + 1) * tw]).map(|(a, b)| a * b).sum::<f32>();
                }
                let score = (num as f64).abs() / (var * tn2).sqrt();
                let c = (y + th / 2) * w + x + tw / 2;
                if score > best[c] {
                    (best[c], which[c]) = (score, gi);
                }
            }
        }
    }
    let (c, &top) = best.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    if top < THRESHOLD {
        return None;
    }
    let (cx, cy) = (c % w, c / w);
    let g = &glyphs[which[c]];
    let near = g.width.max(g.height);
    let runner_up = best
        .iter()
        .enumerate()
        .filter(|&(i, _)| (i % w).abs_diff(cx) > near || (i / w).abs_diff(cy) > near)
        .map(|(_, &v)| v)
        .fold(0f64, f64::max);
    if top - runner_up < MARGIN {
        return None;
    }
    let (x0, y0) = ((cx - g.width / 2) as i32 + frame.left, (cy - g.height / 2) as i32 + frame.top);
    let pad = PAD as i32;
    Some(Rect { left: x0 + pad, top: y0 + pad, right: x0 + g.width as i32 - pad, bottom: y0 + g.height as i32 - pad })
}

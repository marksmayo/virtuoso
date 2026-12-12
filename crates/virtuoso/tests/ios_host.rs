//! The iOS device's host side against stand-ins: an agent on a local port, and a simctl that
//! succeeds and does nothing (DEVELOPER_DIR names a folder with it), so what reaches each can be
//! counted with no simulator. One test at a time: they share the process's simctl and its count.

use serde_json::Value;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use virtuoso::device::Device;
use virtuoso::ios::{simctl_runs, IosDevice};

/// The process's do-nothing simctl, set up once; held for the test's length.
fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    static SETUP: std::sync::Once = std::sync::Once::new();
    SETUP.call_once(|| {
        let dev = std::env::temp_dir().join(format!("virtuoso-fake-xcode-{}", std::process::id()));
        let bin = dev.join("usr/bin");
        std::fs::create_dir_all(&bin).unwrap();
        if cfg!(windows) {
            // `simctl` must be a file; a path with no extension runs `simctl.exe` beside it. cmd
            // with no /c reads its (empty) input and exits 0.
            std::fs::write(bin.join("simctl"), b"").unwrap();
            std::fs::copy(r"C:\Windows\System32\cmd.exe", bin.join("simctl.exe")).unwrap();
        } else {
            std::fs::write(bin.join("simctl"), b"#!/bin/sh\nexit 0\n").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(bin.join("simctl"), std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        std::env::set_var("DEVELOPER_DIR", &dev);
    });
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// A request the stand-in agent got, and whether the one after it had already come in when it
/// answered (sent without waiting for its reply).
#[derive(Clone, Debug)]
struct Seen {
    req: Value,
    next_waiting: bool,
}

type Log = Arc<Mutex<Vec<Seen>>>;

/// A reply as the agent frames it: its length, then its bytes, in one buffer.
fn framed(r: &str) -> Vec<u8> {
    let mut f = (r.len() as u32).to_be_bytes().to_vec();
    f.extend_from_slice(r.as_bytes());
    f
}

/// A device on a stand-in agent that answers each request with `reply` (`info` is answered with
/// a 390x844 screen first), taking `delay` before each answer.
fn device(name: &str, delay: Duration, reply: impl Fn(&Value) -> String + Send + 'static) -> (IosDevice, Log) {
    let udid = format!("test-host-{name}-{}", std::process::id());
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = log.clone();
    std::thread::spawn(move || {
        let (mut c, _) = listener.accept().unwrap();
        // As the agent: no Nagle wait, a reply in one write (a length then a body held the body
        // back for Linux's delayed ACK, ~40 ms a reply).
        c.set_nodelay(true).unwrap();
        fn frame(c: &mut std::net::TcpStream) -> Option<Value> {
            let mut len = [0u8; 4];
            c.read_exact(&mut len).ok()?;
            let mut body = vec![0u8; u32::from_be_bytes(len) as usize];
            c.read_exact(&mut body).ok()?;
            serde_json::from_slice(&body).ok()
        }
        frame(&mut c); // the token: not answered
        while let Some(req) = frame(&mut c) {
            let r = if req["op"] == "info" { r#"{"ok":true,"width":390,"height":844}"#.to_string() } else { reply(&req) };
            std::thread::sleep(delay);
            c.set_nonblocking(true).unwrap();
            let next_waiting = c.peek(&mut [0u8; 1]).is_ok_and(|n| n > 0);
            c.set_nonblocking(false).unwrap();
            seen.lock().unwrap().push(Seen { req, next_waiting });
            if c.write_all(&framed(&r)).is_err() {
                return;
            }
        }
    });
    let build = format!("{}/host-{}.xctestrun", std::env::temp_dir().display(), std::process::id());
    std::env::set_var("VIRTUOSO_IOS_AGENT", &build);
    let state = std::env::temp_dir().join(format!("virtuoso-ios-agent-{udid}.json"));
    std::fs::write(&state, serde_json::json!({"port": port, "token": "t", "build": build}).to_string()).unwrap();
    let d = IosDevice::connect(&udid);
    std::fs::remove_file(&state).unwrap();
    (d.expect("connected to the stand-in agent"), log)
}

fn ok(_: &Value) -> String {
    r#"{"ok":true}"#.to_string()
}

fn ops(log: &Log) -> Vec<String> {
    log.lock().unwrap().iter().map(|s| s.req["op"].as_str().unwrap_or("").to_string()).collect()
}

#[test]
fn the_appearance_this_run_set_is_known_without_asking_simctl() {
    // setDarkMode, then assertDarkMode / toggleDarkMode: each `simctl ui` is a process and a
    // CoreSimulator round trip; what this run set itself is not read back.
    let _one = serial();
    let (mut d, _) = device("appearance", Duration::ZERO, ok);
    d.set_dark_mode(Some(true)).unwrap();
    let n = simctl_runs();
    assert!(d.dark_mode().unwrap());
    assert_eq!(simctl_runs(), n, "read back what was just set");
    d.set_dark_mode(None).unwrap();
    assert_eq!(simctl_runs(), n + 1, "a toggle only sets");
    assert!(!d.dark_mode().unwrap());
    assert_eq!(simctl_runs(), n + 1);
    // A touch can flip it in Settings: read again after one.
    d.tap(10, 10).unwrap();
    let _ = d.dark_mode();
    assert_eq!(simctl_runs(), n + 2, "read after an action");
}

#[test]
fn reading_the_appearance_keeps_the_screen_just_read() {
    // `simctl ui appearance` only reads: the next look still has the screen read a moment ago.
    // Here, where simctl does nothing at once: a real one can take longer than a plain read
    // stands (300 ms), as on the macOS CI runner.
    let _one = serial();
    let (mut d, log) = device("appearanceread", Duration::ZERO, |req| match req["op"].as_str() {
        Some("screen") => front("com.app", 1),
        _ => ok(req),
    });
    d.screen().unwrap();
    let n = simctl_runs();
    let _ = d.dark_mode();
    assert_eq!(simctl_runs(), n + 1, "simctl asked");
    d.screen().unwrap();
    assert_eq!(ops(&log).iter().filter(|op| *op == "screen").count(), 1, "{:?}", ops(&log));
}

/// A screen read's reply: `app` in front, as the read numbered `seq`.
fn front(app: &str, seq: u64) -> String {
    format!(r#"{{"ok":true,"seq":{seq},"windows":[{{"pkg":"{app}","type":1}}],"nodes":[{{"d":0,"k":"Application","b":[0,0,390,844]}}]}}"#)
}

#[test]
fn the_agent_recognises_the_text_drawn_on_the_screen_in_one_request() {
    // One screenshot and one Vision pass, in the agent: the lines and their frames in points.
    let _one = serial();
    let (mut d, log) = device("recognize", Duration::ZERO, |req| match req["op"].as_str() {
        Some("recognize") => r#"{"ok":true,"lines":[{"t":"SIGN IN","b":[120.5,700,270,730]},{"t":"Sequence complete","b":[90,400,300,424]}],"shot_ms":35,"vision_ms":310}"#.to_string(),
        Some("screen") => front("com.app", 1),
        _ => ok(req),
    });
    d.screen().unwrap();
    let lines = d.recognize_text().unwrap().expect("the agent recognises text");
    let r = |l: i32, t: i32, rt: i32, b: i32| virtuoso::screen::Rect { left: l, top: t, right: rt, bottom: b };
    assert_eq!(lines, vec![
        virtuoso::recognize::Line { text: "SIGN IN".into(), bounds: r(121, 700, 270, 730) },
        virtuoso::recognize::Line { text: "Sequence complete".into(), bounds: r(90, 400, 300, 424) },
    ]);
    assert_eq!(ops(&log).iter().filter(|op| *op == "recognize").count(), 1, "{:?}", ops(&log));
    // A read: the screen just read is still the next look's.
    d.screen().unwrap();
    assert_eq!(ops(&log).iter().filter(|op| *op == "screen").count(), 1, "{:?}", ops(&log));
}

#[test]
fn an_agent_that_cannot_recognise_text_leaves_the_lookup_to_the_tree() {
    // Vision failing (or an agent without the request) is no recognition, not a failed step.
    let _one = serial();
    let (mut d, _) = device("norecognize", Duration::ZERO, |req| match req["op"].as_str() {
        Some("recognize") => r#"{"ok":false,"error":"Vision: no text request"}"#.to_string(),
        _ => ok(req),
    });
    assert_eq!(d.recognize_text().unwrap(), None);
}

#[test]
fn the_agent_renders_a_symbol_at_each_size_in_one_request() {
    // A read: the symbol and the sizes go in one request; its renderings come back in points.
    let _one = serial();
    let (mut d, log) = device("glyph", Duration::ZERO, |req| match req["op"].as_str() {
        // 1x: a 3x1 rendering whose middle point is ink.
        Some("glyph") => r#"{"ok":true,"scale":1,"glyphs":[{"pt":12,"w":3,"h":1,"a":"AP8A"}]}"#.to_string(),
        Some("screen") => front("com.app", 1),
        _ => ok(req),
    });
    d.screen().unwrap();
    let glyphs = d.render_glyph("→", &[12]).unwrap().expect("the agent renders it");
    assert_eq!(glyphs.len(), 1);
    assert_eq!(glyphs[0].px.iter().filter(|&&v| v > 0.0).count(), 1, "{:?}", glyphs[0]);
    let seen = log.lock().unwrap().iter().find(|s| s.req["op"] == "glyph").map(|s| s.req.clone()).expect("a glyph request");
    assert_eq!(seen["text"], "→");
    assert_eq!(seen["sizes"], serde_json::json!([12]));
    d.screen().unwrap();
    assert_eq!(ops(&log).iter().filter(|op| *op == "screen").count(), 1, "the screen just read is kept: {:?}", ops(&log));
}

#[test]
fn an_agent_that_cannot_render_a_symbol_leaves_the_lookup_failed() {
    let _one = serial();
    let (mut d, _) = device("noglyph", Duration::ZERO, |req| match req["op"].as_str() {
        Some("glyph") => r#"{"ok":false,"error":"unknown op glyph"}"#.to_string(),
        _ => ok(req),
    });
    assert_eq!(d.render_glyph("→", &[12]).unwrap(), None);
}

#[test]
fn a_link_that_opened_another_app_is_not_waited_on_for_a_prompt() {
    // A web link opens Safari with no "Open in" prompt: once another app is in front, the
    // prompt cannot come (SpringBoard asks before the switch), and the 8 s wait for it stops.
    let _one = serial();
    let reads = std::sync::atomic::AtomicU64::new(0);
    let (mut d, _) = device("weblink", Duration::ZERO, move |req| {
        let n = reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        match req["op"].as_str() {
            Some("screen") if n == 0 => front("com.app", 1),
            Some("screen") => front("com.apple.mobilesafari", 2),
            _ => ok(req),
        }
    });
    let start = Instant::now();
    d.open_link("https://example.com", Some("com.app"), false).unwrap();
    assert!(start.elapsed() < Duration::from_secs(2), "waited {:?}", start.elapsed());
}

#[test]
fn the_app_a_link_opened_is_seen_without_reading_its_screen() {
    // The agent names the app in front without a read: Safari's tree (a web page, and XCTest
    // waiting seconds for a just-launched app's accessibility) is never fetched to see it.
    let _one = serial();
    let reads = std::sync::atomic::AtomicU64::new(0);
    let (mut d, log) = device("frontop", Duration::ZERO, move |req| match req["op"].as_str() {
        Some("front") => r#"{"ok":true,"app":"com.apple.mobilesafari"}"#.to_string(),
        Some("screen") => front("com.app", 1 + reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed)),
        _ => ok(req),
    });
    let start = Instant::now();
    d.open_link("https://example.com", None, true).unwrap();
    assert!(start.elapsed() < Duration::from_secs(2), "waited {:?}: {:?}", start.elapsed(), ops(&log));
    // The look before the link alone.
    assert_eq!(ops(&log).iter().filter(|op| *op == "screen").count(), 1, "{:?}", ops(&log));
}

#[test]
fn a_link_to_the_app_in_front_still_waits_for_a_prompt() {
    // Still the same app in front: the prompt may yet come; it is answered when it does.
    let _one = serial();
    let reads = std::sync::atomic::AtomicU64::new(0);
    let (mut d, log) = device("samelink", Duration::ZERO, move |req| {
        let n = reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let prompt = r#"{"ok":true,"seq":9,"windows":[{"pkg":"com.app","type":1},{"pkg":"com.apple.springboard","type":1}],"nodes":[{"d":0,"k":"Application","b":[0,0,390,844]},{"d":0,"w":1,"t":"Open in “Other”?","k":"StaticText","b":[60,320,330,350]},{"d":0,"w":1,"t":"Open","k":"Button","f":7,"b":[195,450,350,500]}]}"#;
        match req["op"].as_str() {
            Some("screen") if n < 4 => front("com.app", 1 + n),
            Some("screen") => prompt.to_string(),
            _ => ok(req),
        }
    });
    d.open_link("https://example.com/other", None, true).unwrap();
    assert_eq!(ops(&log).last().map(String::as_str), Some("tap"), "{:?}", ops(&log));
}

#[test]
fn the_prompt_poll_asks_only_for_a_screen_that_changed() {
    // Each poll after the first sends the last read's number: an unchanged screen comes back
    // as a few bytes, not the whole tree.
    let _one = serial();
    let reads = std::sync::atomic::AtomicU64::new(0);
    let (mut d, log) = device("pollifnot", Duration::ZERO, move |req| {
        // Screens counted alone (the agent is asked for the app in front between them).
        let n = if req["op"] == "screen" { reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed) } else { 0 };
        match req["op"].as_str() {
            Some("screen") if n < 2 => front("com.app", 5),
            Some("screen") if n < 6 => r#"{"ok":true,"unchanged":true}"#.to_string(),
            Some("screen") => front("com.apple.mobilesafari", 6),
            _ => ok(req),
        }
    });
    d.open_link("https://example.com", None, true).unwrap();
    let screens: Vec<Value> = log.lock().unwrap().iter().filter(|s| s.req["op"] == "screen").map(|s| s.req.clone()).collect();
    assert!(screens.len() >= 4, "{screens:?}");
    // The look before the link, the first poll: whole reads. Every poll after: `ifNot`.
    assert!(screens[2..].iter().all(|r| r["ifNot"].is_u64()), "{screens:?}");
}

/// Launched (by the do-nothing simctl): the wait for the app to be in front is due.
fn launched(d: &mut IosDevice) {
    use virtuoso::device::LaunchOptions;
    let o = LaunchOptions { stop_app: true, permissions: vec![("location".into(), "allow".into())], ..Default::default() };
    d.launch_app("com.app", &o).unwrap();
}

#[test]
fn the_launchs_wait_goes_with_the_read_after_it() {
    // The wait for the app just launched and the read that pays it go in one write: one round
    // trip, not two. The agent answers them in order.
    let _one = serial();
    let (mut d, log) = device("pipeline", Duration::from_millis(20), |req| match req["op"].as_str() {
        Some("screen") => front("com.app", 1),
        _ => ok(req),
    });
    launched(&mut d);
    d.screen().unwrap();
    let seen = log.lock().unwrap().clone();
    let wait = seen.iter().find(|s| s.req["op"] == "launched").expect("the launch's wait");
    assert!(wait.next_waiting, "the read came only after the wait's answer: {seen:?}");
    assert_eq!(ops(&log), vec!["info", "launched", "screen"]);
}

#[test]
fn a_failed_launch_wait_fails_the_read_and_the_next_request_is_answered_in_step() {
    let _one = serial();
    let (mut d, log) = device("pipefail", Duration::ZERO, |req| match req["op"].as_str() {
        Some("launched") => r#"{"ok":false,"error":"the app did not come to the front"}"#.to_string(),
        Some("screen") => front("com.app", 1),
        _ => ok(req),
    });
    launched(&mut d);
    let e = d.screen().unwrap_err().to_string();
    assert!(e.contains("did not come to the front"), "{e}");
    // The read's own answer was taken off the connection: the next request gets its own.
    assert_eq!(d.fresh_screen().unwrap().elements.len(), 1);
    assert_eq!(ops(&log).last().map(String::as_str), Some("screen"));
}

#[test]
fn the_launchs_wait_outcome_is_kept_from_the_read_that_paid_it() {
    // R15-F-03: how the wait for the first trimmed read ended, from the `launched` reply that
    // went with the read.
    let _one = serial();
    let (mut d, _log) = device("waitread", Duration::ZERO, |req| match req["op"].as_str() {
        Some("launched") => r#"{"ok":true,"foreground":true,"firstRead":"answered","waitMs":14}"#.to_string(),
        Some("screen") => front("com.app", 1),
        _ => ok(req),
    });
    launched(&mut d);
    d.screen().unwrap();
    let wait = d.launch_wait().expect("the launch's wait");
    assert_eq!((wait.first_read.as_str(), wait.wait_ms), ("answered", 14));
}

#[test]
fn the_launchs_wait_outcome_is_kept_from_an_action_that_paid_it() {
    let _one = serial();
    let (mut d, _log) = device("waittap", Duration::ZERO, |req| match req["op"].as_str() {
        Some("launched") => r#"{"ok":true,"foreground":true,"firstRead":"capped","waitMs":1003}"#.to_string(),
        _ => ok(req),
    });
    launched(&mut d);
    d.tap(5, 5).unwrap();
    let wait = d.launch_wait().expect("the launch's wait");
    assert_eq!((wait.first_read.as_str(), wait.wait_ms), ("capped", 1003));
}

#[test]
fn a_launch_wait_from_an_older_agent_reads_as_before_with_no_outcome() {
    // An agent from before R15-F-03 says only whether the app came to the front; a new launch
    // forgets the last one's outcome.
    let _one = serial();
    let launches = std::sync::atomic::AtomicUsize::new(0);
    let (mut d, _log) = device("waitold", Duration::ZERO, move |req| match req["op"].as_str() {
        Some("launched") if launches.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 => {
            r#"{"ok":true,"foreground":true,"firstRead":"answered","waitMs":14}"#.to_string()
        }
        Some("launched") => r#"{"ok":true,"foreground":true}"#.to_string(),
        Some("screen") => front("com.app", 1),
        _ => ok(req),
    });
    launched(&mut d);
    d.screen().unwrap();
    assert!(d.launch_wait().is_some(), "the first launch's wait");
    launched(&mut d);
    assert_eq!(d.screen().unwrap().elements.len(), 1);
    assert_eq!(d.launch_wait(), None);
}

#[test]
fn an_action_after_a_launch_waits_for_it_first() {
    // A touch is not sent before the app is known to be in front.
    let _one = serial();
    let (mut d, log) = device("pipetap", Duration::from_millis(20), ok);
    launched(&mut d);
    d.tap(5, 5).unwrap();
    let seen = log.lock().unwrap().clone();
    assert!(!seen.iter().find(|s| s.req["op"] == "launched").unwrap().next_waiting, "{seen:?}");
}

#[test]
fn an_action_and_its_settle_go_in_one_write() {
    // A swipe, then the settle after it: the settle is already waiting when the swipe is
    // answered (no round trip of its own), and the agent takes them in order.
    use virtuoso::device::{Act, Lift};
    let _one = serial();
    let (mut d, log) = device("actsettle", Duration::from_millis(20), |req| match req["op"].as_str() {
        Some("settle") => r#"{"ok":true,"changed":true,"timedOut":false}"#.to_string(),
        _ => r#"{"ok":true,"busy":true}"#.to_string(),
    });
    let s = d.act_and_settle(Act::Swipe((10, 500), (10, 100), 300, Lift::Fling), Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    assert!(s.changed && !s.timed_out);
    let seen = log.lock().unwrap().clone();
    assert_eq!(ops(&log), vec!["info", "swipe", "settle"]);
    assert!(seen[1].next_waiting, "the settle came only after the swipe's answer: {seen:?}");
    assert_eq!(seen[2].req["nochange"], 300);
    // A tap's busy flag is kept from its own answer.
    d.act_and_settle(Act::Tap(5, 5), Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    assert!(d.touched_while_busy());
}

#[test]
fn a_failed_action_fails_and_the_next_request_is_answered_in_step() {
    use virtuoso::device::Act;
    let _one = serial();
    let (mut d, log) = device("actfail", Duration::ZERO, |req| match req["op"].as_str() {
        Some("type") => r#"{"ok":false,"error":"no field has focus"}"#.to_string(),
        Some("screen") => front("com.app", 1),
        _ => ok(req),
    });
    let e = d.act_and_settle(Act::Type("hi"), Duration::from_millis(100), Duration::from_secs(10)).unwrap_err().to_string();
    assert!(e.contains("no field has focus"), "{e}");
    assert_eq!(d.fresh_screen().unwrap().elements.len(), 1);
    assert_eq!(ops(&log).last().map(String::as_str), Some("screen"));
}

#[test]
fn a_settle_that_ends_on_the_screen_held_gets_no_tree_back() {
    // A tap that changed nothing: the settle names the screen the host holds, and the agent,
    // ending on that same screen, sends no tree; the host keeps its own as the settle's.
    use virtuoso::device::Act;
    let _one = serial();
    let (mut d, log) = device("settleifnot", Duration::ZERO, |req| match req["op"].as_str() {
        Some("screen") => front("com.app", 7),
        Some("settle") if req["ifNot"] == 7 => r#"{"ok":true,"unchanged":true,"seq":7,"changed":false,"timedOut":false}"#.to_string(),
        Some("settle") => r#"{"ok":true,"changed":false,"timedOut":false}"#.to_string(),
        _ => ok(req),
    });
    let before = d.fresh_screen().unwrap();
    let s = d.act_and_settle(Act::Tap(5, 5), Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    assert!(!s.changed);
    let settle = log.lock().unwrap().iter().find(|s| s.req["op"] == "settle").unwrap().req.clone();
    assert_eq!(settle["ifNot"], 7, "{settle}");
    // The settle's screen, kept: the next look needs no read.
    let n = ops(&log).len();
    let after = d.screen_to_act_on().unwrap();
    assert_eq!(ops(&log).len(), n, "{:?}", ops(&log));
    assert_eq!((after.seq, after.elements.len()), (before.seq, before.elements.len()));
}

#[test]
fn a_wait_whose_first_look_was_the_kept_screen_reads_at_once() {
    // The kept screen can be most of a second old: the first fresh look of a lookup that missed
    // it is not held back by the pause between polls.
    let _one = serial();
    let (mut d, _) = device("firstlook", Duration::ZERO, |req| match req["op"].as_str() {
        Some("screen") if req["ifNot"].is_u64() => r#"{"ok":true,"unchanged":true}"#.to_string(),
        Some("screen") => front("com.app", 3),
        _ => ok(req),
    });
    d.fresh_screen().unwrap();
    let start = Instant::now();
    for _ in 0..10 {
        let kept = d.screen().unwrap();
        d.screen_after_change(kept, Duration::from_secs(1)).unwrap();
    }
    assert!(start.elapsed() < Duration::from_millis(60), "10 first looks took {:?}", start.elapsed());
    // A later poll keeps its pause.
    let s = d.fresh_screen().unwrap();
    let start = Instant::now();
    d.screen_after_change(s, Duration::from_secs(1)).unwrap();
    assert!(start.elapsed() >= Duration::from_millis(10), "{:?}", start.elapsed());
}

#[test]
// iOS host code (it runs on macOS): on a shared Windows host, other work holds a thread's
// wake-up for 100-200 ms at times, which no bound on a 5 ms look survives. CI runs it on macOS
// and Linux.
#[cfg_attr(windows, ignore = "timing on a shared Windows host; runs on macOS and Linux CI")]
fn a_recording_starts_as_soon_as_its_file_shows() {
    // startRecording returns once simctl has created the video file: looked for every few ms,
    // not every 20.
    let _one = serial();
    let (mut d, _) = device("record", Duration::ZERO, ok);
    // Up to three tries: other work on the host can hold up a thread's wake-up for a while; a
    // 20 ms look puts the median near 10 ms however quiet the host is.
    let mut medians = Vec::new();
    for _ in 0..3 {
        let median = recording_lag(&mut d);
        if median < Duration::from_millis(5) {
            return;
        }
        medians.push(median);
    }
    panic!("back this long after the file showed (medians of three tries): {medians:?}");
}

/// The median time startRecording comes back after its file shows, over 11 recordings.
fn recording_lag(d: &mut IosDevice) -> Duration {
    let mut lags = Vec::new();
    for k in 0..11 {
        let path = std::env::temp_dir().join(format!("virtuoso-host-video-{}-{k}.mp4", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let shown = {
            let path = path.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(250));
                std::fs::write(&path, b"").unwrap();
                Instant::now()
            })
        };
        d.start_recording(&path).unwrap();
        let back = Instant::now();
        lags.push(back.saturating_duration_since(shown.join().unwrap()));
        let _ = std::fs::remove_file(&path);
    }
    // The median: starting simctl itself can take longer than the file's delay here.
    lags.sort();
    lags[lags.len() / 2]
}

#[test]
fn another_builds_agent_is_stopped_on_the_connection_that_found_it() {
    // The device check found an agent, but another build's (virtuoso was upgraded): it is told
    // to quit on the connection the check made, not on a second one made just for that.
    let _one = serial();
    let udid = format!("test-host-oldbuild-{}", std::process::id());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Arc<Mutex<Vec<(usize, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let agent = std::thread::spawn(move || {
        fn frame(c: &mut std::net::TcpStream) -> Option<Value> {
            let mut len = [0u8; 4];
            c.read_exact(&mut len).ok()?;
            let mut body = vec![0u8; u32::from_be_bytes(len) as usize];
            c.read_exact(&mut body).ok()?;
            serde_json::from_slice(&body).ok()
        }
        for n in 1.. {
            let Ok((mut c, _)) = listener.accept() else { return };
            c.set_nodelay(true).unwrap();
            frame(&mut c); // the token
            while let Some(req) = frame(&mut c) {
                let op = req["op"].as_str().unwrap_or("").to_string();
                log.lock().unwrap().push((n, op.clone()));
                if op == "quit" {
                    return; // its port closes
                }
                let r = r#"{"ok":true,"width":390,"height":844}"#;
                let _ = c.write_all(&framed(r));
            }
        }
    });
    let build = format!("{}/host-{}.xctestrun", std::env::temp_dir().display(), std::process::id());
    std::env::set_var("VIRTUOSO_IOS_AGENT", &build);
    let state = std::env::temp_dir().join(format!("virtuoso-ios-agent-{udid}.json"));
    std::fs::write(&state, serde_json::json!({"port": port, "token": "t", "build": "/old/agent.xctestrun"}).to_string()).unwrap();
    assert!(virtuoso::ios::agent_answers(&udid));
    // This build's agent is then started afresh: no xcodebuild here, so that fails.
    let _ = IosDevice::connect(&udid);
    let _ = std::fs::remove_file(&state);
    agent.join().unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![(1, "info".to_string()), (1, "quit".to_string())]);
}

#[test]
fn the_appearance_is_set_and_read_through_the_agent_without_simctl() {
    // setDarkMode, toggleDarkMode and assertDarkMode: XCUIDevice.appearance in the agent, a
    // request each, where every `simctl ui appearance` was a process and a CoreSimulator round
    // trip (about a second on CI).
    use std::sync::atomic::{AtomicBool, Ordering};
    let _one = serial();
    let dark = Arc::new(AtomicBool::new(false));
    let state = dark.clone();
    let (mut d, log) = device("appearanceagent", Duration::ZERO, move |req| match req["op"].as_str() {
        Some("appearance") => {
            match req["set"].as_str() {
                Some("dark") => state.store(true, Ordering::Relaxed),
                Some("light") => state.store(false, Ordering::Relaxed),
                _ => {}
            }
            format!(r#"{{"ok":true,"dark":{}}}"#, state.load(Ordering::Relaxed))
        }
        _ => ok(req),
    });
    let n = simctl_runs();
    d.set_dark_mode(Some(true)).unwrap();
    assert!(d.dark_mode().unwrap());
    d.set_dark_mode(None).unwrap();
    assert!(!dark.load(Ordering::Relaxed), "toggled to light");
    // A touch can flip it in Settings: asked again after one, of the agent.
    d.tap(10, 10).unwrap();
    assert!(!d.dark_mode().unwrap());
    assert_eq!(simctl_runs(), n, "no simctl");
    let asked: Vec<String> = log.lock().unwrap().iter().filter(|s| s.req["op"] == "appearance").map(|s| s.req["set"].as_str().unwrap_or("read").to_string()).collect();
    assert_eq!(asked, vec!["dark", "light", "read"]);
}

#[test]
fn an_agent_that_cannot_set_the_appearance_leaves_it_to_simctl() {
    // XCUIDevice.appearance is iOS 17's: an agent on an older iOS says so once, and simctl sets
    // it from then on.
    let _one = serial();
    let (mut d, log) = device("appearancesimctl", Duration::ZERO, |req| match req["op"].as_str() {
        Some("appearance") => r#"{"ok":false,"error":"unsupported: XCUIDevice.appearance needs iOS 17"}"#.to_string(),
        _ => ok(req),
    });
    let n = simctl_runs();
    d.set_dark_mode(Some(true)).unwrap();
    assert_eq!(simctl_runs(), n + 1, "simctl set it");
    d.set_dark_mode(Some(false)).unwrap();
    assert_eq!(simctl_runs(), n + 2);
    assert_eq!(ops(&log).iter().filter(|op| *op == "appearance").count(), 1, "{:?}", ops(&log));
}

#[test]
fn hide_keyboard_and_its_settle_go_in_one_write() {
    // The settle after hideKeyboard is already waiting when hideKeyboard is answered, and the
    // screen it ended on is kept for the next step's look.
    let _one = serial();
    let (mut d, log) = device("hidesettle", Duration::from_millis(20), |req| match req["op"].as_str() {
        Some("settle") => r#"{"ok":true,"seq":4,"changed":true,"timedOut":false,"windows":[{"pkg":"com.app","type":1}],"nodes":[{"d":0,"k":"Application","b":[0,0,390,844]}]}"#.to_string(),
        _ => ok(req),
    });
    d.hide_keyboard_and_settle(Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    let seen = log.lock().unwrap().clone();
    assert_eq!(ops(&log), vec!["info", "hideKeyboard", "settle"]);
    assert!(seen[1].next_waiting, "the settle came only after hideKeyboard's answer: {seen:?}");
    let n = ops(&log).len();
    assert_eq!(d.screen_to_act_on().unwrap().seq, Some(4));
    assert_eq!(ops(&log).len(), n, "the settle's screen is kept: {:?}", ops(&log));
}

#[test]
fn a_hide_keyboard_the_agent_saw_through_settles_with_100_ms_quiet() {
    // r4 M101: hideKeyboard returns once the agent has seen the keyboard go (or nothing closes
    // it), so the settle after it waits 100 ms of nothing changing (typing's), not 300: in round
    // 3's trace (45546137048) the 83 settles after hideKeyboard took ~410 ms each, most of it
    // that window. A change after it is still waited out as ever.
    let _one = serial();
    let (mut d, log) = device("hidequiet", Duration::ZERO, |req| match req["op"].as_str() {
        Some("settle") => r#"{"ok":true,"changed":false,"timedOut":false}"#.to_string(),
        _ => ok(req),
    });
    d.hide_keyboard_and_settle(Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    let seen = log.lock().unwrap().clone();
    let settle = seen.iter().find(|s| s.req["op"] == "settle").expect("a settle");
    assert_eq!(settle.req["nochange"], 100, "{:?}", settle.req);
    assert_eq!(settle.req["timeout"], 10000, "{:?}", settle.req);
}

#[test]
fn hide_keyboard_takes_the_agents_account_of_its_time() {
    // R7-M-01: the agent answers hideKeyboard with where its time went; the host takes the
    // answer whether it says anything or not (it is printed only with VIRTUOSO_IOS_TRACE), on
    // its own and with the settle in the same write.
    let _one = serial();
    let (mut d, log) = device("hidetrace", Duration::ZERO, |req| match req["op"].as_str() {
        Some("hideKeyboard") => r#"{"ok":true,"trace":"look 40 ms, tap 610 ms gone"}"#.to_string(),
        Some("settle") => r#"{"ok":true,"changed":false,"timedOut":false}"#.to_string(),
        _ => ok(req),
    });
    d.hide_keyboard().unwrap();
    d.hide_keyboard_and_settle(Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    assert_eq!(ops(&log), vec!["info", "hideKeyboard", "hideKeyboard", "settle"]);
}

/// A screen with a focused field, and the keyboard up or not.
fn typing(seq: u64, keyboard: bool) -> String {
    let kb = if keyboard { r#",{"d":1,"w":1,"k":"Keyboard","b":[0,500,390,844]}"# } else { "" };
    format!(
        r#"{{"ok":true,"seq":{seq},"changed":true,"timedOut":false,"windows":[{{"pkg":"com.app","type":1}},{{"pkg":"com.app","type":2}}],"nodes":[{{"d":0,"k":"Application","b":[0,0,390,844]}},{{"d":1,"k":"TextField","f":166,"b":[20,100,370,140]}}{kb}]}}"#
    )
}

#[test]
fn hide_keyboards_wait_for_a_keyboard_looks_at_the_screen_kept_first() {
    // inputText's settle has just ended on a screen with the keyboard up: hideKeyboard's wait
    // for one coming up needs no read of its own.
    use std::sync::atomic::{AtomicBool, Ordering};
    use virtuoso::device::Act;
    let _one = serial();
    let up = Arc::new(AtomicBool::new(true));
    let shows = up.clone();
    let (mut d, log) = device("kbkept", Duration::ZERO, move |req| match req["op"].as_str() {
        Some("settle") | Some("screen") => typing(5, shows.load(Ordering::Relaxed)),
        _ => ok(req),
    });
    d.act_and_settle(Act::Type("hi"), Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    let n = ops(&log).len();
    d.await_keyboard(Duration::from_millis(500), Duration::from_millis(10)).unwrap();
    assert_eq!(ops(&log).len(), n, "{:?}", ops(&log));
    // A focused field with no keyboard yet: waited for, by reads.
    up.store(false, Ordering::Relaxed);
    d.act_and_settle(Act::Type("hi"), Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    let n = ops(&log).len();
    d.await_keyboard(Duration::from_millis(100), Duration::from_millis(10)).unwrap();
    assert!(ops(&log)[n..].iter().any(|op| op == "screen"), "{:?}", ops(&log));
}

#[test]
fn a_link_into_the_app_and_its_settle_go_in_one_write() {
    // openLink into the flow's app: the agent's openURL and the runner's settle in one write.
    let _one = serial();
    let (mut d, log) = device("linksettle", Duration::from_millis(20), |req| match req["op"].as_str() {
        Some("settle") => r#"{"ok":true,"changed":true,"timedOut":false}"#.to_string(),
        _ => ok(req),
    });
    let s = d.open_link_and_settle("app://deep", Some("com.app"), false, Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    assert!(s.changed);
    let seen = log.lock().unwrap().clone();
    assert_eq!(ops(&log), vec!["info", "openURL", "settle"]);
    assert!(seen[1].next_waiting, "the settle came only after openURL's answer: {seen:?}");
}

#[test]
fn a_link_into_the_app_by_xctest_cannot_prompt_and_one_by_simctl_can() {
    // H03 (M058): XCTest's open takes a link straight into the flow's app, with no "Open in"
    // prompt; `simctl openurl` (a web link, one for the browser, or with no app) can ask.
    let _one = serial();
    let (mut d, _) = device("linkprompt", Duration::ZERO, |req| match req["op"].as_str() {
        Some("settle") => r#"{"ok":true,"changed":true,"timedOut":false}"#.to_string(),
        Some("front") => r#"{"ok":true,"app":"com.apple.mobilesafari"}"#.to_string(),
        _ => ok(req),
    });
    assert!(!d.link_cannot_prompt(), "no link yet");
    d.open_link_and_settle("app://deep", Some("com.app"), false, Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    assert!(d.link_cannot_prompt());
    d.open_link("app://deep", Some("com.app"), true).unwrap();
    assert!(!d.link_cannot_prompt(), "a link for the browser goes by simctl");
    d.open_link("app://deep", Some("com.app"), false).unwrap();
    assert!(d.link_cannot_prompt(), "open_link alone, into the app");
    d.open_link_and_settle("https://example.com", Some("com.app"), false, Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    assert!(!d.link_cannot_prompt(), "a web link goes by simctl");
}

#[test]
fn a_links_open_time_from_the_agent_is_kept_for_the_trace() {
    // R15-I-02: the agent's time inside XCTest's open(url) goes on the `openURL + settle` trace
    // line. The requests are as before: openURL, then the settle, in one write.
    let _one = serial();
    let (mut d, log) = device("linkopenms", Duration::ZERO, |req| match req["op"].as_str() {
        Some("openURL") => r#"{"ok":true,"openMs":1050}"#.to_string(),
        Some("settle") => r#"{"ok":true,"changed":true,"timedOut":false}"#.to_string(),
        _ => ok(req),
    });
    assert_eq!(d.last_open_ms(), None, "nothing opened yet");
    d.open_link_and_settle("app://deep", Some("com.app"), false, Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    assert_eq!(d.last_open_ms(), Some(1050));
    assert_eq!(ops(&log), vec!["info", "openURL", "settle"]);
    // An action with no open time of its own forgets the last one.
    d.hide_keyboard_and_settle(Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    assert_eq!(d.last_open_ms(), None);
}

#[test]
fn a_link_opened_by_an_older_agent_has_no_open_time() {
    // An agent from before R15-I-02 answers openURL with `ok` alone: the link and its settle go
    // as ever, with no open time.
    let _one = serial();
    let (mut d, log) = device("linkold", Duration::ZERO, |req| match req["op"].as_str() {
        Some("settle") => r#"{"ok":true,"changed":true,"timedOut":false}"#.to_string(),
        _ => ok(req),
    });
    let s = d.open_link_and_settle("app://deep", Some("com.app"), false, Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    assert!(s.changed);
    assert_eq!(d.last_open_ms(), None);
    assert_eq!(ops(&log), vec!["info", "openURL", "settle"]);
}

#[test]
fn a_checked_tap_and_its_settle_go_in_one_request() {
    // tapOn's tap on a screen unchanged since the lookup: the agent settles right after a tap
    // that went in, in the same request; one that did not go in brings the screen back, and no
    // settle follows it.
    let _one = serial();
    let (mut d, log) = device("tapsettle", Duration::ZERO, |req| match req["op"].as_str() {
        Some("screen") => front("com.app", 3),
        Some("tap") if req["ifSeq"] == 3 => r#"{"ok":true,"tapped":true,"busy":true,"changed":true,"timedOut":false,"seq":8,"windows":[{"pkg":"com.app","type":1}],"nodes":[{"d":0,"k":"Application","b":[0,0,390,844]}]}"#.to_string(),
        Some("tap") => r#"{"ok":true,"tapped":false,"seq":5,"windows":[{"pkg":"com.app","type":1}],"nodes":[{"d":0,"k":"Application","b":[0,0,390,844]}]}"#.to_string(),
        _ => ok(req),
    });
    let s = d.fresh_screen().unwrap();
    let settled = d.tap_if_unchanged_and_settle(&s, 5, 5, Duration::from_millis(300), Duration::from_secs(10)).unwrap().expect("tapped");
    assert!(settled.changed);
    assert!(d.touched_while_busy());
    assert_eq!(ops(&log), vec!["info", "screen", "tap"]);
    let tap = log.lock().unwrap()[2].req.clone();
    assert_eq!((tap["settle"]["nochange"].as_u64(), tap["settle"]["ifNot"].as_u64()), (Some(300), Some(3)), "{tap}");
    // The settle's screen, kept for the next look.
    assert_eq!(d.screen_to_act_on().unwrap().seq, Some(8));
    assert_eq!(ops(&log).len(), 3, "{:?}", ops(&log));
    // Not the lookup's screen: not tapped, and no settle.
    let mut other = s.clone();
    other.seq = Some(4);
    let now = d.tap_if_unchanged_and_settle(&other, 5, 5, Duration::from_millis(300), Duration::from_secs(10)).unwrap().expect_err("untapped");
    assert_eq!(now.seq, Some(5));
    assert_eq!(ops(&log).last().map(String::as_str), Some("tap"), "{:?}", ops(&log));
}

#[test]
fn a_checked_tap_whose_agent_does_not_settle_gets_its_settle_after() {
    // An agent that answers the tap alone (no `tapped` in its reply): the settle goes next.
    let _one = serial();
    let (mut d, log) = device("tapnosettle", Duration::ZERO, |req| match req["op"].as_str() {
        Some("screen") => front("com.app", 3),
        Some("tap") => r#"{"ok":true,"busy":false}"#.to_string(),
        Some("settle") => r#"{"ok":true,"changed":true,"timedOut":false}"#.to_string(),
        _ => ok(req),
    });
    let s = d.fresh_screen().unwrap();
    let settled = d.tap_if_unchanged_and_settle(&s, 5, 5, Duration::from_millis(300), Duration::from_secs(10)).unwrap().expect("tapped");
    assert!(settled.changed);
    assert_eq!(ops(&log), vec!["info", "screen", "tap", "settle"]);
}

/// The arguments the agent was asked to launch `com.app` with (a launch that brings it back).
fn launch_args(fast: bool, flow_args: &[(&str, &str)]) -> Vec<String> {
    use virtuoso::device::LaunchOptions;
    let (mut d, log) = device(&format!("anim{fast}{}", flow_args.len()), Duration::ZERO, ok);
    let o = LaunchOptions { stop_app: false, fast_animations: fast, arguments: flow_args.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), ..Default::default() };
    d.launch_app("com.app", &o).unwrap();
    let seen = log.lock().unwrap();
    let launch = seen.iter().find(|s| s.req["op"] == "launch").expect("a launch");
    launch.req["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap().to_string()).collect()
}

#[test]
fn an_app_runs_its_animations_faster_unless_they_are_kept() {
    // As Android's animations are turned off: UIKit's transitions and the keyboard's run at a
    // tenth of their length. `--keep-animations` launches the app as it is.
    let _one = serial();
    assert_eq!(launch_args(true, &[]), vec!["-UIAnimationDragCoefficient", "0.1"]);
    assert_eq!(launch_args(false, &[]), Vec::<String>::new());
}

#[test]
fn a_flows_own_animation_speed_wins() {
    let _one = serial();
    let args = launch_args(true, &[("UIAnimationDragCoefficient", "1"), ("mode", "test")]);
    assert_eq!(args, vec!["-UIAnimationDragCoefficient", "1", "-mode", "test"]);
}

#[test]
fn a_settle_before_a_step_that_waits_for_a_text_ends_once_it_shows() {
    // As on Android: the agent ends the settle once the screen shows the next step's text (the
    // step's own lookup still decides), not after the screen has held still too.
    let _one = serial();
    let (mut d, log) = device("until", Duration::ZERO, |req| match req["op"].as_str() {
        Some("settle") => r#"{"ok":true,"changed":true,"timedOut":false}"#.to_string(),
        _ => ok(req),
    });
    d.next_step_expects(Some("Order placed"));
    d.settle(Duration::from_millis(300), Duration::from_secs(5)).unwrap();
    d.act_and_settle(virtuoso::device::Act::Tap(10, 10), Duration::from_millis(300), Duration::from_secs(5)).unwrap();
    d.next_step_expects(None);
    d.settle(Duration::from_millis(300), Duration::from_secs(5)).unwrap();
    let settles: Vec<Value> = log.lock().unwrap().iter().filter(|s| s.req["op"] == "settle").map(|s| s.req["until"].clone()).collect();
    assert_eq!(settles, vec![Value::from("Order placed"), Value::from("Order placed"), Value::Null]);
}

#[test]
fn a_settle_before_a_step_that_waits_for_an_id_ends_once_it_shows() {
    // The guest tap before `extendedWaitUntil: id: tab-home`: the agent is told the id, alongside
    // any text, in every settle (a checked tap's too), and ends the settle once an element with
    // it shows. Told none, it sends none.
    let _one = serial();
    let (mut d, log) = device("untilid", Duration::ZERO, |req| match req["op"].as_str() {
        Some("screen") => front("com.app", 3),
        Some("settle") => r#"{"ok":true,"changed":true,"timedOut":false}"#.to_string(),
        Some("tap") if req["ifSeq"] == 3 => r#"{"ok":true,"tapped":true,"busy":false,"changed":true,"timedOut":false,"seq":8,"windows":[{"pkg":"com.app","type":1}],"nodes":[{"d":0,"k":"Application","b":[0,0,390,844]}]}"#.to_string(),
        _ => ok(req),
    });
    let (quiet, timeout) = (Duration::from_millis(300), Duration::from_secs(5));
    let s = d.fresh_screen().unwrap();
    d.next_step_expects_id(Some("tab-home"));
    d.tap_if_unchanged_and_settle(&s, 5, 5, quiet, timeout).unwrap().expect("tapped");
    d.settle(quiet, timeout).unwrap();
    d.next_step_expects(Some("Alex"));
    d.next_step_expects_id(Some("profile-name"));
    d.act_and_settle(virtuoso::device::Act::Tap(10, 10), quiet, timeout).unwrap();
    d.next_step_expects(None);
    d.next_step_expects_id(None);
    d.settle(quiet, timeout).unwrap();
    let settles: Vec<(Value, Value)> = log
        .lock()
        .unwrap()
        .iter()
        .filter_map(|s| match s.req["op"].as_str() {
            Some("settle") => Some(&s.req),
            Some("tap") => s.req.get("settle"),
            _ => None,
        })
        .map(|r| (r["untilId"].clone(), r["until"].clone()))
        .collect();
    let want = vec![
        (Value::from("tab-home"), Value::Null),
        (Value::from("tab-home"), Value::Null),
        (Value::from("profile-name"), Value::from("Alex")),
        (Value::Null, Value::Null),
    ];
    assert_eq!(settles, want);
}

#[test]
fn a_link_into_the_app_settles_with_no_quiet_wait_of_its_own() {
    // XCTest's open(url) returns once the app is active and idle: a screen the link already
    // drew is settled on at once, not after 300 ms more of nothing changing. A change still
    // waits for the screen to hold still.
    let _one = serial();
    let (mut d, log) = device("linknochange", Duration::ZERO, |req| match req["op"].as_str() {
        Some("settle") => r#"{"ok":true,"changed":false,"timedOut":false}"#.to_string(),
        _ => ok(req),
    });
    d.open_link_and_settle("app://deep", Some("com.app"), false, Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    let seen = log.lock().unwrap().clone();
    let settle = seen.iter().find(|s| s.req["op"] == "settle").expect("a settle");
    assert_eq!(settle.req["nochange"], 0, "{:?}", settle.req);
}

#[test]
fn a_tap_with_typing_next_asks_its_settle_to_end_once_a_field_has_the_keyboard() {
    use virtuoso::device::Act;
    // The typing waits for a focused field itself: the tap's settle need not wait out the
    // keyboard sliding in too (as on Android). Without typing next, the settle is as before.
    let _s = serial();
    let (mut d, log) = device("focus", Duration::ZERO, |r| if r["op"] == "settle" { r#"{"ok":true,"changed":true,"timedOut":false}"#.to_string() } else { r#"{"ok":true}"#.to_string() });
    d.next_step_types(true);
    d.act_and_settle(Act::Tap(5, 5), Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    d.next_step_types(false);
    d.act_and_settle(Act::Tap(5, 5), Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    let settles: Vec<Value> = log.lock().unwrap().iter().filter(|s| s.req["op"] == "settle").map(|s| s.req.clone()).collect();
    assert_eq!(settles.len(), 2, "{settles:?}");
    assert_eq!(settles[0]["focus"], true, "{settles:?}");
    assert!(settles[1].get("focus").is_none(), "{settles:?}");
}

/// A read of an Apple app's list (`com.apple.Preferences`) numbered `seq`, its one row `row`.
fn rows(seq: u64, changed: bool, timed_out: bool, row: &str) -> String {
    format!(
        r#"{{"ok":true,"seq":{seq},"changed":{changed},"timedOut":{timed_out},"windows":[{{"pkg":"com.apple.Preferences","type":1}}],"nodes":[{{"d":0,"k":"Application","b":[0,0,390,844]}},{{"d":1,"k":"Button","t":"{row}","b":[20,280,374,332]}}]}}"#
    )
}

/// `app` launched (by the do-nothing simctl) with the permissions named, so no default grant.
fn launched_app(d: &mut IosDevice, app: &str) {
    use virtuoso::device::LaunchOptions;
    let o = LaunchOptions { stop_app: true, permissions: vec![("location".into(), "allow".into())], ..Default::default() };
    d.launch_app(app, &o).unwrap();
}

/// A stand-in Settings: the launch's read shows General where the row that comes in later
/// will be; the n-th settle is answered `settle(n)`.
fn settings(name: &str, settle: impl Fn(u64) -> String + Send + 'static) -> (IosDevice, Log) {
    let n = std::sync::atomic::AtomicU64::new(0);
    device(name, Duration::ZERO, move |req| match req["op"].as_str() {
        Some("screen") => rows(1, false, false, "General"),
        Some("settle") => settle(n.fetch_add(1, std::sync::atomic::Ordering::Relaxed)),
        _ => ok(req),
    })
}

#[test]
fn a_tap_after_launching_an_apple_app_looks_once_its_rows_stop_changing() {
    // iOS 26's Settings adds rows a moment after a cleared launch (the "Ready for Apple
    // Intelligence" follow-up, above General): a tap aimed by the launch's read lands on the
    // row that came in. An Apple app's first look to act on waits for its rows to hold still.
    let _one = serial();
    let (mut d, log) = settings("rows", |n| rows(2, n == 0, false, "Ready for Apple Intelligence"));
    launched_app(&mut d, "com.apple.Preferences");
    let s = d.screen_to_act_on().unwrap();
    assert_eq!(ops(&log), vec!["info", "launched", "screen", "settle", "settle"]);
    assert!(s.elements.iter().any(|e| e.text == "Ready for Apple Intelligence"), "the screen the rows stopped on: {:?}", s.elements);
    let seen = log.lock().unwrap().clone();
    // The launch's wait still goes with its read; the settles are plain ones (no typing next,
    // no text to end on).
    assert!(seen[1].next_waiting, "{seen:?}");
    for s in &seen[3..] {
        assert_eq!(s.req["nochange"], 300, "{:?}", s.req);
        assert!(s.req.get("until").is_none() && s.req.get("focus").is_none(), "{:?}", s.req);
    }
    // Once: the next look to act on is the usual one.
    d.screen_to_act_on().unwrap();
    assert_eq!(ops(&log).iter().filter(|op| *op == "settle").count(), 2, "{:?}", ops(&log));
}

#[test]
fn a_tap_after_launching_another_app_looks_at_once() {
    // A third-party app's first look is the launch's read, as before: its flow's own lookups
    // wait for what it draws.
    let _one = serial();
    let (mut d, log) = device("rowsother", Duration::ZERO, |req| match req["op"].as_str() {
        Some("screen") => front("com.app", 1),
        _ => ok(req),
    });
    launched_app(&mut d, "com.app");
    d.screen_to_act_on().unwrap();
    assert_eq!(ops(&log), vec!["info", "launched", "screen"]);
}

#[test]
fn an_assertion_after_launching_an_apple_app_does_not_wait_for_its_rows() {
    // A check aims at nothing: it reads at once (assertions and launch keep their times). A
    // look to act on after it still waits for the rows.
    let _one = serial();
    let (mut d, log) = settings("rowsassert", |_| rows(2, false, false, "General"));
    launched_app(&mut d, "com.apple.Preferences");
    d.screen().unwrap();
    assert_eq!(ops(&log), vec!["info", "launched", "screen"]);
    d.screen_to_act_on().unwrap();
    assert_eq!(ops(&log), vec!["info", "launched", "screen", "screen", "settle"]);
}

#[test]
fn an_action_after_launching_an_apple_app_ends_the_wait_for_its_rows() {
    // A swipe or a tap at a point has its own settle: the look after it acts on that.
    let _one = serial();
    let (mut d, log) = settings("rowsaction", |_| rows(2, false, false, "General"));
    launched_app(&mut d, "com.apple.Preferences");
    d.tap(5, 5).unwrap();
    d.screen_to_act_on().unwrap();
    assert_eq!(ops(&log), vec!["info", "launched", "tap", "screen"]);
}

#[test]
fn the_wait_for_an_apple_apps_rows_is_bounded() {
    // Rows that never stop changing (or a settle that timed out) do not hold the flow: it goes
    // on with the last screen read, as it would have without the wait.
    let _one = serial();
    let (mut d, log) = settings("rowsbound", |n| rows(2 + n, true, false, "Moving"));
    launched_app(&mut d, "com.apple.Preferences");
    d.screen_to_act_on().unwrap();
    let settles = ops(&log).iter().filter(|op| *op == "settle").count();
    assert!((2..=6).contains(&settles), "{:?}", ops(&log));
    let (mut d, log) = settings("rowstimeout", |_| rows(2, true, true, "Moving"));
    launched_app(&mut d, "com.apple.Preferences");
    d.screen_to_act_on().unwrap();
    assert_eq!(ops(&log).iter().filter(|op| *op == "settle").count(), 1, "{:?}", ops(&log));
}

#[test]
fn a_slow_launch_read_of_an_apple_app_is_still_followed_by_the_wait_for_its_rows() {
    // On macos-26 the launch's read (the launch's wait with it) took 5-11 s: the rows' wait,
    // timed from before that read, had no time left and made no settle at all (the trace's
    // "rows: 0 settles"), so a row that came in later still moved the list. Its time starts
    // once the read is in.
    let _one = serial();
    let n = std::sync::atomic::AtomicU64::new(0);
    let (mut d, log) = device("rowsslow", Duration::ZERO, move |req| match req["op"].as_str() {
        Some("screen") => {
            std::thread::sleep(Duration::from_millis(3200));
            rows(1, false, false, "General")
        }
        Some("settle") => rows(2, n.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0, false, "Ready for Apple Intelligence"),
        _ => ok(req),
    });
    launched_app(&mut d, "com.apple.Preferences");
    let s = d.screen_to_act_on().unwrap();
    assert_eq!(ops(&log), vec!["info", "launched", "screen", "settle", "settle"]);
    assert!(s.elements.iter().any(|e| e.text == "Ready for Apple Intelligence"), "{:?}", s.elements);
}

/// The times of the stand-in's screen reads, each answered with a new tree: `blank` one with
/// nothing named in it (a React Native app before its first render), else one with a text.
fn polled(name: &str, blank: bool) -> Vec<Duration> {
    let _one = serial();
    let times: Arc<Mutex<Vec<Instant>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = times.clone();
    let n = std::sync::atomic::AtomicU64::new(1);
    let (mut d, _) = device(name, Duration::ZERO, move |req| match req["op"].as_str() {
        Some("screen") => {
            seen.lock().unwrap().push(Instant::now());
            let seq = n.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let text = if blank { "" } else { r#","t":"Welcome""# };
            format!(r#"{{"ok":true,"seq":{seq},"windows":[{{"pkg":"com.app","type":1}}],"nodes":[{{"d":0,"k":"Application","b":[0,0,390,844]}},{{"d":1,"k":"Other","b":[0,0,390,844]{text}}}]}}"#)
        }
        _ => ok(req),
    });
    launched(&mut d);
    let mut s = d.screen().unwrap();
    for _ in 0..5 {
        s = d.screen_after_change(s, Duration::from_secs(1)).unwrap();
    }
    let t = times.lock().unwrap().clone();
    t.windows(2).map(|w| w[1] - w[0]).collect()
}

#[test]
fn a_wait_on_a_blank_launch_screen_polls_at_most_every_60_ms() {
    // r4 M057: after a launch the look loop read a React Native app still blank ~13 times
    // (round 3's trace, 45546137048), a snapshot every 10 ms or so beside the app's JavaScript
    // starting on a 3-core runner. A screen with nothing named on it is read again 60 ms on.
    let gaps = polled("blankpoll", true);
    assert_eq!(gaps.len(), 5, "{gaps:?}");
    assert!(gaps.iter().all(|g| *g >= Duration::from_millis(55)), "reads of a blank screen came {gaps:?} apart");
}

#[test]
fn a_wait_on_a_screen_with_content_still_polls_quickly() {
    // Only a blank screen is read more slowly: a wait for an element on a drawn screen keeps
    // its pace.
    let gaps = polled("contentpoll", false);
    assert!(gaps.iter().all(|g| *g < Duration::from_millis(45)), "reads came {gaps:?} apart");
}

#[test]
fn the_agents_trace_of_the_last_read_is_kept() {
    // What the agent says of a read or a settle (where its time went, a system alert looked
    // for) is kept until the next one, for the tests and VIRTUOSO_IOS_TRACE.
    use virtuoso::device::Act;
    let _one = serial();
    let (mut d, _) = device("keeptrace", Duration::ZERO, |req| match req["op"].as_str() {
        Some("screen") => r#"{"ok":true,"seq":1,"trace":"front 1 ms, 1 snapshots 9 ms (1 trimmed), walks 0 ms, 1 alert query","windows":[{"pkg":"com.app","type":1}],"nodes":[{"d":0,"k":"Application","b":[0,0,390,844]}]}"#.to_string(),
        Some("settle") => r#"{"ok":true,"changed":true,"timedOut":false,"trace":"front 2 ms"}"#.to_string(),
        _ => ok(req),
    });
    assert_eq!(d.agent_trace(), "", "nothing read yet");
    launched(&mut d);
    d.fresh_screen().unwrap();
    assert!(d.agent_trace().ends_with("1 alert query"), "{}", d.agent_trace());
    d.act_and_settle(Act::Tap(5, 5), Duration::from_millis(300), Duration::from_secs(10)).unwrap();
    assert_eq!(d.agent_trace(), "front 2 ms");
}

#[test]
fn a_probe_goes_to_the_agent_as_it_is_and_its_answer_comes_back() {
    // A diagnostic's own request (r4 P10's axParameters), for the device tests' probes; the
    // agent's error is the probe's.
    let _one = serial();
    let (mut d, log) = device("probe", Duration::ZERO, |req| match req["op"].as_str() {
        Some("axParameters") => r#"{"ok":true,"parameters":"{maxDepth = 2147483647;}"}"#.to_string(),
        _ => r#"{"ok":false,"error":"unknown op"}"#.to_string(),
    });
    let r = d.probe(serde_json::json!({"op": "axParameters"})).unwrap();
    assert_eq!(r["parameters"], "{maxDepth = 2147483647;}");
    assert_eq!(ops(&log), vec!["info", "axParameters"]);
    assert!(d.probe(serde_json::json!({"op": "nothing"})).is_err());
}

#[test]
fn clearing_an_apps_data_stops_it_by_simctl_unless_it_is_known_to_have_no_process() {
    // clearState stops the app first; an app known to have no process (a Mac's process table
    // says, once the app's bundle is known) is not stopped by simctl. Here nothing is known:
    // the stand-in simctl names no bundle, and only a Mac has the table.
    let _one = serial();
    let (mut d, _) = device("clear-stop", Duration::ZERO, ok);
    let udid = d.id();
    let app = "dev.virtuoso.host.clear";
    let data = tempfile::tempdir().unwrap();
    virtuoso::ios::remember_container(&udid, app, data.path());
    // No bundle remembered: looked up beside the stop (it finds none here).
    let n = simctl_runs();
    d.clear_state(app).unwrap();
    assert_eq!(simctl_runs(), n + 2, "the stop, and the bundle's lookup");
    assert_eq!(virtuoso::ios::remembered_bundle(&udid, app), None);
    // A bundle remembered, outside the simulator's own folder: stopped, with no lookup.
    let bundle = tempfile::tempdir().unwrap();
    virtuoso::ios::remember_bundle(&udid, app, bundle.path());
    let n = simctl_runs();
    d.clear_state(app).unwrap();
    assert_eq!(simctl_runs(), n + 1, "the stop alone");
    for note in ["container", "bundle"] {
        let _ = std::fs::remove_file(std::env::temp_dir().join(format!("virtuoso-ios-{note}-{udid}-{app}")));
    }
}

#[test]
fn clearing_an_app_whose_data_folder_is_not_known_looks_it_up_beside_the_stop_and_a_blank_answer_clears_nothing() {
    // No data folder remembered: simctl is asked for it while the app stops. The stand-in
    // simctl answers nothing, which names no folder: the clear fails rather than clear the
    // folders of that name wherever it runs.
    let _one = serial();
    let (mut d, _) = device("clear-lookup", Duration::ZERO, ok);
    let udid = d.id();
    let app = "dev.virtuoso.host.clear-lookup";
    let n = simctl_runs();
    let err = d.clear_state(app).unwrap_err();
    assert!(err.to_string().contains("no data folder"), "{err}");
    assert_eq!(simctl_runs(), n + 3, "the data folder's lookup, the stop, and the bundle's lookup");
    for note in ["container", "bundle"] {
        let _ = std::fs::remove_file(std::env::temp_dir().join(format!("virtuoso-ios-{note}-{udid}-{app}")));
    }
}

#[test]
fn clearing_an_apple_system_app_with_no_data_folder_stops_it_and_clears_nothing() {
    // Apple's own apps (Settings) have no data container: simctl names none for them, on a
    // real simulator as here. clearState still stops the app, and clears no folder: it neither
    // fails (iOS 26's Settings flows clear its state) nor clears the working folder's.
    let _one = serial();
    let (mut d, _) = device("clear-system", Duration::ZERO, ok);
    let udid = d.id();
    let app = "com.apple.Preferences";
    let work = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(work.path().join("Documents")).unwrap();
    std::fs::write(work.path().join("Documents").join("keep"), "kept").unwrap();
    let was = std::env::current_dir().unwrap();
    std::env::set_current_dir(work.path()).unwrap();
    let n = simctl_runs();
    let r = d.clear_state(app);
    std::env::set_current_dir(was).unwrap();
    r.unwrap();
    assert_eq!(simctl_runs(), n + 3, "the data folder's lookup, the stop, and the bundle's lookup");
    assert!(work.path().join("Documents").join("keep").exists(), "the working folder's Documents was cleared");
    assert_eq!(virtuoso::ios::remembered_container(&udid, app), None, "no folder is remembered");
    for note in ["container", "bundle"] {
        let _ = std::fs::remove_file(std::env::temp_dir().join(format!("virtuoso-ios-{note}-{udid}-{app}")));
    }
}

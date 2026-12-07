//! Tests against a real Firefox: run with VIRTUOSO_WEB=1 (and VIRTUOSO_FIREFOX=<path> where
//! Firefox is not installed in the usual place). Without it they pass without running.

use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use virtuoso::firefox::{find_firefox, Firefox};

fn firefox() -> Option<std::path::PathBuf> {
    if std::env::var("VIRTUOSO_WEB").is_err() {
        return None;
    }
    Some(find_firefox().expect("Firefox, for VIRTUOSO_WEB"))
}

/// A server on a free port that answers every request with `page`: its base URL.
fn serve(page: &'static str) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            std::thread::spawn(move || {
                let mut r = BufReader::new(s.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                }
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

#[test]
fn a_page_opened_in_firefox_is_read_as_a_screen_and_tapped() {
    use virtuoso::device::{Device, LaunchOptions};
    let Some(path) = firefox() else { return };
    let mut d = virtuoso::web::WebDevice::launch_firefox(&path, true).unwrap();
    let url = serve("<button onclick=\"this.textContent='Pressed'\" style=\"position:absolute;left:10px;top:10px;width:120px;height:40px\">Press me</button>");
    d.launch_app(&url, &LaunchOptions { clear_state: true, stop_app: true, ..Default::default() }).unwrap();
    let s = d.screen().unwrap();
    let b = s.elements.iter().find(|e| e.text == "Press me").unwrap_or_else(|| panic!("the button on the screen: {:?}", s.elements.iter().map(|e| &e.text).collect::<Vec<_>>()));
    let (x, y) = ((b.bounds.left + b.bounds.right) / 2, (b.bounds.top + b.bounds.bottom) / 2);
    d.tap(x, y).unwrap();
    d.settle(std::time::Duration::from_millis(10), std::time::Duration::from_secs(5)).unwrap();
    let s = d.screen().unwrap();
    assert!(s.elements.iter().any(|e| e.text == "Pressed"), "{:?}", s.elements.iter().map(|e| &e.text).collect::<Vec<_>>());
}

#[test]
fn the_device_firefox_is_a_firefox() {
    // `--device firefox` on the web: the Firefox found where virtuoso looks (or VIRTUOSO_FIREFOX).
    use virtuoso::device::Device;
    if firefox().is_none() {
        return;
    }
    let mut d = virtuoso::web::connect("firefox").unwrap();
    d.launch_app(&serve("<title>t</title>"), &virtuoso::device::LaunchOptions::default()).unwrap();
    assert_eq!(d.evaluate("navigator.userAgent.includes('Firefox/')").unwrap(), json!(true));
    assert_eq!(d.platform(), "web");
}

#[test]
fn the_device_firefox_emulating_a_pixel_7_is_firefox_for_android_on_its_screen_with_touch() {
    // `--device firefox --emulate pixel-7`: Firefox launched as the phone, as Chrome emulates it.
    use virtuoso::device::Device;
    if firefox().is_none() {
        return;
    }
    let phone = virtuoso::web::emulation("pixel-7").unwrap();
    let mut d = virtuoso::web::connect_as("firefox", true, Some(phone.clone())).unwrap();
    d.launch_app(&serve("<title>t</title>"), &virtuoso::device::LaunchOptions::default()).unwrap();
    let seen = d.evaluate("[navigator.userAgent, navigator.platform, innerWidth, innerHeight, devicePixelRatio, navigator.maxTouchPoints > 0, matchMedia('(pointer: coarse)').matches]").unwrap();
    assert_eq!(seen, json!([phone.firefox_user_agent, "Linux armv81", 412, 839, 2.625, true, true]));
}

#[test]
fn a_stopped_firefox_leaves_none_of_its_processes_behind() {
    // Each process Firefox starts is ended with it: one left running would hold the profile's
    // files (and pile up over a suite, slowing every later launch).
    let Some(path) = firefox() else { return };
    for _ in 0..3 {
        let b = virtuoso::chrome::Browser::firefox(&path, true).unwrap();
        let profile = b.profile().expect("a launched Firefox's profile").to_path_buf();
        assert!(profile.exists());
        drop(b);
        if cfg!(windows) {
            // Windows leaves the profile for the sweep after the run (as Chrome's): its files let go
            // once every process has ended, which removing it here shows.
            assert!(profile.is_dir(), "{} removed at the stop", profile.display());
            let end = std::time::Instant::now() + std::time::Duration::from_secs(15);
            while std::fs::remove_dir_all(&profile).is_err() && std::time::Instant::now() < end {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
        assert!(!profile.exists(), "the profile is still held after the stop: {}", profile.display());
    }
}

#[test]
fn firefoxes_launched_one_after_another_in_one_process_do_not_pile_up_their_profiles() {
    // A copy of the template is some 40 MB: a suite, or a long session of flows, that launches
    // Firefox after Firefox in one process must not leave every profile for the sweep after it
    // (Windows leaves a stopped one's profile for later). Only the last few are left.
    let Some(path) = firefox() else { return };
    let profiles: Vec<std::path::PathBuf> = (0..5)
        .map(|_| {
            let b = virtuoso::chrome::Browser::firefox(&path, true).unwrap();
            let p = b.profile().expect("a launched Firefox's profile").to_path_buf();
            drop(b);
            p
        })
        .collect();
    let older = &profiles[..profiles.len() - 2];
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while older.iter().any(|p| p.exists()) && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let left: Vec<_> = older.iter().filter(|p| p.exists()).collect();
    assert!(left.is_empty(), "stopped Firefoxes' profiles left behind: {left:?}");
}

#[test]
fn a_launched_firefoxs_profile_is_where_chromes_is() {
    // On Windows in virtuoso's own folder in the temp folder (the one the sweep after the run
    // reads), named as the sweep knows; on Linux in memory (/dev/shm), not on the runner's disk.
    let Some(path) = firefox() else { return };
    let b = virtuoso::chrome::Browser::firefox(&path, true).unwrap();
    let profile = b.profile().unwrap().to_path_buf();
    let name = profile.file_name().unwrap().to_string_lossy().to_string();
    assert!(name.starts_with(&format!("virtuoso-firefox-{}-", std::process::id())), "{name}");
    if cfg!(windows) {
        assert_eq!(profile.parent().unwrap(), std::env::temp_dir().join("virtuoso"));
    } else if cfg!(target_os = "linux") {
        assert_eq!(profile.parent().unwrap(), std::path::Path::new("/dev/shm"), "{}", profile.display());
    }
}

#[test]
fn a_firefox_starts_on_a_copy_of_a_warm_template_that_has_never_been_to_a_page() {
    // A Firefox's first run of a profile (its add-ons database, its start-up cache, its security
    // state) done once per Firefox and preferences, then copied: a launch's profile starts warm.
    let Some(path) = firefox() else { return };
    drop(virtuoso::firefox::start(&path, true, None).unwrap());
    let template = virtuoso::firefox::template_dir(&path, None);
    assert!(template.join(virtuoso::firefox::TEMPLATE_MARK).exists(), "a template made: {}", template.display());
    for kept_out in ["parent.lock", "lock", ".parentlock", "prefs.js", "user.js", "sessionstore.jsonlz4", "sessionstore-backups", "cache2"] {
        assert!(!template.join(kept_out).exists(), "the template keeps no {kept_out} of its own");
    }
    let (process, _) = virtuoso::firefox::start(&path, true, None).unwrap();
    let profile = process.profile().unwrap();
    assert!(profile.join(virtuoso::firefox::TEMPLATE_MARK).exists(), "the profile is a copy of the template");
    assert!(profile.join("user.js").exists(), "with its preferences written over it");
}

#[test]
fn firefoxes_launched_together_each_open_their_session() {
    // Tests run side by side, each with a Firefox of its own: none may hold up another's start.
    let Some(path) = firefox() else { return };
    let started = std::time::Instant::now();
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let path = path.clone();
            std::thread::spawn(move || {
                let t = std::time::Instant::now();
                let r = virtuoso::chrome::Browser::firefox(&path, true).map(|_| ());
                (r.map_err(|e| e.to_string()), t.elapsed())
            })
        })
        .collect();
    for h in handles {
        let (r, took) = h.join().unwrap();
        assert!(r.is_ok(), "a Firefox launched beside three others: {r:?} after {took:?}");
        // (Four Firefoxes starting at once on a busy machine take their time: a hang is what is caught.)
        assert!(took < std::time::Duration::from_secs(45), "a Firefox launched beside three others took {took:?}");
    }
    println!("four Firefoxes launched together in {:?}", started.elapsed());
}

#[test]
fn a_launched_firefox_is_headless_answers_and_opens_a_page() {
    let Some(path) = firefox() else { return };
    let mut f = Firefox::launch(&path, true).unwrap();
    assert_eq!(f.capabilities["moz:headless"], json!(true), "headless: {}", f.capabilities);
    assert_eq!(f.capabilities["browserName"], json!("firefox"), "{}", f.capabilities);
    let tree = f.bidi.call(None, "browsingContext.getTree", json!({})).unwrap();
    let context = tree["contexts"][0]["context"].as_str().expect("a tab").to_string();
    let url = serve("<title>hello</title><p>hi</p>");
    f.bidi.call(None, "browsingContext.navigate", json!({"context": context, "url": url, "wait": "complete"})).unwrap();
    let r = f.bidi.call(None, "script.evaluate", json!({"expression": "document.title", "target": {"context": context}, "awaitPromise": false})).unwrap();
    assert_eq!(r["result"]["value"], json!("hello"), "{r}");
}

#[test]
fn a_launched_firefox_keeps_no_disk_cache_of_the_pages_it_loads() {
    // Its profile is thrown away, so nothing ever reads a disk cache back: the pages it loads are
    // cached in memory alone.
    let Some(path) = firefox() else { return };
    let mut b = virtuoso::chrome::Browser::firefox(&path, true).unwrap();
    let profile = b.profile().unwrap().to_path_buf();
    let tree = b.cdp.call(None, "browsingContext.getTree", json!({})).unwrap();
    let context = tree["contexts"][0]["context"].as_str().expect("a tab").to_string();
    let url = serve("<title>cached</title><p>a page with something to cache</p>");
    for _ in 0..2 {
        b.cdp.call(None, "browsingContext.navigate", json!({"context": context, "url": url, "wait": "complete"})).unwrap();
    }
    let entries = std::fs::read_dir(profile.join("cache2").join("entries")).map(|d| d.count()).unwrap_or(0);
    assert_eq!(entries, 0, "disk cache entries in {}", profile.display());
}

#[test]
fn a_firefox_running_elsewhere_is_driven_over_bidi_from_its_url() {
    // Firefox for Android's way in: a Firefox virtuoso did not start here, its agent's URL known
    // (forwarded from the device). The same session as a launched one's, read as a Firefox.
    let Some(path) = firefox() else { return };
    let (_process, url) = virtuoso::firefox::start(&path, true, None).unwrap();
    let mut b = virtuoso::chrome::Browser::firefox_remote(&format!("{url}/session")).unwrap();
    assert!(b.is_firefox());
    assert!(b.binary().is_none() && b.profile().is_none(), "nothing of it to stop or remove here");
    let tree = b.cdp.call(None, "Target.getTargets", json!({})).unwrap();
    assert!(tree["targetInfos"].as_array().is_some_and(|t| !t.is_empty()), "{tree}");
}

#[test]
fn a_traced_firefox_run_marks_each_phase_of_its_start_and_stop_in_order() {
    // Firefox prints no phases line (a Chrome run does): with VIRTUOSO_DEBUG its start and stop
    // are marked step by step on the error output, each timed from virtuoso's own start, so a
    // run's time outside its flow is accounted for. Untraced, not one line of it.
    let Some(path) = firefox() else { return };
    let url = serve("<title>t</title><p>hello</p>");
    let dir = tempfile::tempdir().unwrap();
    let flow = dir.path().join("flow.yaml");
    std::fs::write(&flow, format!("url: {url}\n---\n- launchApp\n- assertVisible: hello\n")).unwrap();
    let run = |traced: bool| {
        let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_virtuoso"));
        c.args(["--platform", "web", "--device", "firefox", "test", "--no-ansi"]).arg(&flow).env("VIRTUOSO_FIREFOX", &path).env_remove("VIRTUOSO_DEBUG");
        if traced {
            c.env("VIRTUOSO_DEBUG", "1");
        }
        let out = c.output().unwrap();
        assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stderr).to_string()
    };
    let err = run(true);
    let steps: Vec<&str> = err.lines().filter_map(|l| l.strip_prefix("[trace] run +")).collect();
    let mut at = 0;
    for step in ["firefox launch began", "firefox profile ready", "firefox spawned", "firefox listening", "bidi connected", "bidi session.new answered", "bidi subscribed", "device ready", "flow began", "tab opened", "navigation loaded", "flow ended", "close began", "firefox stopped", "closed"] {
        let found = steps[at..].iter().position(|s| s.ends_with(&format!(" ms {step}")) || s.contains(&format!(" ms {step} "))).unwrap_or_else(|| panic!("no {step:?} after {:?} in:\n{err}", steps.get(at.wrapping_sub(1))));
        at += found + 1;
    }
    assert!(!run(false).contains("[trace] run"), "untraced, nothing is marked");
}

/// The screen script as its source has it, read whole in the page.
fn whole_screen_read() -> String {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/web_screen.js")).unwrap();
    format!("JSON.stringify({src})")
}

#[test]
fn a_firefox_page_is_given_the_screen_read_once_and_reads_through_it_as_through_the_whole_script() {
    // Each read calls the read the page was given at its start, none of its source sent and
    // compiled afresh: the same read, quotes, accents and a field's value and all.
    use virtuoso::device::{Device, LaunchOptions};
    let Some(path) = firefox() else { return };
    let mut d = virtuoso::web::WebDevice::launch_firefox(&path, true).unwrap();
    let url = serve("<h1 id=\"t\">It's \"quoted\" \\ caf\u{e9} \u{2014} \u{1f600}</h1><input id=\"f\" value=\"typed &amp; kept\"><button>Go</button>");
    d.launch_app(&url, &LaunchOptions { clear_state: true, stop_app: true, ..Default::default() }).unwrap();
    let given = d.evaluate("window.__virtuoso.screenJson()").unwrap();
    assert!(given.as_str().is_some_and(|s| s.contains("quoted")), "{given}");
    assert_eq!(given, d.evaluate(&whole_screen_read()).unwrap());
    let s = d.screen().unwrap();
    assert!(s.elements.iter().any(|e| e.text == "It's \"quoted\" \\ caf\u{e9} \u{2014} \u{1f600}"), "{:?}", s.elements.iter().map(|e| &e.text).collect::<Vec<_>>());
}

#[test]
fn a_firefox_page_without_the_screen_read_it_was_given_is_read_settled_scrolled_and_waited_on_with_the_whole_script() {
    // A page that took the read it was given away (or a document it never reached) is read as
    // before: with the whole script.
    use virtuoso::device::{Device, LaunchOptions, Lift};
    let Some(path) = firefox() else { return };
    // As a phone: a finger's drag scrolls the page.
    let phone = virtuoso::web::emulation("pixel-7").unwrap();
    let mut d = virtuoso::web::WebDevice::launch_firefox_as(&path, true, Some(phone)).unwrap();
    let mut page = String::from("<script>delete window.__virtuoso.screenJson</script><button id=\"b\" onclick=\"setTimeout(() => this.textContent = 'Pressed', 50)\" style=\"position:fixed;left:10px;top:10px;width:120px;height:40px;z-index:1\">Press me</button><div style=\"height:80px\"></div>");
    for i in 0..80 {
        page.push_str(&format!("<p style=\"height:30px;margin:0\">Row {i}</p>"));
    }
    let url = serve(Box::leak(page.into_boxed_str()));
    d.launch_app(&url, &LaunchOptions { clear_state: true, stop_app: true, ..Default::default() }).unwrap();
    assert_eq!(d.evaluate("typeof window.__virtuoso.screenJson").unwrap(), json!("undefined"), "the page took it away");
    let texts = |s: &virtuoso::screen::ScreenTree| s.elements.iter().map(|e| e.text.clone()).collect::<Vec<_>>();
    let row_0 = |s: &virtuoso::screen::ScreenTree| s.elements.iter().find(|e| e.text == "Row 0").map(|e| e.bounds.top);
    // A read.
    let s = d.screen().unwrap();
    let top = row_0(&s).unwrap_or_else(|| panic!("{:?}", texts(&s)));
    // A settle with a lookup next: the screen it held still on.
    d.tap(60, 30).unwrap();
    d.next_step_reads(true);
    d.settle(std::time::Duration::from_millis(100), std::time::Duration::from_secs(5)).unwrap();
    let s = d.screen().unwrap();
    assert!(texts(&s).iter().any(|t| t == "Pressed"), "{:?}", texts(&s));
    d.next_step_reads(false);
    // A scroll's drag, the screen read where it landed.
    d.swipe((300, 500), (300, 200), 50, Lift::Cancel).unwrap();
    let s = d.screen().unwrap();
    let scrolled = row_0(&s).unwrap_or_else(|| panic!("{:?}", texts(&s)));
    assert!(scrolled < top - 100, "the first row moved up with the page: from {top} to {scrolled}");
    // A wait's look at the page as its next change leaves it.
    d.evaluate("setTimeout(() => document.getElementById('b').textContent = 'Changed', 30)").unwrap();
    let mut s = d.screen().unwrap();
    for _ in 0..20 {
        if texts(&s).iter().any(|t| t == "Changed") {
            break;
        }
        s = d.screen_after_change(s, std::time::Duration::from_millis(200)).unwrap();
    }
    assert!(texts(&s).iter().any(|t| t == "Changed"), "{:?}", texts(&s));
}

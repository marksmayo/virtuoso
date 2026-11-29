//! Tests against Firefox for Android on a device: run with VIRTUOSO_DEVICE=<serial> and
//! VIRTUOSO_ANDROID_BROWSER=org.mozilla.firefox (Firefox installed there). Without them they pass
//! without running.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use virtuoso::device::{Device, LaunchOptions};

/// The device to drive Firefox on, when both are named.
fn device() -> Option<String> {
    let serial = std::env::var("VIRTUOSO_DEVICE").ok()?;
    std::env::var("VIRTUOSO_ANDROID_BROWSER").ok().filter(|p| p.starts_with("org.mozilla."))?;
    Some(serial)
}

/// A server on a free port of this machine that answers every request with `page`: its base URL
/// (the device reaches it through the adb reverse a launch makes).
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

const PAGE: &str = "<!doctype html><meta name=viewport content=\"width=device-width\"><title>On Android</title>\
    <button onclick=\"this.textContent='Pressed'\" style=\"position:absolute;left:20px;top:60px;width:200px;height:60px\">Press me</button>";

fn texts(d: &mut dyn Device) -> Vec<String> {
    d.screen().unwrap().elements.iter().map(|e| e.text.clone()).collect()
}

fn press(d: &mut dyn Device) {
    let s = d.screen().unwrap();
    let b = s.elements.iter().find(|e| e.text == "Press me").unwrap_or_else(|| panic!("the button on the screen: {:?}", s.elements.iter().map(|e| &e.text).collect::<Vec<_>>()));
    d.tap((b.bounds.left + b.bounds.right) / 2, (b.bounds.top + b.bounds.bottom) / 2).unwrap();
    d.settle(std::time::Duration::from_millis(10), std::time::Duration::from_secs(5)).unwrap();
}

#[test]
fn firefox_on_android_reads_a_page_this_machine_serves_and_taps_it() {
    // The first-run screen skipped (it covered the tab: the page had a 0x0 viewport and a tap
    // landed out of bounds), the page reached through adb reverse, and a real tap.
    let Some(serial) = device() else { return };
    let mut d = virtuoso::web::connect_as(&format!("android:{serial}"), true, None).unwrap();
    let url = serve(PAGE);
    d.launch_app(&url, &LaunchOptions { clear_state: true, stop_app: true, ..Default::default() }).unwrap();
    press(&mut d);
    let t = texts(&mut d);
    assert!(t.iter().any(|x| x == "Pressed"), "{t:?}");
}

#[test]
fn firefox_on_android_launches_again_fresh_in_the_same_session() {
    // A flow launches once per run: the second launch is the page anew, the tap undone.
    let Some(serial) = device() else { return };
    let mut d = virtuoso::web::connect_as(&format!("android:{serial}"), true, None).unwrap();
    let url = serve(PAGE);
    let opts = LaunchOptions { clear_state: true, stop_app: true, ..Default::default() };
    d.launch_app(&url, &opts).unwrap();
    press(&mut d);
    d.launch_app(&url, &opts).unwrap();
    let t = texts(&mut d);
    assert!(t.iter().any(|x| x == "Press me") && !t.iter().any(|x| x == "Pressed"), "{t:?}");
}

#[test]
fn firefox_on_android_is_a_new_session_on_each_connect() {
    // Each run starts Firefox afresh (stopped, started on a blank tab): a second connect works
    // after the first one goes, and leaves the device as it found it (no config, no debug app).
    let Some(serial) = device() else { return };
    for _ in 0..2 {
        let mut d = virtuoso::web::connect_as(&format!("android:{serial}"), true, None).unwrap();
        d.launch_app(&serve(PAGE), &LaunchOptions { clear_state: true, stop_app: true, ..Default::default() }).unwrap();
        assert!(texts(&mut d).iter().any(|x| x == "Press me"));
    }
    let adb = virtuoso::android::Adb::new(&serial);
    let left = adb.run(&["shell", "ls /data/local/tmp/"]).unwrap();
    assert!(!left.contains("geckoview-config.yaml"), "{left}");
}

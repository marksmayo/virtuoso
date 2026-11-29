//! `--device android` with Firefox for Android, end to end on this machine: adb is a stand-in that
//! records what it is asked, and answers the start shell by starting a desktop Firefox with the
//! remote agent on the port the GeckoView config names (as Firefox on the device would). Runs with
//! VIRTUOSO_WEB=1 and VIRTUOSO_WEB_BROWSER=firefox (a Firefox here), on Unix; otherwise it passes
//! without running. One test in its own binary: it sets ANDROID_HOME for the process.

#[cfg(unix)]
#[test]
fn firefox_on_android_is_started_by_its_config_forwarded_on_the_same_port_and_driven_over_bidi() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::PermissionsExt;
    use virtuoso::device::{Device, LaunchOptions};

    if std::env::var("VIRTUOSO_WEB").is_err() || !std::env::var("VIRTUOSO_WEB_BROWSER").is_ok_and(|b| b.eq_ignore_ascii_case("firefox")) {
        return;
    }
    let firefox = virtuoso::firefox::find_firefox().expect("Firefox, for VIRTUOSO_WEB_BROWSER=firefox");
    let d = tempfile::tempdir().unwrap();
    let tools = d.path().join("platform-tools");
    std::fs::create_dir(&tools).unwrap();
    let log = d.path().join("adb.log");
    let pid = d.path().join("firefox.pid");
    let profile = d.path().join("profile");
    std::fs::create_dir(&profile).unwrap();
    // The start shell (it writes the config with printf): a Firefox on the port it names.
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{log}'\ncase \"$*\" in\n  *\"shell printf\"*)\n    port=$(printf '%s\\n' \"$*\" | sed -n 's/.*--remote-debugging-port=\\([0-9]*\\).*/\\1/p')\n    '{ff}' --headless --remote-debugging-port=$port -no-remote -profile '{profile}' > /dev/null 2>&1 &\n    echo $! > '{pid}' ;;\nesac\nexit 0\n",
        log = log.display(),
        ff = firefox.display(),
        profile = profile.display(),
        pid = pid.display()
    );
    let adb = tools.join("adb");
    std::fs::write(&adb, script).unwrap();
    std::fs::set_permissions(&adb, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::env::set_var("ANDROID_HOME", d.path());
    std::env::set_var("VIRTUOSO_ANDROID_BROWSER", "org.mozilla.firefox");

    let l = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let page_port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mut r = BufReader::new(s.try_clone().unwrap());
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
            }
            let page = "<title>On a stand-in</title><button>Press me</button>";
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
        }
    });

    let result = std::panic::catch_unwind(|| {
        let mut w = virtuoso::web::connect_as("android:stand-in", true, None).unwrap();
        w.launch_app(&format!("http://127.0.0.1:{page_port}/"), &LaunchOptions { clear_state: true, stop_app: true, ..Default::default() }).unwrap();
        let s = w.screen().unwrap();
        assert!(s.elements.iter().any(|e| e.text == "Press me"), "{:?}", s.elements.iter().map(|e| &e.text).collect::<Vec<_>>());
    });
    let calls = std::fs::read_to_string(&log).unwrap_or_default();
    if let Ok(p) = std::fs::read_to_string(&pid) {
        let _ = std::process::Command::new("kill").arg(p.trim()).status();
    }
    result.unwrap();
    let lines: Vec<&str> = calls.lines().collect();
    // (The log keeps each call on one line: printf, as echo would turn the config's \n into lines.)
    let start = lines.iter().position(|c| c.contains("shell printf")).unwrap_or_else(|| panic!("no start shell: {calls}"));
    let port = lines[start].split("--remote-debugging-port=").nth(1).and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next()).unwrap_or_else(|| panic!("no port: {calls}")).to_string();
    // The agent's port forwarded to the same port here, and the page's port reversed.
    assert!(lines.iter().any(|c| c.ends_with(&format!("forward tcp:{port} tcp:{port}"))), "{calls}");
    assert!(lines.iter().any(|c| c.ends_with(&format!("reverse tcp:{page_port} tcp:{page_port}"))), "{calls}");
    // Gone, the device left as it was found: no config, no debug app, no forward or reverse.
    assert!(lines.iter().any(|c| c.contains("rm -f /data/local/tmp/org.mozilla.firefox-geckoview-config.yaml; am clear-debug-app")), "{calls}");
    assert!(lines.iter().any(|c| c.ends_with(&format!("forward --remove tcp:{port}"))), "{calls}");
}

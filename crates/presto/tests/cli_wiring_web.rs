//! `presto test` on the web, run as a user runs it, with real Chrome (PRESTO_WEB=1, as the other
//! web tests): the reports it writes, the failure it saves, a retry, flow variables and shards.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;

fn enabled() -> bool {
    std::env::var_os("PRESTO_WEB").is_some()
}

/// A page that says "Hello World", on a port of its own.
fn page() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for s in listener.incoming() {
            let Ok(mut s) = s else { continue };
            thread::spawn(move || {
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf);
                let body = "<!doctype html><title>t</title><h1>Hello World</h1>";
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    port
}

fn flow(dir: &Path, name: &str, port: u16, steps: &str) -> PathBuf {
    let f = dir.join(name);
    std::fs::write(&f, format!("url: http://127.0.0.1:{port}/\n---\n- launchApp\n{steps}")).unwrap();
    f
}

fn presto(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_presto")).args(["--platform", "web"]).args(args).output().unwrap()
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = find(&p, name) {
                return Some(f);
            }
        } else if p.file_name().is_some_and(|n| n == name) {
            return Some(p);
        }
    }
    None
}

#[test]
fn each_report_format_is_written_where_asked() {
    if !enabled() {
        return;
    }
    let port = page();
    let d = tempfile::tempdir().unwrap();
    let f = flow(d.path(), "hello.yaml", port, "- assertVisible: Hello World\n");
    let f = f.to_str().unwrap();

    let junit = d.path().join("out").join("r.xml");
    let o = presto(&["test", f, "--format", "junit", "--output", junit.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("Passed") && text(&o).contains("hello ("), "{}", text(&o));
    assert!(std::fs::read_to_string(&junit).unwrap().contains("status=\"SUCCESS\""));

    let html = d.path().join("r.html");
    let o = presto(&["test", f, "--format", "html", "--output", html.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(std::fs::read_to_string(&html).unwrap().to_lowercase().contains("<html"));

    let json = d.path().join("r.json");
    let o = presto(&["test", f, "--format", "json", "--output", json.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&json).unwrap()).unwrap();

    let allure = d.path().join("allure");
    let o = presto(&["test", f, "--format", "allure", "--output", allure.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let names: Vec<String> = std::fs::read_dir(&allure).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert!(names.iter().any(|n| n.ends_with("-result.json")), "{names:?}");

    let none = d.path().join("none.xml");
    let o = presto(&["test", f, "--format", "noop", "--output", none.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(!none.exists(), "noop writes nothing");

    let o = presto(&["test", f, "--format", "bogus"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(text(&o).contains("--format bogus: use junit, html, json, allure or noop"), "{}", text(&o));
}

#[test]
fn a_failing_flow_exits_one_saves_what_the_screen_showed_and_a_retry_says_so() {
    if !enabled() {
        return;
    }
    let port = page();
    let d = tempfile::tempdir().unwrap();
    let f = flow(d.path(), "nope.yaml", port, "- assertVisible: Not on this page\n");
    let debug = d.path().join("debug");
    let o = presto(&["test", f.to_str().unwrap(), "--find-timeout", "300", "--retries", "1", "--debug-output", debug.to_str().unwrap()]);
    let t = text(&o);
    assert_eq!(o.status.code(), Some(1), "{t}");
    assert!(t.contains("Retrying nope (1 of 1)"), "{t}");
    assert!(t.contains("Failed") && t.contains("nope (") && t.contains("1/1 Flow Failed") && t.contains("Debug output:"), "{t}");
    assert!(find(&debug, "failure.png").is_some(), "a screenshot of the failure under {}", debug.display());
    let screen = std::fs::read_to_string(find(&debug, "screen.txt").expect("the screen at the failure")).unwrap();
    assert!(screen.contains("Hello World"), "{screen}");
}

#[test]
fn flow_variables_from_the_command_line_and_the_shard_reach_the_flow() {
    if !enabled() {
        return;
    }
    let port = page();
    let d = tempfile::tempdir().unwrap();
    // `-e` wins over the file's value, and the shard's number is a variable (as in Maestro).
    let env = d.path().join("vars.env");
    std::fs::write(&env, "WHO=Nobody\n").unwrap();
    let a = flow(d.path(), "a.yaml", port, "- assertVisible: Hello ${WHO}\n");
    let o = presto(&["test", a.to_str().unwrap(), "--env-file", env.to_str().unwrap(), "-e", "WHO=World"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    // Two browsers, one flow each: each is told its shard (1 or 2), which the flow checks.
    let b = flow(d.path(), "b.yaml", port, "- assertTrue: ${MAESTRO_SHARD_ID == '1' || MAESTRO_SHARD_ID == '2'}
- assertVisible: Hello World
");
    let c = flow(d.path(), "c.yaml", port, "- assertTrue: ${MAESTRO_SHARD_ID == '1' || MAESTRO_SHARD_ID == '2'}
- assertVisible: Hello World
");
    let o = presto(&["--device", "chrome,chrome", "test", b.to_str().unwrap(), c.to_str().unwrap(), "--shard-split", "2"]);
    let t = text(&o);
    assert_eq!(o.status.code(), Some(0), "{t}");
    assert!(t.contains("Flow b") && t.contains("Flow c") && t.contains("2/2 Flows Passed"), "{t}");
}

#[test]
fn a_step_is_painted_when_the_terminal_may_be_and_a_maestro_variable_reaches_the_flow() {
    if !enabled() {
        return;
    }
    let port = page();
    let d = tempfile::tempdir().unwrap();
    let f = flow(d.path(), "paint.yaml", port, "- assertVisible: Hello ${MAESTRO_WHO}\n");
    // Neither CI nor NO_COLOR is set and --no-ansi is not given: the status word is in colour.
    let o = Command::new(env!("CARGO_BIN_EXE_presto"))
        .args(["--platform", "web", "test", f.to_str().unwrap()])
        .env_remove("CI")
        .env_remove("NO_COLOR")
        .env("MAESTRO_WHO", "World")
        .output()
        .unwrap();
    let t = text(&o);
    assert_eq!(o.status.code(), Some(0), "{t}");
    assert!(t.contains("\x1b[32mCOMPLETED\x1b[0m"), "{t:?}");
    assert!(t.contains("\x1b[32m1/1 Flow Passed"), "{t:?}");
}

/// `presto <args>` against the session whose file is `state`.
fn in_session(state: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_presto")).args(args).env("PRESTO_SESSION_FILE", state).output().unwrap()
}

/// One line sent to the session on `port`, and what it answered (nothing: it closed on us).
fn raw_request(port: u64, line: &str) -> String {
    use std::io::BufRead;
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port as u16)).unwrap();
    writeln!(s, "{line}").unwrap();
    let mut reply = String::new();
    std::io::BufReader::new(&s).read_line(&mut reply).unwrap();
    reply
}

#[test]
fn a_session_on_a_phone_sized_browser_looks_does_logs_saves_and_stops() {
    if !enabled() {
        return;
    }
    let port = page();
    let url = format!("http://127.0.0.1:{port}/");
    let d = tempfile::tempdir().unwrap();
    let state = d.path().join("session.json");
    let o = in_session(&state, &["--platform", "web", "--emulate", "pixel-7", "session", "start", "--app", &url]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("session started for"), "{}", text(&o));

    let o = in_session(&state, &["do", &format!("openLink: {url}"), "assertVisible: Hello World"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("✓ openLink") && text(&o).contains("✓ assertVisible: Hello World"), "{}", text(&o));

    // A step that fails is shown with its error, and the status is 1.
    let o = in_session(&state, &["do", "assertTrue: ${1 == 2}"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("✗ assertTrue"), "{}", text(&o));

    let o = in_session(&state, &["look"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("Hello World"), "{}", text(&o));
    let all = in_session(&state, &["look", "--all"]);
    assert_eq!(all.status.code(), Some(0), "{}", text(&all));
    assert!(text(&all).contains("Hello World"), "{}", text(&all));

    let o = in_session(&state, &["session", "log"]);
    assert!(text(&o).contains("openLink") && text(&o).contains("assertVisible: Hello World"), "{}", text(&o));
    let flow_file = d.path().join("saved").join("flow.yaml");
    let o = in_session(&state, &["session", "save", flow_file.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(std::fs::read_to_string(&flow_file).unwrap().contains("assertVisible: Hello World"));

    // What the session does with requests that are not a user's: a line that is not JSON and a
    // wrong token get no answer, a request it does not know is answered with 2, a ping with 0.
    let st: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&state).unwrap()).unwrap();
    let port = st["port"].as_u64().unwrap();
    let token = st["token"].as_str().unwrap();
    assert_eq!(raw_request(port, "not json"), "");
    assert_eq!(raw_request(port, r#"{"op":"ping","token":"wrong"}"#), "");
    let unknown: serde_json::Value = serde_json::from_str(&raw_request(port, &format!(r#"{{"op":"bogus","token":"{token}"}}"#))).unwrap();
    assert_eq!((unknown["code"].as_u64(), unknown["text"].as_str()), (Some(2), Some("unknown session request bogus")));
    let pong: serde_json::Value = serde_json::from_str(&raw_request(port, &format!(r#"{{"op":"ping","token":"{token}"}}"#))).unwrap();
    assert_eq!(pong["code"].as_u64(), Some(0));
    // A request line over the limit is refused, even a valid one: with a ping inside it, no pong.
    {
        use std::io::{BufRead, Write};
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port as u16)).unwrap();
        let long = format!(r#"{{"op":"ping","token":"{token}","pad":"{}"}}"#, "x".repeat(1_200_000));
        let _ = writeln!(s, "{long}");
        let mut reply = String::new();
        let _ = std::io::BufReader::new(&s).read_line(&mut reply);
        if !reply.is_empty() {
            let r: serde_json::Value = serde_json::from_str(&reply).unwrap();
            assert_eq!((r["code"].as_u64(), r["text"].as_str()), (Some(2), Some("the request is too long")));
        }
    }
    // A line that is not UTF-8 gets no answer either.
    {
        use std::io::{BufRead, Write};
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port as u16)).unwrap();
        s.write_all(b"\xff\xfe\n").unwrap();
        let mut reply = String::new();
        let _ = std::io::BufReader::new(&s).read_line(&mut reply);
        assert_eq!(reply, "");
    }
    let pong: serde_json::Value = serde_json::from_str(&raw_request(port, &format!(r#"{{"op":"ping","token":"{token}"}}"#))).unwrap();
    assert_eq!(pong["code"].as_u64(), Some(0), "the session still answers");

    let o = in_session(&state, &["session", "clear"]);
    assert!(text(&o).contains("cleared"), "{}", text(&o));
    let o = in_session(&state, &["session", "log"]);
    assert!(!text(&o).contains("openLink"), "{}", text(&o));

    let o = in_session(&state, &["session", "stop"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("session stopped"), "{}", text(&o));
    // The serving process removes its file as it ends: waited for by the file going.
    let gone = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while state.exists() && std::time::Instant::now() < gone {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(!state.exists(), "the session's file is removed once it stops");
}

/// `presto --platform web <args>`, waited for at most a minute: what it printed and whether it
/// ended in time (a hang is a failure here, not a stuck test run).
fn presto_bounded(args: &[&str]) -> (Option<i32>, String) {
    use std::io::Read as _;
    let mut child = Command::new(env!("CARGO_BIN_EXE_presto"))
        .args(["--platform", "web"])
        .args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let (mut out, mut err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let readers = [thread::spawn(move || { let mut s = String::new(); let _ = out.read_to_string(&mut s); s }), thread::spawn(move || { let mut s = String::new(); let _ = err.read_to_string(&mut s); s })];
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let status = loop {
        if let Some(st) = child.try_wait().unwrap() {
            break Some(st);
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        thread::sleep(std::time::Duration::from_millis(50));
    };
    let text: String = readers.into_iter().map(|h| h.join().unwrap()).collect();
    (status.map(|s| s.code().unwrap_or(-1)), text)
}

#[test]
fn screenshot_and_hierarchy_with_no_page_open_fail_saying_to_launch_the_app_first() {
    if !enabled() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let png = d.path().join("shot.png");
    for args in [vec!["screenshot", png.to_str().unwrap()], vec!["hierarchy"]] {
        let (code, t) = presto_bounded(&args);
        assert_eq!(code, Some(2), "{args:?} (None: it did not end within a minute): {t}");
        assert!(t.contains("no page is open: launchApp first"), "{args:?}: {t}");
    }
    assert!(!png.exists(), "no screenshot is written without a page");
}

#[test]
fn a_step_that_warns_or_is_skipped_is_said_so_with_what_it_found() {
    if !enabled() {
        return;
    }
    let port = page();
    let d = tempfile::tempdir().unwrap();
    let f = flow(
        d.path(),
        "soft.yaml",
        port,
        "- assertVisible:\n    text: Not on this page\n    optional: true\n- runFlow:\n    when:\n      visible: Not on this page\n    commands:\n      - back\n- assertVisible: Hello World\n",
    );
    let o = presto(&["test", f.to_str().unwrap(), "--find-timeout", "300", "--no-ansi"]);
    let t = text(&o);
    // A warning does not fail the flow; a step that did not run is not a failure either.
    assert_eq!(o.status.code(), Some(0), "{t}");
    assert!(t.contains("WARNED") && t.contains("SKIPPED"), "{t}");
    assert!(t.contains("Not on this page"), "the warning says what was not found: {t}");
}

#[test]
fn a_failed_flow_stops_the_ones_after_it_only_when_the_config_says_to_stop() {
    if !enabled() {
        return;
    }
    let port = page();
    let d = tempfile::tempdir().unwrap();
    flow(d.path(), "a.yaml", port, "- assertVisible: Not on this page\n");
    flow(d.path(), "b.yaml", port, "- assertVisible: Hello World\n");
    std::fs::write(d.path().join("config.yaml"), "executionOrder:\n  continueOnFailure: false\n  flowsOrder:\n    - a\n    - b\n").unwrap();
    let o = presto(&["test", d.path().to_str().unwrap(), "--find-timeout", "300", "--no-ansi"]);
    let t = text(&o);
    assert_eq!(o.status.code(), Some(1), "{t}");
    assert!(t.contains("1/1 Flow Failed") && !t.contains("[Passed] b"), "{t}");
}

#[test]
fn shard_all_runs_every_flow_on_each_browser() {
    if !enabled() {
        return;
    }
    let port = page();
    let d = tempfile::tempdir().unwrap();
    let a = flow(d.path(), "a.yaml", port, "- assertVisible: Hello World\n");
    let o = presto(&["--device", "chrome,chrome", "test", a.to_str().unwrap(), "--shard-all", "2", "--no-ansi"]);
    let t = text(&o);
    assert_eq!(o.status.code(), Some(0), "{t}");
    assert!(t.contains("2/2 Flows Passed"), "{t}");
}

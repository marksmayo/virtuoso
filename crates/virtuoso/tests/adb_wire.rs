//! The adb server protocol, against a fake server.

use virtuoso::adb_wire::AdbWire;
use std::io::{Read, Write};
use std::net::TcpListener;

/// A fake adb server: each connection reads requests and answers from `script` (request
/// prefix, answer bytes). Returns its port and the requests it saw.
fn fake_server(script: Vec<(&'static str, Vec<u8>)>, connections: usize) -> (u16, std::thread::JoinHandle<Vec<String>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let h = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for _ in 0..connections {
            let (mut s, _) = l.accept().unwrap();
            loop {
                let mut len = [0u8; 4];
                if s.read_exact(&mut len).is_err() {
                    break;
                }
                let n = usize::from_str_radix(std::str::from_utf8(&len).unwrap(), 16).unwrap();
                let mut req = vec![0u8; n];
                s.read_exact(&mut req).unwrap();
                let req = String::from_utf8(req).unwrap();
                let answer = script.iter().find(|(p, _)| req.starts_with(p)).map(|(_, a)| a.clone()).unwrap_or_else(|| b"FAIL0007unknown".to_vec());
                seen.push(req.clone());
                s.write_all(&answer).unwrap();
                // A shell protocol shell: all it says, then what the client sends until it
                // goes (its stdin closed).
                if req.starts_with("shell,v2,") {
                    let _ = s.shutdown(std::net::Shutdown::Write);
                    let _ = std::io::copy(&mut s, &mut std::io::sink());
                }
                // A service that streams (shell) or a one-shot host request ends the connection.
                if !req.starts_with("host:transport:") {
                    break;
                }
            }
        }
        seen
    });
    (port, h)
}

#[test]
fn devices_lists_the_serials_in_device_state() {
    let payload = "emulator-5554\tdevice\nR58M\tunauthorized\n";
    let (port, server) = fake_server(vec![("host:devices", format!("OKAY{:04x}{payload}", payload.len()).into_bytes())], 1);
    assert_eq!(AdbWire::at(port).devices().unwrap(), vec!["emulator-5554"]);
    assert_eq!(server.join().unwrap(), vec!["host:devices"]);
}

#[test]
fn forward_asks_the_server_for_that_device() {
    let (port, server) = fake_server(vec![("host-serial:", b"OKAYOKAY".to_vec())], 1);
    AdbWire::at(port).forward("emulator-5554", 21234, 7999).unwrap();
    assert_eq!(server.join().unwrap(), vec!["host-serial:emulator-5554:forward:tcp:21234;tcp:7999"]);
}

#[test]
fn a_refused_request_is_an_error_with_the_servers_reason() {
    let (port, _server) = fake_server(vec![("host-serial:", b"FAIL0014cannot bind listener".to_vec())], 1);
    let e = AdbWire::at(port).forward("emulator-5554", 21234, 7999).unwrap_err();
    assert!(e.to_string().contains("cannot bind"), "{e}");
}

#[test]
fn shell_streams_the_commands_output() {
    let (port, server) = fake_server(vec![("host:transport:", b"OKAY".to_vec()), ("shell:", b"OKAYhello\nworld\n".to_vec())], 1);
    let mut stream = AdbWire::at(port).shell("emulator-5554", "echo hello; echo world").unwrap();
    let mut out = String::new();
    stream.read_to_string(&mut out).unwrap();
    assert_eq!(out, "hello\nworld\n");
    assert_eq!(server.join().unwrap(), vec!["host:transport:emulator-5554", "shell:echo hello; echo world"]);
}

#[test]
fn no_server_is_an_error_not_a_hang() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    assert!(AdbWire::at(port).devices().is_err());
}

#[test]
fn push_sends_bytes_from_memory_in_sync_packets() {
    // The agent jar went through a temp file and `adb push` (~50 ms of CPU on Windows).
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let req = |s: &mut std::net::TcpStream| {
            let mut len = [0u8; 4];
            s.read_exact(&mut len).unwrap();
            let mut r = vec![0u8; usize::from_str_radix(std::str::from_utf8(&len).unwrap(), 16).unwrap()];
            s.read_exact(&mut r).unwrap();
            s.write_all(b"OKAY").unwrap();
            String::from_utf8(r).unwrap()
        };
        let transport = req(&mut s);
        let sync = req(&mut s);
        let packet = |s: &mut std::net::TcpStream| {
            let mut head = [0u8; 8];
            s.read_exact(&mut head).unwrap();
            let n = u32::from_le_bytes(head[4..].try_into().unwrap()) as usize;
            let id = String::from_utf8(head[..4].to_vec()).unwrap();
            if id == "DONE" {
                return (id, Vec::new());
            }
            let mut body = vec![0u8; n];
            s.read_exact(&mut body).unwrap();
            (id, body)
        };
        let (send, target) = packet(&mut s);
        let mut data = Vec::new();
        let mut chunks = 0;
        loop {
            let (id, body) = packet(&mut s);
            if id == "DONE" {
                break;
            }
            assert_eq!(id, "DATA");
            assert!(body.len() <= 64 * 1024);
            chunks += 1;
            data.extend(body);
        }
        s.write_all(b"OKAY\0\0\0\0").unwrap();
        (transport, sync, send, String::from_utf8(target).unwrap(), data, chunks)
    });
    let bytes: Vec<u8> = (0..150_000u32).map(|i| i as u8).collect();
    AdbWire::at(port).push("emulator-5554", &bytes, "/data/local/tmp/a.jar", 0o644).unwrap();
    let (transport, sync, send, target, data, chunks) = server.join().unwrap();
    assert_eq!(transport, "host:transport:emulator-5554");
    assert_eq!(sync, "sync:");
    assert_eq!(send, "SEND");
    assert_eq!(target, "/data/local/tmp/a.jar,33188");
    assert_eq!(chunks, 3);
    assert_eq!(data, bytes);
}

/// A fake adb server for one sync push: the SEND target, the bytes, and DONE's time.
fn sync_server(l: TcpListener) -> std::thread::JoinHandle<(String, Vec<u8>, u32)> {
    std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        for _ in 0..2 {
            let mut len = [0u8; 4];
            s.read_exact(&mut len).unwrap();
            let mut r = vec![0u8; usize::from_str_radix(std::str::from_utf8(&len).unwrap(), 16).unwrap()];
            s.read_exact(&mut r).unwrap();
            s.write_all(b"OKAY").unwrap();
        }
        let (mut target, mut data) = (String::new(), Vec::new());
        loop {
            let mut head = [0u8; 8];
            s.read_exact(&mut head).unwrap();
            let n = u32::from_le_bytes(head[4..].try_into().unwrap());
            if &head[..4] == b"DONE" {
                s.write_all(b"OKAY\0\0\0\0").unwrap();
                return (target, data, n);
            }
            let mut body = vec![0u8; n as usize];
            s.read_exact(&mut body).unwrap();
            if &head[..4] == b"SEND" {
                target = String::from_utf8(body).unwrap();
            } else {
                data.extend(body);
            }
        }
    })
}

#[test]
fn push_sends_the_given_mtime() {
    // `adb push` gives the device the local file's modification time; a file pushed through
    // the server directly gets the same, not the time of the push.
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let server = sync_server(l);
    AdbWire::at(port).push_at("emulator-5554", b"photo", "/sdcard/Pictures/a.png", 0o644, 1_700_000_000).unwrap();
    assert_eq!(server.join().unwrap(), ("/sdcard/Pictures/a.png,33188".to_string(), b"photo".to_vec(), 1_700_000_000));
    // The agent's jar still gets the time of the push.
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let server = sync_server(l);
    let before = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as u32;
    AdbWire::at(port).push("emulator-5554", b"jar", "/data/local/tmp/a.jar", 0o644).unwrap();
    let (_, _, at) = server.join().unwrap();
    assert!(at >= before && at <= before + 5, "{at} vs {before}");
}

#[test]
fn the_server_is_where_adb_finds_it_adb_server_socket_first() {
    use std::net::SocketAddr;
    let at = |socket: Option<&str>, port: Option<&str>| AdbWire::from_env(socket, port).addr();
    let local = |p: u16| Some(SocketAddr::from(([127, 0, 0, 1], p)));
    assert_eq!(at(None, None), local(5037));
    assert_eq!(at(None, Some("5038")), local(5038));
    // ADB_SERVER_SOCKET wins over ANDROID_ADB_SERVER_PORT, as it does for adb.
    assert_eq!(at(Some("tcp:5039"), Some("5038")), local(5039));
    assert_eq!(at(Some("tcp:127.0.0.1:5040"), None), local(5040));
    assert_eq!(at(Some("tcp:localhost:5041"), None), local(5041));
    assert_eq!(at(Some("tcp:[::1]:5042"), None), Some("[::1]:5042".parse().unwrap()));
    // One this client can't reach (a Unix socket, a host name it would have to look up: no
    // resolver is linked, or nonsense): `adb` is started instead.
    assert_eq!(at(Some("localfilesystem:/tmp/adb.sock"), None), None);
    assert_eq!(at(Some("tcp:adb-host.example:5037"), None), None);
    assert_eq!(at(Some("tcp:"), None), None);
}

#[test]
fn a_server_this_client_cant_reach_is_an_error() {
    assert!(AdbWire::from_env(Some("localfilesystem:/tmp/adb.sock"), None).devices().is_err());
}

#[test]
fn adb_forward_to_a_port_it_picks_answers_that_port_as_adb_prints_it() {
    // Both OKAYs (the connect, the listener bound), then the port it bound.
    let (port, server) = fake_server(vec![("host-serial:", b"OKAYOKAY000540123".to_vec())], 1);
    let out = AdbWire::at(port).adb("emulator-5554", &["forward", "tcp:0", "localabstract:chrome_devtools_remote"]).unwrap().unwrap();
    assert!(out.success);
    assert_eq!(out.stdout, b"40123\n");
    assert_eq!(server.join().unwrap(), vec!["host-serial:emulator-5554:forward:tcp:0;localabstract:chrome_devtools_remote"]);
}

#[test]
fn adb_forward_to_a_given_port_prints_nothing() {
    let (port, _server) = fake_server(vec![("host-serial:", b"OKAYOKAY".to_vec())], 1);
    let out = AdbWire::at(port).adb("emulator-5554", &["forward", "tcp:4280", "tcp:4280"]).unwrap().unwrap();
    assert_eq!((out.success, out.stdout), (true, Vec::new()));
}

#[test]
fn adb_commands_the_server_does_not_speak_here_are_left_to_adb() {
    let wire = AdbWire::at(1);
    for args in [&["forward", "--list"][..], &["forward", "--no-rebind", "tcp:1", "tcp:2"], &["install", "a.apk"], &["shell"], &["reverse", "--remove-all"]] {
        assert!(wire.adb("emulator-5554", args).is_none(), "{args:?}");
    }
}

#[test]
fn adb_reverse_goes_through_the_devices_transport() {
    // The transport's OKAY, the service's, then the device's status.
    let (port, server) = fake_server(vec![("host:transport:", b"OKAY".to_vec()), ("reverse:", b"OKAYOKAY".to_vec())], 1);
    let out = AdbWire::at(port).adb("emulator-5554", &["reverse", "tcp:4280", "tcp:4280"]).unwrap().unwrap();
    assert_eq!((out.success, out.stdout), (true, Vec::new()));
    assert_eq!(server.join().unwrap(), vec!["host:transport:emulator-5554", "reverse:forward:tcp:4280;tcp:4280"]);
}

#[test]
fn a_refused_reverse_or_forward_is_an_error_for_adb_to_report() {
    let (port, _s) = fake_server(vec![("host:transport:", b"OKAY".to_vec()), ("reverse:", b"OKAYFAIL0014cannot bind listener".to_vec())], 1);
    let e = AdbWire::at(port).adb("emulator-5554", &["reverse", "tcp:4280", "tcp:4280"]).unwrap().unwrap_err();
    assert!(e.to_string().contains("cannot bind"), "{e}");
    let (port, _s) = fake_server(vec![("host-serial:", b"OKAYFAIL0014cannot bind listener".to_vec())], 1);
    assert!(AdbWire::at(port).adb("emulator-5554", &["forward", "tcp:0", "localabstract:x"]).unwrap().is_err());
    // No such device: the first answer.
    let (port, _s) = fake_server(vec![("host:transport:", b"FAIL0014device 'x' not found".to_vec())], 1);
    assert!(AdbWire::at(port).adb("x", &["reverse", "tcp:1", "tcp:1"]).unwrap().is_err());
}

#[test]
fn adb_forward_and_reverse_removals_go_through_the_server() {
    let (port, server) = fake_server(vec![("host-serial:", b"OKAYOKAY".to_vec())], 1);
    let out = AdbWire::at(port).adb("emulator-5554", &["forward", "--remove", "tcp:40123"]).unwrap().unwrap();
    assert_eq!((out.success, out.stdout), (true, Vec::new()));
    assert_eq!(server.join().unwrap(), vec!["host-serial:emulator-5554:killforward:tcp:40123"]);
    let (port, server) = fake_server(vec![("host:transport:", b"OKAY".to_vec()), ("reverse:", b"OKAYOKAY".to_vec())], 1);
    AdbWire::at(port).adb("emulator-5554", &["reverse", "--remove", "tcp:4280"]).unwrap().unwrap();
    assert_eq!(server.join().unwrap(), vec!["host:transport:emulator-5554", "reverse:killforward:tcp:4280"]);
}

/// A shell protocol packet: its stream (1 stdout, 2 stderr, 3 exit), length, bytes.
fn packet(id: u8, body: &[u8]) -> Vec<u8> {
    let mut p = vec![id];
    p.extend_from_slice(&(body.len() as u32).to_le_bytes());
    p.extend_from_slice(body);
    p
}

#[test]
fn the_shell_service_is_named_as_adb_names_it_for_a_command_without_a_terminal() {
    use virtuoso::adb_wire::shell_service;
    assert_eq!(shell_service(None, "echo hi"), "shell,v2,raw:echo hi");
    // adb passes its TERM on.
    assert_eq!(shell_service(Some("xterm-256color"), "echo hi"), "shell,v2,TERM=xterm-256color,raw:echo hi");
}

#[test]
fn adb_shell_gives_the_commands_output_and_exit_status() {
    let mut answer = b"OKAY".to_vec();
    answer.extend(packet(1, b"hel"));
    answer.extend(packet(2, b"warning\n"));
    // A packet of a kind this doesn't use (a window size) is passed over.
    answer.extend(packet(5, b"24x80"));
    answer.extend(packet(1, b"lo\n"));
    answer.extend(packet(3, &[0]));
    let (port, server) = fake_server(vec![("host:transport:", b"OKAY".to_vec()), ("shell,v2,", answer)], 1);
    let out = AdbWire::at(port).adb("emulator-5554", &["shell", "echo hello"]).unwrap().unwrap();
    assert!(out.success);
    assert_eq!(out.stdout, b"hello\n");
    assert_eq!(out.stderr, b"warning\n");
    let seen = server.join().unwrap();
    assert_eq!(seen[0], "host:transport:emulator-5554");
    assert!(seen[1].starts_with("shell,v2,") && seen[1].ends_with(",raw:echo hello"), "{seen:?}");
}

#[test]
fn adb_shell_fails_as_the_command_does() {
    let mut answer = b"OKAY".to_vec();
    answer.extend(packet(2, b"rm: denied\n"));
    answer.extend(packet(3, &[1]));
    let (port, _s) = fake_server(vec![("host:transport:", b"OKAY".to_vec()), ("shell,v2,", answer)], 1);
    let out = AdbWire::at(port).adb("emulator-5554", &["shell", "rm /x"]).unwrap().unwrap();
    assert!(!out.success);
    assert_eq!(out.stderr, b"rm: denied\n");
}

#[test]
fn a_shell_cut_off_before_its_exit_status_is_an_error() {
    let mut answer = b"OKAY".to_vec();
    answer.extend(packet(1, b"partial"));
    let (port, _s) = fake_server(vec![("host:transport:", b"OKAY".to_vec()), ("shell,v2,", answer)], 1);
    assert!(AdbWire::at(port).adb("emulator-5554", &["shell", "sleep 9"]).unwrap().is_err());
}

/// A stand-in for starting `adb`: the arguments it was started with, answered `answer`.
fn spawned(answer: anyhow::Result<String>) -> (std::cell::RefCell<Vec<String>>, std::cell::RefCell<Option<anyhow::Result<String>>>) {
    (std::cell::RefCell::new(Vec::new()), std::cell::RefCell::new(Some(answer)))
}

#[test]
fn with_no_server_listening_adb_is_started_and_its_result_is_the_result() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let adb = virtuoso::android::Adb::new("emulator-5554");
    let (calls, answer) = spawned(Ok("40123\n".into()));
    let spawn = |a: &[&str]| {
        calls.borrow_mut().push(a.join(" "));
        answer.borrow_mut().take().unwrap()
    };
    let out = adb.call_via(&AdbWire::at(port), &["forward", "tcp:0", "localabstract:chrome_devtools_remote"], &spawn).unwrap();
    assert_eq!(out, "40123\n");
    assert_eq!(calls.into_inner(), vec!["forward tcp:0 localabstract:chrome_devtools_remote"]);
    // adb's error is the error.
    let (calls, answer) = spawned(Err(anyhow::anyhow!("adb shell x failed: nope")));
    let spawn = |a: &[&str]| {
        calls.borrow_mut().push(a.join(" "));
        answer.borrow_mut().take().unwrap()
    };
    let e = adb.call_via(&AdbWire::at(port), &["shell", "x"], &spawn).unwrap_err();
    assert_eq!(e.to_string(), "adb shell x failed: nope");
    assert_eq!(calls.into_inner().len(), 1);
}

#[test]
fn a_server_that_answers_means_no_adb_is_started() {
    let (port, _s) = fake_server(vec![("host-serial:", b"OKAYOKAY000540123".to_vec())], 1);
    let adb = virtuoso::android::Adb::new("emulator-5554");
    let out = adb.call_via(&AdbWire::at(port), &["forward", "tcp:0", "localabstract:chrome_devtools_remote"], &|a| panic!("adb started: {a:?}")).unwrap();
    assert_eq!(out, "40123\n");
}

#[test]
fn a_refused_request_or_a_command_the_server_does_not_speak_starts_adb() {
    let adb = virtuoso::android::Adb::new("emulator-5554");
    let (port, _s) = fake_server(vec![("host:transport:", b"OKAY".to_vec()), ("reverse:", b"OKAYFAIL0014cannot bind listener".to_vec())], 1);
    let started = std::cell::Cell::new(0);
    let spawn = |_: &[&str]| {
        started.set(started.get() + 1);
        Ok(String::new())
    };
    adb.call_via(&AdbWire::at(port), &["reverse", "tcp:4280", "tcp:4280"], &spawn).unwrap();
    adb.call_via(&AdbWire::at(1), &["install", "a.apk"], &spawn).unwrap();
    assert_eq!(started.get(), 2);
}

#[test]
fn a_shell_that_fails_through_the_server_fails_as_it_does_through_adb() {
    let mut answer = b"OKAY".to_vec();
    answer.extend(packet(1, b"out\n"));
    answer.extend(packet(2, b"rm: denied\n"));
    answer.extend(packet(3, &[1]));
    let (port, _s) = fake_server(vec![("host:transport:", b"OKAY".to_vec()), ("shell,v2,", answer)], 1);
    let adb = virtuoso::android::Adb::new("emulator-5554");
    let e = adb.call_via(&AdbWire::at(port), &["shell", "rm /x"], &|a| panic!("adb started: {a:?}")).unwrap_err();
    // Adb::run's error: the arguments, then adb's stdout and stderr.
    assert_eq!(e.to_string(), "adb shell rm /x failed: out\nrm: denied\n");
}

#[test]
fn a_garbled_port_after_a_forward_is_an_error() {
    let (port, _s) = fake_server(vec![("host-serial:", b"OKAYOKAYzzzz".to_vec())], 1);
    assert!(AdbWire::at(port).adb("emulator-5554", &["forward", "tcp:0", "localabstract:x"]).unwrap().is_err());
}

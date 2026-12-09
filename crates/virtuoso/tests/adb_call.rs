//! `Adb::call` reaches the adb server that ADB_SERVER_SOCKET names, with no `adb` started. One
//! test in its own binary: it sets ADB_SERVER_SOCKET for the process.

use std::io::{Read, Write};
use std::net::TcpListener;

#[test]
fn a_call_goes_to_the_server_adb_server_socket_names() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut len = [0u8; 4];
        s.read_exact(&mut len).unwrap();
        let mut req = vec![0u8; usize::from_str_radix(std::str::from_utf8(&len).unwrap(), 16).unwrap()];
        s.read_exact(&mut req).unwrap();
        s.write_all(b"OKAYOKAY000540123").unwrap();
        String::from_utf8(req).unwrap()
    });
    std::env::set_var("ADB_SERVER_SOCKET", format!("tcp:127.0.0.1:{port}"));
    assert_eq!(virtuoso::adb_wire::AdbWire::local().addr().map(|a| a.port()), Some(port));
    // An `adb` started instead would ask the fake server for its version first, and fail.
    let out = virtuoso::android::Adb::new("emulator-5554").call(&["forward", "tcp:0", "localabstract:chrome_devtools_remote"]).unwrap();
    assert_eq!(out, "40123\n");
    assert_eq!(server.join().unwrap(), "host-serial:emulator-5554:forward:tcp:0;localabstract:chrome_devtools_remote");
}

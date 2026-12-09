//! Local ports: a free one for a server started elsewhere (safaridriver's `--port`, a device's
//! forward), or a listener of this process's own. No port is handed out twice in a process.

use anyhow::{bail, Result};
use std::collections::BTreeSet;
use std::net::{Ipv4Addr, TcpListener};
use std::sync::Mutex;

/// A port nothing listens on now (on 127.0.0.1), for a server to be started on.
pub fn free_port() -> Result<u16> {
    Ok(listener()?.local_addr()?.port())
}

/// A listener on 127.0.0.1, on a port of the system's choosing.
pub fn listener() -> Result<TcpListener> {
    // An address, not a name: no resolver is linked (see tests/size.rs).
    take(|| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)))
}

/// How many ports a take tries before it gives up.
const TRIES: usize = 100;

/// The ports this process has handed out: each is the taker's for good. The system hands a
/// port out again once no one holds it (a free port's listener is closed as it is handed out),
/// and a server meant for one port (a test's stand-in) must never come up on another's, nor a
/// port meant to have nothing on it be listened on.
static TAKEN: Mutex<BTreeSet<u16>> = Mutex::new(BTreeSet::new());

/// The first listener `bind` makes on a port not handed out before, its port handed out now.
fn take(mut bind: impl FnMut() -> std::io::Result<TcpListener>) -> Result<TcpListener> {
    for _ in 0..TRIES {
        let l = bind()?;
        if TAKEN.lock().unwrap_or_else(|e| e.into_inner()).insert(l.local_addr()?.port()) {
            return Ok(l);
        }
    }
    bail!("no port was free in {TRIES} tries")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_free_port_is_one_nothing_listens_on() {
        let p = free_port().unwrap();
        assert_ne!(p, 0);
        TcpListener::bind((Ipv4Addr::LOCALHOST, p)).unwrap();
    }

    /// A system that hands out `p` again (as it can any port no one holds), then any port.
    fn again(p: u16) -> impl FnMut() -> std::io::Result<TcpListener> {
        let mut binds = 0;
        move || {
            binds += 1;
            TcpListener::bind((Ipv4Addr::LOCALHOST, if binds == 1 { p } else { 0 }))
        }
    }

    #[test]
    fn a_free_port_handed_out_is_never_handed_out_again() {
        // A test's port where nothing listens is its own for the test's life: a stand-in server
        // another test starts meanwhile is never put on it.
        let p = free_port().unwrap();
        let l = take(again(p)).unwrap();
        assert_ne!(l.local_addr().unwrap().port(), p);
        drop(l);
        assert_ne!(take(again(p)).unwrap().local_addr().unwrap().port(), p);
    }

    #[test]
    fn a_listeners_port_is_never_handed_out_again_once_it_is_closed() {
        let l = listener().unwrap();
        let q = l.local_addr().unwrap().port();
        drop(l);
        assert_ne!(take(again(q)).unwrap().local_addr().unwrap().port(), q);
    }

    #[test]
    fn a_take_gives_up_when_every_port_is_taken() {
        let p = free_port().unwrap();
        let e = take(|| TcpListener::bind((Ipv4Addr::LOCALHOST, p))).unwrap_err();
        assert!(e.to_string().contains("no port was free"), "{e}");
    }

    #[test]
    fn a_listener_is_on_127_0_0_1() {
        let l = listener().unwrap();
        assert_eq!(l.local_addr().unwrap().ip(), Ipv4Addr::LOCALHOST);
    }
}

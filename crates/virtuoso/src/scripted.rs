//! A browser for the web device's unit tests: each call it is sent is answered as the test's
//! script says (its reply, events after it, or nothing at all), with no browser running.

use crate::chrome::{Browser, Link, Transport};
use crate::web::WebDevice;
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::time::Duration;

/// What the script answers a call (a message with an id and a method) with: the messages to
/// hand back, in order. None: the call is never answered.
pub type Script = Box<dyn FnMut(&Value) -> Vec<Value> + Send>;

struct Scripted {
    script: Script,
    out: VecDeque<String>,
}

impl Transport for Scripted {
    fn send_text(&mut self, text: &str) -> Result<()> {
        let m: Value = serde_json::from_str(text)?;
        for answer in (self.script)(&m) {
            self.out.push_back(answer.to_string());
        }
        Ok(())
    }

    fn recv_text(&mut self, timeout: Duration) -> Result<Option<String>> {
        match self.out.pop_front() {
            Some(t) => Ok(Some(t)),
            None => {
                std::thread::sleep(timeout.min(Duration::from_millis(5)));
                Ok(None)
            }
        }
    }
}

/// `m`'s reply, with `result`.
pub fn reply(m: &Value, result: Value) -> Value {
    json!({"id": m["id"], "result": result})
}

/// `m`'s reply as a browser that is working answers it: a tab made is `tab`, attached to with
/// session `tab`; a script's value is null; anything else is answered with nothing in it.
pub fn usual(m: &Value) -> Value {
    let result = match m["method"].as_str().unwrap_or_default() {
        "Target.getTargets" => json!({"targetInfos": []}),
        "Target.createTarget" => json!({"targetId": "tab"}),
        "Target.attachToTarget" => json!({"sessionId": "tab"}),
        "Target.createBrowserContext" => json!({"browserContextId": "context"}),
        "Runtime.evaluate" => json!({"result": {"value": null}}),
        "Page.navigate" => json!({"frameId": "tab"}),
        _ => json!({}),
    };
    reply(m, result)
}

/// A web device on a scripted browser (a Firefox's when `firefox`), launched by virtuoso: a call
/// the script leaves unanswered is given up on after 100 ms, not a browser's 30 s.
pub fn device(firefox: bool, script: Script) -> WebDevice {
    let link: Link = Box::new(Scripted { script, out: VecDeque::new() });
    let mut browser = Browser::over(link, "", firefox);
    browser.cdp.call_timeout = Duration::from_millis(100);
    WebDevice::on_browser(browser).expect("a scripted browser answers")
}

/// A web device on a scripted Firefox as virtuoso launches one: its session made, its events
/// not yet subscribed (the device's start subscribes them). The calls `sent` as they came,
/// with the write each went in.
pub fn launched_firefox(script: Script, sent: std::sync::Arc<std::sync::Mutex<Vec<(usize, Value)>>>) -> WebDevice {
    let link: Link = Box::new(Batches { inner: Scripted { script, out: VecDeque::new() }, sent, writes: 0 });
    let mut browser = Browser::over(link, "", true);
    browser.cdp.call_timeout = Duration::from_millis(100);
    WebDevice::on_launched_firefox(browser).expect("a scripted browser answers")
}

/// A scripted browser that keeps each call it is sent, numbered by the write it went in.
struct Batches {
    inner: Scripted,
    sent: std::sync::Arc<std::sync::Mutex<Vec<(usize, Value)>>>,
    writes: usize,
}

impl Transport for Batches {
    fn send_text(&mut self, text: &str) -> Result<()> {
        self.send_texts(&[text])
    }

    fn send_texts(&mut self, texts: &[&str]) -> Result<()> {
        self.writes += 1;
        for t in texts {
            self.sent.lock().unwrap().push((self.writes, serde_json::from_str(t)?));
            self.inner.send_text(t)?;
        }
        Ok(())
    }

    fn recv_text(&mut self, timeout: Duration) -> Result<Option<String>> {
        self.inner.recv_text(timeout)
    }
}

/// The same, on a scripted Safari (its calls answered as WebDriver classic's would be, by the script).
pub fn safari_device(script: Script) -> WebDevice {
    let link: Link = Box::new(Scripted { script, out: VecDeque::new() });
    let mut browser = Browser::over(link, "", false).speaking_classic();
    browser.cdp.call_timeout = Duration::from_millis(100);
    WebDevice::on_browser(browser).expect("a scripted browser answers")
}

#[test]
fn a_working_browser_answers_each_call_with_what_the_device_reads_and_an_unanswered_one_with_nothing() {
    let answer = |method: &str| usual(&json!({"id": 7, "method": method}));
    assert_eq!(answer("Target.getTargets"), json!({"id": 7, "result": {"targetInfos": []}}));
    assert_eq!(answer("Target.createTarget")["result"], json!({"targetId": "tab"}));
    assert_eq!(answer("Target.attachToTarget")["result"], json!({"sessionId": "tab"}));
    assert_eq!(answer("Target.createBrowserContext")["result"], json!({"browserContextId": "context"}));
    assert_eq!(answer("Runtime.evaluate")["result"], json!({"result": {"value": null}}));
    assert_eq!(answer("Page.navigate")["result"], json!({"frameId": "tab"}));
    assert_eq!(answer("Page.enable")["result"], json!({}));
    let mut t = Scripted { script: Box::new(|_| vec![]), out: VecDeque::new() };
    t.send_text(&json!({"id": 1, "method": "Page.enable"}).to_string()).unwrap();
    assert_eq!(t.recv_text(Duration::ZERO).unwrap(), None);
}

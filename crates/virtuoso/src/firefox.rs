//! Firefox over WebDriver BiDi: finding and launching the browser (headless, a throwaway
//! profile) and its session. BiDi's messages have CDP's shape (an id, a method and params; a
//! reply's result; events with no id), so the protocol client is Chrome's.

use crate::chrome::Cdp;
use crate::websocket::WebSocket;
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::AtomicU32;
use std::time::{Duration, Instant};

/// Where Firefox is usually installed, in the order to try: `env` looks a variable up.
pub fn firefox_candidates(os: &str, env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    match os {
        "windows" => ["ProgramFiles", "ProgramFiles(x86)"]
            .iter()
            .filter_map(|k| env(k))
            .map(|base| PathBuf::from(format!(r"{}\Mozilla Firefox\firefox.exe", base.trim_end_matches(['\\', '/']))))
            .collect(),
        "macos" => ["/Applications/Firefox.app/Contents/MacOS/firefox"].iter().map(PathBuf::from).collect(),
        _ => ["/usr/bin/firefox", "/usr/local/bin/firefox", "/snap/bin/firefox", "/usr/lib/firefox/firefox"].iter().map(PathBuf::from).collect(),
    }
}

/// The first candidate that exists, or `VIRTUOSO_FIREFOX`.
pub fn find_firefox() -> Result<PathBuf> {
    if let Ok(p) = std::env::var("VIRTUOSO_FIREFOX") {
        return Ok(PathBuf::from(p));
    }
    let env = |k: &str| std::env::var(k).ok();
    firefox_candidates(std::env::consts::OS, &env)
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| anyhow!("Firefox is not installed where virtuoso looks for it: set VIRTUOSO_FIREFOX to its path"))
}

/// The preferences a throwaway profile starts with: none of a first run's prompts, reports,
/// updates, welcome or start pages, session restores or default-browser checks (on a Windows
/// runner a tab Firefox opened or restored at its start took the place of the flow's). (The remote agent sets its own recommended ones for automation on top.)
/// No content process prelaunched at the start, nor web content split into a process per site,
/// as Playwright's Firefox has it: on a Windows runner a fresh Firefox's first tab, handed the
/// process prelaunched as it started, could wait for ever for a document, and the Firefox
/// started afresh in its place as well.
/// And none of a browser's background work a page never sees: no disk cache (the profile is
/// thrown away; the memory cache still caches within the run), no background network services
/// (remote settings, studies, captive-portal and connectivity checks, safe browsing, update and
/// region checks), no animations in the browser's own UI, no form autofill or password manager,
/// no hang monitor, and no accessibility engine a host's client would start (virtuoso reads the
/// page itself).
const PREFS: &str = r#"user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("dom.ipc.processPrelaunch.enabled", false);
user_pref("fission.webContentIsolationStrategy", 0);
user_pref("fission.bfcacheInParent", false);
user_pref("browser.startup.homepage_override.mstone", "ignore");
user_pref("browser.aboutwelcome.enabled", false);
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);
user_pref("app.update.disabledForTesting", true);
user_pref("browser.startup.page", 0);
user_pref("browser.startup.homepage", "about:blank");
user_pref("startup.homepage_welcome_url", "");
user_pref("startup.homepage_welcome_url.additional", "");
user_pref("browser.newtabpage.enabled", false);
user_pref("browser.sessionstore.resume_from_crash", false);
user_pref("browser.sessionstore.max_resumed_crashes", 0);
user_pref("toolkit.startup.max_resumed_crashes", -1);
user_pref("browser.tabs.closeWindowWithLastTab", false);
user_pref("browser.tabs.warnOnClose", false);
user_pref("browser.warnOnQuit", false);
user_pref("browser.uitour.enabled", false);
user_pref("browser.defaultbrowser.notificationbar", false);
user_pref("default-browser-agent.enabled", false);
user_pref("browser.disableResetPrompt", true);
user_pref("trailhead.firstrun.didSeeAboutWelcome", true);
user_pref("browser.cache.disk.enable", false);
user_pref("services.settings.server", "data:,#remote-settings-off");
user_pref("app.normandy.enabled", false);
user_pref("network.captive-portal-service.enabled", false);
user_pref("network.connectivity-service.enabled", false);
user_pref("browser.safebrowsing.malware.enabled", false);
user_pref("browser.safebrowsing.phishing.enabled", false);
user_pref("browser.safebrowsing.downloads.enabled", false);
user_pref("browser.safebrowsing.update.enabled", false);
user_pref("media.gmp-manager.updateEnabled", false);
user_pref("browser.region.update.enabled", false);
user_pref("extensions.update.enabled", false);
user_pref("extensions.systemAddon.update.enabled", false);
user_pref("browser.topsites.contile.enabled", false);
user_pref("toolkit.telemetry.archive.enabled", false);
user_pref("toolkit.cosmeticAnimations.enabled", false);
user_pref("extensions.formautofill.addresses.enabled", false);
user_pref("extensions.formautofill.creditCards.enabled", false);
user_pref("signon.rememberSignons", false);
user_pref("hangmonitor.timeout", 0);
user_pref("dom.ipc.reportProcessHangs", false);
user_pref("accessibility.force_disabled", 1);
"#;

/// The preferences a profile starts with: as a phone, with a finger's touch and pointer (the
/// whole browser's: WebDriver BiDi has no command for them), Firefox for Android's user agent
/// (for every request, a page's workers' among them, from the first) and its platform.
/// (Not `dom.meta-viewport.enabled`: on a desktop Firefox with it, setting a tab's viewport
/// never answered.)
pub fn prefs(phone: Option<&crate::web::Phone>) -> String {
    let mut p = PREFS.to_string();
    if let Some(phone) = phone {
        p.push_str(&format!(
            r#"user_pref("dom.w3c_touch_events.enabled", 1);
user_pref("dom.w3c_touch_events.legacy_apis.enabled", true);
user_pref("dom.maxtouchpoints.testing.value", 5);
user_pref("ui.primaryPointerCapabilities", 1);
user_pref("ui.allPointerCapabilities", 1);
user_pref("general.useragent.override", "{}");
user_pref("general.platform.override", "Linux armv81");
"#,
            phone.firefox_user_agent
        ));
    }
    p
}

/// How long a launch waits for Firefox to listen.
const LISTEN_TIMEOUT: Duration = Duration::from_secs(30);

/// A Firefox being driven, with its BiDi session: stopped, and its profile removed, when dropped.
pub struct Firefox {
    pub bidi: Cdp,
    /// What the session was given (`session.new`'s capabilities).
    pub capabilities: Value,
    // Last: the session goes before the browser does.
    _process: FirefoxProcess,
}

/// The browser's processes and profile: stopped and removed when dropped.
pub struct FirefoxProcess {
    child: Option<Child>,
    /// Firefox and every process it starts (Windows): ended together at the stop.
    #[cfg(windows)]
    tree: Option<crate::chrome::tree::Tree>,
    profile: Option<PathBuf>,
}

impl Firefox {
    /// Firefox at `path`, headless or not, on a profile of its own and a free port, with a
    /// BiDi session open.
    pub fn launch(path: &Path, headless: bool) -> Result<Firefox> {
        let (process, url) = start(path, headless, None)?;
        let mut bidi = Cdp::new(WebSocket::connect(&format!("{url}/session"))?);
        let session = bidi.call(None, "session.new", json!({"capabilities": {}}))?;
        Ok(Firefox { bidi, capabilities: session["capabilities"].clone(), _process: process })
    }
}

/// Firefox at `path`, headless or not, as `phone` if any (see `prefs`), on a profile of its own
/// and a free port: its process (stopped, and its profile removed, when dropped) and the
/// WebSocket it listens on.
pub fn start(path: &Path, headless: bool, phone: Option<&crate::web::Phone>) -> Result<(FirefoxProcess, String)> {
    static N: AtomicU32 = AtomicU32::new(0);
    // Traced (VIRTUOSO_DEBUG), each step marked on the error output, timed from virtuoso's start.
    let steps = crate::phases::Steps::run();
    steps.mark("firefox launch began");
    // Where Chrome's go, and named as the sweep knows: on Linux in memory (/dev/shm, where it has
    // room), on Windows in virtuoso's own folder in the temp folder, left at the stop for the
    // sweep after the run.
    let root = crate::chrome::profiles_root(&crate::chrome::launch_temp());
    let _ = std::fs::create_dir_all(&root);
    let (profile, _) = crate::chrome::fresh_named(&root, "virtuoso-firefox", std::process::id(), &N)?;
    // A warm start: the template's copy (see `template`), its preferences written over it. With
    // none to hand (still being made, or it could not be), the empty profile as before.
    let made_here = steps.on() && !template_dir(path, phone).join(TEMPLATE_MARK).exists();
    let copied = warm_profile(template(path, phone).as_deref(), &profile);
    steps.mark(&format!("firefox profile ready ({})", warm_text(copied, made_here)));
    spawn(path, headless, profile, &prefs(phone), steps)
}

/// `profile` started from a copy of `template`, if there is one: whether the copy went (`None`
/// with no template). One that failed leaves the profile empty, as with none.
fn warm_profile(template: Option<&Path>, profile: &Path) -> Option<bool> {
    let copied = copy_template(template?, profile).is_ok();
    if !copied {
        let _ = std::fs::remove_dir_all(profile);
        let _ = std::fs::create_dir_all(profile);
    }
    Some(copied)
}

/// A profile's warm start in the trace: from the template (made by this launch or not), or empty.
fn warm_text(copied: Option<bool>, made_here: bool) -> &'static str {
    match copied {
        None => "no template: empty",
        Some(false) => "template copy failed: empty",
        Some(true) if made_here => "template made, then copied",
        Some(true) => "template copied",
    }
}

/// What marks a finished template (and a profile copied from one).
pub const TEMPLATE_MARK: &str = "virtuoso-template";

/// Where the template for Firefox at `path` with `phone`'s preferences lives: one per Firefox
/// build (its path, size and time) and preferences, so a new Firefox or new preferences get a new
/// one.
pub fn template_dir(path: &Path, phone: Option<&crate::web::Phone>) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    if let Ok(m) = std::fs::metadata(path) {
        m.len().hash(&mut h);
        m.modified().ok().hash(&mut h);
    }
    prefs(phone).hash(&mut h);
    std::env::temp_dir().join(format!("virtuoso-firefox-template-{:016x}", h.finish()))
}

/// What a template keeps of the profile it was made in: not the lock, the preferences (written
/// afresh for each launch), the session it closed with, the network cache or crash reports.
fn kept_in_template(name: &str) -> bool {
    !matches!(
        name,
        "parent.lock" | "lock" | ".parentlock" | "prefs.js" | "user.js" | "sessionstore.jsonlz4" | "sessionstore-backups" | "sessionCheckpoints.json" | "cache2" | "crashes" | "minidumps"
    )
}

/// `from`'s files and folders into `to`, less what a template leaves out.
fn copy_template(from: &Path, to: &Path) -> std::io::Result<()> {
    copy_tree(from, to, COPY_THREADS, &|from: &Path, to: &Path| std::fs::copy(from, to))
}

/// How many files of a template are copied at once: on Windows several, so one slow file (a
/// scan on its open, say) holds up less of the copy; elsewhere one, as the copy always was.
const COPY_THREADS: usize = if cfg!(windows) { 4 } else { 1 };

/// A file copy: `std::fs::copy`, or a test's.
type CopyFile<'a> = dyn Fn(&Path, &Path) -> std::io::Result<u64> + Sync + 'a;

/// `from`'s files and folders into `to`, less what a template leaves out, `threads` files at a
/// time with `copy`. A file that fails fails the whole copy, its error naming the file.
fn copy_tree(from: &Path, to: &Path, threads: usize, copy: &CopyFile<'_>) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let mut files = Vec::new();
    folders_and_files(from, to, &mut files)?;
    let copy_one = |(from, to): &(PathBuf, PathBuf)| copy(from, to).map(drop).map_err(|e| std::io::Error::new(e.kind(), format!("{}: {e}", from.display())));
    if threads <= 1 {
        return files.iter().try_for_each(copy_one);
    }
    let (next, stop, failed) = (AtomicUsize::new(0), AtomicBool::new(false), std::sync::Mutex::new(None));
    std::thread::scope(|s| {
        for _ in 0..threads.min(files.len()) {
            s.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) else { break };
                    if let Err(e) = copy_one(file) {
                        stop.store(true, Ordering::Relaxed);
                        failed.lock().unwrap().get_or_insert(e);
                    }
                }
            });
        }
    });
    failed.into_inner().unwrap().map_or(Ok(()), Err)
}

/// `from`'s folders made in `to`, and its files listed into `files` with where each goes, less
/// what a template leaves out.
fn folders_and_files(from: &Path, to: &Path, files: &mut Vec<(PathBuf, PathBuf)>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if !kept_in_template(&name.to_string_lossy()) {
            continue;
        }
        let target = to.join(&name);
        if entry.file_type()?.is_dir() {
            std::fs::create_dir_all(&target)?;
            folders_and_files(&entry.path(), &target, files)?;
        } else {
            files.push((entry.path(), target));
        }
    }
    Ok(())
}

/// The template for Firefox at `path` with `phone`'s preferences: a profile a Firefox started
/// once on about:blank and closed cleanly, never having been to a page (no cookies, storage,
/// cache or history of any site), its first run's work done. Made the first time it is wanted;
/// none while another launch is making it, or if it could not be made.
fn template(path: &Path, phone: Option<&crate::web::Phone>) -> Option<PathBuf> {
    let dir = template_dir(path, phone);
    if dir.join(TEMPLATE_MARK).exists() {
        return Some(dir);
    }
    // One launch makes it; the others, meanwhile, start as before. (A claim left by a launch that
    // died is taken over after a minute.)
    let claim = dir.with_extension("making");
    let stale = std::fs::metadata(&claim).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().unwrap_or_default() > Duration::from_secs(60));
    if stale {
        let _ = std::fs::remove_file(&claim);
    }
    std::fs::OpenOptions::new().write(true).create_new(true).open(&claim).ok()?;
    let made = make_template(path, phone, &dir);
    let _ = std::fs::remove_file(&claim);
    made.ok().map(|_| dir)
}

/// Makes the template at `dir` (see `template`): in a folder of its own, moved into place once
/// finished.
fn make_template(path: &Path, phone: Option<&crate::web::Phone>, dir: &Path) -> Result<()> {
    let making = dir.with_extension(format!("{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&making);
    std::fs::create_dir_all(&making)?;
    let made = (|| -> Result<()> {
        let (mut process, url) = spawn(path, true, making.clone(), &prefs(phone), crate::phases::Steps::off())?;
        // The folder is the template's, not the process's to remove.
        process.profile = None;
        let mut bidi = Cdp::new(WebSocket::connect(&format!("{url}/session"))?);
        bidi.call(None, "session.new", json!({"capabilities": {}}))?;
        // Closed cleanly, so what it writes as it closes is written.
        let _ = bidi.call(None, "browser.close", json!({}));
        close_template(process, &making, TEMPLATE_CLOSE)?;
        for entry in std::fs::read_dir(&making)? {
            let entry = entry?;
            if !kept_in_template(&entry.file_name().to_string_lossy()) {
                let p = entry.path();
                let _ = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
            }
        }
        std::fs::write(making.join(TEMPLATE_MARK), "")?;
        std::fs::rename(&making, dir)?;
        Ok(())
    })();
    if made.is_err() {
        let _ = std::fs::remove_dir_all(&making);
    }
    made
}

/// How long the template's Firefox is given to close (it takes well under a second).
const TEMPLATE_CLOSE: Duration = Duration::from_secs(15);

/// Waits up to `wait` for the template's Firefox, told to close, to exit and let go of its
/// profile at `making`. If it does not, it and every process it started are ended, as a run's
/// Firefox is at its stop, and the half-made template removed (once they let go of it), for the
/// next launch to make afresh.
fn close_template(mut process: FirefoxProcess, making: &Path, wait: Duration) -> Result<()> {
    let end = Instant::now() + wait;
    // Closed, and (its last processes, on Windows, a moment after) its lock let go of.
    let locks = ["parent.lock", "lock", ".parentlock"].map(|l| making.join(l));
    let child = process.child.as_mut().expect("started");
    let closed = wait_until(end, || !matches!(child.try_wait(), Ok(None))) && wait_until(end, || locks.iter().all(|p| p.symlink_metadata().is_err() || std::fs::remove_file(p).is_ok()));
    if closed {
        // Gone by itself: nothing for the stop to end.
        process.child = None;
        return Ok(());
    }
    drop(process);
    crate::chrome::remove_profile(making);
    anyhow::bail!("the template's Firefox did not close and let go of its profile")
}

/// Whether `done` came true by `end` (asked every 20 ms; once more at the end).
fn wait_until(end: Instant, mut done: impl FnMut() -> bool) -> bool {
    loop {
        if done() {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Firefox at `path`, headless or not, on the profile at `profile` with the preferences `prefs`
/// (written to it as its user.js): removed with the process, or at once if it cannot start. Its
/// spawn and its port's announcement are marked on `steps`.
fn spawn(path: &Path, headless: bool, profile: PathBuf, prefs: &str, steps: crate::phases::Steps) -> Result<(FirefoxProcess, String)> {
    spawn_within(path, headless, profile, prefs, LISTEN_TIMEOUT, steps)
}

/// How many of the last lines Firefox wrote to its error output a failed start tells.
const STDERR_TAIL: usize = 10;

/// `spawn`, waiting up to `listen` for Firefox to say where it listens. One that exits first, or
/// does not say so in time, fails saying which, with its exit status and its last error lines.
fn spawn_within(path: &Path, headless: bool, profile: PathBuf, prefs: &str, listen: Duration, steps: crate::phases::Steps) -> Result<(FirefoxProcess, String)> {
    {
        let mut args: Vec<String> = Vec::new();
        if headless {
            args.push("--headless".into());
        }
        args.extend(["--no-remote".into(), "--profile".into(), profile.display().to_string(), "--remote-debugging-port=0".into(), "about:blank".into()]);
        let spawned = std::fs::write(profile.join("user.js"), prefs)
            .map_err(anyhow::Error::from)
            // Every standard handle a pipe, never the null device: on Windows, Firefox's launcher
            // leaves a null-device (or console) handle out of what the browser inherits, yet
            // hands the browser its number as a standard handle. The browser's sandbox passes
            // its stdout on to each child it starts, and when that stale number names another
            // handle of the browser's own (as it did now and then on a Windows runner), every
            // tab, extension and utility process fails to start (ERROR_INVALID_PARAMETER): a new
            // tab never gets a document, however long it is waited for.
            .and_then(|_| Command::new(path).args(&args).envs(launch_env()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| anyhow!("could not start Firefox at {}: {e}", path.display())));
        let mut child = match spawned {
            Ok(c) => c,
            Err(e) => {
                crate::chrome::closed(&profile);
                let _ = std::fs::remove_dir_all(&profile);
                return Err(e);
            }
        };
        steps.mark("firefox spawned");
        #[cfg(windows)]
        let tree = crate::chrome::tree::Tree::of(&child);
        // Nothing is written to its input (closed here: a read there ends at once), and what it
        // writes to its output is drained and dropped, on a thread of its own.
        drop(child.stdin.take());
        let mut stdout = child.stdout.take().expect("piped");
        std::thread::spawn(move || std::io::copy(&mut stdout, &mut std::io::sink()));
        // Firefox says where it listens on its error output; read on a thread of its own, which
        // keeps the pipe drained for as long as Firefox writes to it.
        // Its last lines are kept for a start that fails.
        let (tx, rx) = std::sync::mpsc::channel();
        let stderr = child.stderr.take().expect("piped");
        let tail = std::sync::Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new()));
        let kept = tail.clone();
        std::thread::spawn(move || {
            use std::io::BufRead;
            let mut tx = Some(tx);
            for line in std::io::BufReader::new(stderr).lines().map_while(Result::ok) {
                if let Some(url) = listening_url(&line) {
                    if let Some(tx) = tx.take() {
                        let _ = tx.send(url);
                    }
                }
                if tx.is_some() {
                    let mut t = kept.lock().unwrap_or_else(|e| e.into_inner());
                    if t.len() == STDERR_TAIL {
                        t.pop_front();
                    }
                    t.push_back(line);
                }
            }
        });
        // From here a failure drops the process, which stops it and removes the profile.
        let mut process = FirefoxProcess {
            child: Some(child),
            #[cfg(windows)]
            tree,
            profile: Some(profile),
        };
        let failed = match rx.recv_timeout(listen) {
            Ok(url) => {
                steps.mark("firefox listening");
                return Ok((process, url));
            }
            // Its error output closed (the reader gone) with no word of the port: it exited.
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                let child = process.child.as_mut().expect("started");
                let status = (0..50).find_map(|_| child.try_wait().ok().flatten().or_else(|| { std::thread::sleep(Duration::from_millis(20)); None }));
                match status {
                    Some(s) => format!("Firefox exited ({s}) before opening its WebDriver BiDi port"),
                    None => "Firefox closed its error output before opening its WebDriver BiDi port".to_string(),
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => format!("Firefox did not open its WebDriver BiDi port within {listen:?}"),
        };
        let tail = tail.lock().unwrap_or_else(|e| e.into_inner());
        if tail.is_empty() {
            anyhow::bail!("{failed}");
        }
        let lines: Vec<&str> = tail.iter().map(String::as_str).collect();
        anyhow::bail!("{failed}; the last it wrote:\n  {}", lines.join("\n  "))
    }
}

/// What Firefox's environment is given: a desktop's window, the same as Chrome's (headless
/// Firefox's own is 1366 x 768; headless, it takes its size from these, not from --window-size),
/// no crash reporter (a throwaway browser's crash is not reported; it is not started), and
/// Remote Settings off: stock Firefox otherwise syncs its lists and built-in add-ons from
/// Mozilla on every launch, about half a CPU-second a second from a second or two in, and a
/// release build ignores the `services.settings.server` pref that would point it elsewhere.
/// It then uses the data it was packaged with, as a fresh install does.
fn launch_env() -> [(&'static str, &'static str); 4] {
    [("MOZ_HEADLESS_WIDTH", "1280"), ("MOZ_HEADLESS_HEIGHT", "800"), ("MOZ_CRASHREPORTER_DISABLE", "1"), ("MOZ_REMOTE_SETTINGS_DISABLED", "1")]
}

/// The WebSocket Firefox says it listens on (`WebDriver BiDi listening on ws://…`).
pub fn listening_url(line: &str) -> Option<String> {
    let at = line.find("WebDriver BiDi listening on ")?;
    let url = line[at + "WebDriver BiDi listening on ".len()..].trim();
    url.starts_with("ws://").then(|| url.trim_end_matches('/').to_string())
}

impl FirefoxProcess {
    /// Its throwaway profile.
    pub fn profile(&self) -> Option<&Path> {
        self.profile.as_deref()
    }
}

impl Drop for FirefoxProcess {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            // The profile is thrown away, nothing in it to save: every process ended at once.
            // Windows: as Chrome's, ended and waited for until gone; the profile is removed
            // below, inside the run (left for a sweep after it, its removal fell in whatever ran
            // next).
            #[cfg(windows)]
            if let Some(t) = self.tree.take() {
                t.end();
            }
            // Linux: the processes under it killed with it, as Chrome's are, not left to find
            // their parent gone and end by themselves a moment later.
            #[cfg(target_os = "linux")]
            crate::chrome::kill_tree(c.id());
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(p) = self.profile.take() {
            crate::chrome::closed(&p);
            // Its last processes hold files a moment after they are ended (on a loaded Windows,
            // seconds: up to 15 s waited, as the sweep after the run did before).
            let end = Instant::now() + Duration::from_secs(15);
            while std::fs::remove_dir_all(&p).is_err() && p.exists() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_firefox_that_cannot_be_started_leaves_no_profile_behind() {
        let e = start(Path::new("/no/such/firefox"), true, None).err().expect("no Firefox there").to_string();
        assert!(e.contains("could not start Firefox at"), "{e}");
        let root = crate::chrome::profiles_root(&crate::chrome::launch_temp());
        let mine = format!("virtuoso-firefox-{}-", std::process::id());
        let left: Vec<String> = std::fs::read_dir(&root).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.starts_with(&mine)).collect();
        assert!(left.is_empty(), "left behind: {left:?}");
    }

    /// A stand-in for Firefox at a path of its own in `dir`: it says where it "listens" as Firefox
    /// does, the address made of what each of its standard handles is (in, out, error): `pipe`, or
    /// what else it is.
    #[cfg(any(windows, target_os = "linux"))]
    fn std_handles_probe(dir: &Path) -> PathBuf {
        #[cfg(windows)]
        {
            // GetFileType: 3 is a pipe, 2 a character device (the null device, a console).
            let p = dir.join("probe.cmd");
            let ps = "$s='[DllImport(\"kernel32.dll\")] public static extern System.IntPtr GetStdHandle(int n); [DllImport(\"kernel32.dll\")] public static extern int GetFileType(System.IntPtr h);'; \
                $k=Add-Type -MemberDefinition $s -Name K -Namespace P -PassThru; \
                $t=(-10,-11,-12 | ForEach-Object { switch ($k::GetFileType($k::GetStdHandle($_))) { 3 {'pipe'} 2 {'char'} 1 {'disk'} default {'other'} } }) -join '-'; \
                [Console]::Error.WriteLine('WebDriver BiDi listening on ws://' + $t); Start-Sleep 30";
            std::fs::write(&p, format!("@powershell -NoProfile -NonInteractive -Command \"{}\"\r\n", ps.replace('"', "\\\""))).unwrap();
            p
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::PermissionsExt;
            let p = dir.join("probe.sh");
            std::fs::write(&p, "#!/bin/sh\nt=\nfor f in 0 1 2; do case \"$(readlink /proc/self/fd/$f)\" in pipe:*) k=pipe;; *) k=other;; esac; t=\"$t${t:+-}$k\"; done\necho \"WebDriver BiDi listening on ws://$t\" >&2\nsleep 30\n").unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        }
    }

    #[test]
    #[cfg(any(windows, target_os = "linux"))]
    fn firefox_is_given_pipes_for_all_its_standard_handles_never_the_null_device() {
        // On Windows, Firefox's launcher hands the browser a null-device stdout's raw value but
        // leaves it out of what the browser inherits: the browser's stdout is then a number that
        // can name another handle of its own, which its sandbox, passing it on to each child,
        // is refused (ERROR_INVALID_PARAMETER) for every tab, extension and utility process. On
        // a Windows runner, now and then, a Firefox whose new tab never got a document.
        let dir = tempfile::tempdir().unwrap();
        let probe = std_handles_probe(dir.path());
        let profile = dir.path().join("profile");
        std::fs::create_dir_all(&profile).unwrap();
        let (_process, url) = spawn(&probe, true, profile, "", crate::phases::Steps::off()).unwrap();
        assert_eq!(url, "ws://pipe-pipe-pipe", "what Firefox's standard handles were");
    }

    /// A stand-in for Firefox in `dir` that writes `lines` to its error output, then exits with
    /// status 3, or (`stays`) runs on without saying where it listens.
    #[cfg(any(windows, target_os = "linux"))]
    fn failing_firefox(dir: &Path, lines: &[&str], stays: bool) -> PathBuf {
        #[cfg(windows)]
        {
            let p = dir.join("firefox.cmd");
            let said: String = lines.iter().map(|l| format!("@(echo {l})>&2\r\n")).collect();
            let end = if stays { "@ping -n 30 127.0.0.1 >nul\r\n" } else { "@exit /b 3\r\n" };
            std::fs::write(&p, format!("{said}{end}")).unwrap();
            p
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::PermissionsExt;
            let p = dir.join("firefox.sh");
            let said: String = lines.iter().map(|l| format!("echo '{l}' >&2\n")).collect();
            let end = if stays { "exec sleep 30\n" } else { "exit 3\n" };
            std::fs::write(&p, format!("#!/bin/sh\n{said}{end}")).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        }
    }

    #[test]
    #[cfg(any(windows, target_os = "linux"))]
    fn a_firefox_that_exits_at_its_start_says_so_with_its_status_and_last_lines() {
        let dir = tempfile::tempdir().unwrap();
        let lines: Vec<String> = (1..=12).map(|n| format!("line {n}")).collect();
        let mut said: Vec<&str> = lines.iter().map(String::as_str).collect();
        said.push("Error: no DISPLAY environment variable specified");
        let firefox = failing_firefox(dir.path(), &said, false);
        let profile = dir.path().join("profile");
        std::fs::create_dir_all(&profile).unwrap();
        let started = Instant::now();
        let e = spawn(&firefox, true, profile, "", crate::phases::Steps::off()).err().expect("it exited").to_string();
        assert!(started.elapsed() < Duration::from_secs(10), "told at once, not after the wait for the port: {:?}", started.elapsed());
        assert!(e.starts_with("Firefox exited (") && e.contains('3') && e.contains("before opening its WebDriver BiDi port"), "{e}");
        assert!(e.ends_with("no DISPLAY environment variable specified"), "its last line: {e}");
        assert!(e.contains("line 4") && !e.contains("line 3"), "its last ten lines: {e}");
        // One that wrote nothing: the exit alone.
        let quiet = tempfile::tempdir().unwrap();
        let firefox = failing_firefox(quiet.path(), &[], false);
        let e = spawn(&firefox, true, quiet.path().to_path_buf(), "", crate::phases::Steps::off()).err().expect("it exited").to_string();
        assert!(e.starts_with("Firefox exited (") && e.ends_with("before opening its WebDriver BiDi port"), "{e}");
    }

    #[test]
    #[cfg(any(windows, target_os = "linux"))]
    fn a_firefox_that_never_says_where_it_listens_fails_at_the_wait_with_its_last_lines() {
        let dir = tempfile::tempdir().unwrap();
        let firefox = failing_firefox(dir.path(), &["starting"], true);
        let profile = dir.path().join("profile");
        std::fs::create_dir_all(&profile).unwrap();
        let e = spawn_within(&firefox, true, profile, "", Duration::from_millis(1500), crate::phases::Steps::off()).err().expect("it never listened").to_string();
        assert!(e.starts_with("Firefox did not open its WebDriver BiDi port within 1.5s") && e.ends_with("starting"), "{e}");
    }

    #[test]
    fn firefox_starts_with_no_crash_reporter_and_a_desktops_window() {
        let env = launch_env();
        assert!(env.contains(&("MOZ_CRASHREPORTER_DISABLE", "1")), "{env:?}");
        assert!(env.contains(&("MOZ_HEADLESS_WIDTH", "1280")) && env.contains(&("MOZ_HEADLESS_HEIGHT", "800")), "{env:?}");
    }

    #[test]
    fn firefox_starts_with_remote_settings_off_so_it_does_not_sync_from_mozilla() {
        let env = launch_env();
        assert!(env.contains(&("MOZ_REMOTE_SETTINGS_DISABLED", "1")), "{env:?}");
    }

    /// Whether process `pid` is still running (a zombie, ended but not yet reaped, is not).
    #[cfg(any(windows, target_os = "linux"))]
    fn alive(pid: u32) -> bool {
        #[cfg(windows)]
        return crate::chrome::running(pid);
        #[cfg(target_os = "linux")]
        return std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| s.rsplit(')').next().and_then(|r| r.split_whitespace().next()) != Some("Z"));
    }

    #[test]
    #[cfg(any(windows, target_os = "linux"))]
    fn a_template_firefox_that_does_not_close_is_ended_with_its_processes_and_its_folder_removed() {
        let making = tempfile::tempdir().unwrap().keep();
        std::fs::write(making.join("parent.lock"), "").unwrap();
        // A Firefox that does not close: a process that does not end, and one it started, both
        // working in the folder (which, on Windows, keeps it from being removed while they run).
        #[cfg(windows)]
        let mut command = Command::new("cmd");
        #[cfg(windows)]
        command.args(["/c", "start /b ping -n 60 127.0.0.1 >nul & ping -n 60 127.0.0.1 >nul"]);
        #[cfg(target_os = "linux")]
        let mut command = Command::new("sh");
        #[cfg(target_os = "linux")]
        command.args(["-c", "sleep 60 & echo $! > started.tmp && mv started.tmp started; wait"]);
        let child = command.current_dir(&making).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        // In its job at once, as `spawn` puts Firefox, before it starts the other.
        #[cfg(windows)]
        let tree = crate::chrome::tree::Tree::of(&child);
        #[cfg_attr(windows, allow(unused_mut, clippy::useless_vec))]
        let mut pids = vec![child.id()];
        #[cfg(target_os = "linux")]
        {
            assert!(wait_until(Instant::now() + Duration::from_secs(5), || making.join("started").exists()));
            pids.push(std::fs::read_to_string(making.join("started")).unwrap().trim().parse().unwrap());
        }
        #[cfg(windows)]
        std::thread::sleep(Duration::from_millis(500));
        let process = FirefoxProcess {
            child: Some(child),
            #[cfg(windows)]
            tree,
            profile: None,
        };

        let e = close_template(process, &making, Duration::from_millis(300)).expect_err("it did not close").to_string();

        assert!(e.contains("did not close"), "{e}");
        let gone = wait_until(Instant::now() + Duration::from_secs(5), || pids.iter().all(|&p| !alive(p)));
        let left: Vec<u32> = pids.iter().copied().filter(|&p| alive(p)).collect();
        assert!(gone, "still running: {left:?}");
        assert!(!making.exists(), "the half-made template was left at {}", making.display());
    }

    #[test]
    fn a_template_leaves_out_what_belongs_to_one_run() {
        for left in ["parent.lock", "lock", ".parentlock", "prefs.js", "user.js", "sessionstore.jsonlz4", "sessionstore-backups", "sessionCheckpoints.json", "cache2", "crashes", "minidumps"] {
            assert!(!kept_in_template(left), "{left}");
        }
        for kept in ["extensions.json", "addonStartup.json.lz4", "startupCache", "compatibility.ini", "cert9.db", "storage", TEMPLATE_MARK] {
            assert!(kept_in_template(kept), "{kept}");
        }
    }

    #[test]
    fn a_folder_is_copied_with_its_folders_less_what_a_template_leaves_out() {
        let base = std::env::temp_dir().join(format!("virtuoso-copy-test-{}", std::process::id()));
        let (from, to) = (base.join("from"), base.join("to"));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(from.join("startupCache")).unwrap();
        std::fs::create_dir_all(from.join("sessionstore-backups")).unwrap();
        std::fs::write(from.join("startupCache").join("startupCache.8.little"), "s").unwrap();
        std::fs::write(from.join("sessionstore-backups").join("recovery.jsonlz4"), "r").unwrap();
        std::fs::write(from.join("extensions.json"), "e").unwrap();
        std::fs::write(from.join("prefs.js"), "p").unwrap();
        std::fs::create_dir_all(&to).unwrap();
        copy_template(&from, &to).unwrap();
        assert_eq!(std::fs::read_to_string(to.join("startupCache").join("startupCache.8.little")).unwrap(), "s");
        assert_eq!(std::fs::read_to_string(to.join("extensions.json")).unwrap(), "e");
        assert!(!to.join("prefs.js").exists() && !to.join("sessionstore-backups").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Every file under `dir`, by its path from `dir`, with its bytes.
    fn tree(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        let mut files = std::collections::BTreeMap::new();
        let mut left = vec![dir.to_path_buf()];
        while let Some(at) = left.pop() {
            for entry in std::fs::read_dir(&at).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    files.insert(path.strip_prefix(dir).unwrap().to_path_buf(), Vec::new());
                    left.push(path);
                } else {
                    files.insert(path.strip_prefix(dir).unwrap().to_path_buf(), std::fs::read(&path).unwrap());
                }
            }
        }
        files
    }

    /// A template-like folder of many files, some in folders in folders, each of its own size.
    fn many_files(from: &Path) {
        for d in 0..3 {
            let dir = from.join(format!("storage{d}")).join("default").join("deep");
            std::fs::create_dir_all(&dir).unwrap();
            for f in 0..8 {
                std::fs::write(dir.join(format!("file{f}.sqlite")), vec![(d * 8 + f) as u8; 100 * (d * 8 + f + 1)]).unwrap();
            }
        }
        std::fs::create_dir_all(from.join("empty")).unwrap();
        for f in 0..12 {
            std::fs::write(from.join(format!("top{f}.json")), format!("{{\"n\":{f}}}")).unwrap();
        }
    }

    #[test]
    fn a_template_of_many_files_in_folders_in_folders_is_copied_byte_for_byte() {
        let base = std::env::temp_dir().join(format!("virtuoso-copy-many-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let from = base.join("from");
        many_files(&from);
        for threads in [1, COPY_THREADS, 4] {
            let to = base.join(format!("to{threads}"));
            std::fs::create_dir_all(&to).unwrap();
            copy_tree(&from, &to, threads, &|a: &Path, b: &Path| std::fs::copy(a, b)).unwrap();
            assert_eq!(tree(&to), tree(&from), "{threads} at a time");
            std::fs::remove_dir_all(&to).unwrap();
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_templates_files_are_copied_several_at_a_time() {
        use std::sync::{Condvar, Mutex};
        let base = std::env::temp_dir().join(format!("virtuoso-copy-together-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (from, to) = (base.join("from"), base.join("to"));
        many_files(&from);
        std::fs::create_dir_all(&to).unwrap();
        // Each copy waits (up to a time, so a one-at-a-time copy fails rather than hangs) until
        // four are under way at once.
        let (in_flight, changed) = (Mutex::new((0usize, 0usize)), Condvar::new());
        let copy = |a: &Path, b: &Path| {
            let mut n = in_flight.lock().unwrap();
            n.0 += 1;
            n.1 = n.1.max(n.0);
            changed.notify_all();
            let (mut n, waited) = changed.wait_timeout_while(n, Duration::from_secs(5), |n| n.1 < 4).unwrap();
            n.0 -= 1;
            drop(n);
            if waited.timed_out() {
                return Err(std::io::Error::other("copied one at a time"));
            }
            std::fs::copy(a, b)
        };
        let result = copy_tree(&from, &to, 4, &copy);
        let together = in_flight.lock().unwrap().1;
        assert!(result.is_ok(), "{result:?}, at most {together} at once");
        assert_eq!(tree(&to), tree(&from));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_file_that_cannot_be_copied_fails_the_whole_copy_and_is_named() {
        let base = std::env::temp_dir().join(format!("virtuoso-copy-fail-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let from = base.join("from");
        many_files(&from);
        let bad = from.join("storage1").join("default").join("deep").join("file5.sqlite");
        for threads in [1, 4] {
            let to = base.join(format!("to{threads}"));
            std::fs::create_dir_all(&to).unwrap();
            let copy = |a: &Path, b: &Path| if a == bad { Err(std::io::Error::other("disk on fire")) } else { std::fs::copy(a, b) };
            let err = copy_tree(&from, &to, threads, &copy).unwrap_err().to_string();
            assert!(err.contains(&bad.display().to_string()) && err.contains("disk on fire"), "{threads} at a time: {err}");
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_profile_is_warmed_from_its_template_or_left_empty_when_the_copy_fails() {
        let base = std::env::temp_dir().join(format!("virtuoso-warm-test-{}", std::process::id()));
        let (from, to) = (base.join("from"), base.join("to"));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("extensions.json"), "e").unwrap();
        std::fs::create_dir_all(&to).unwrap();
        assert_eq!(warm_profile(None, &to), None);
        assert_eq!(warm_profile(Some(&from), &to), Some(true));
        assert!(to.join("extensions.json").exists());
        // A template gone from under it: the profile as empty as with none.
        assert_eq!(warm_profile(Some(&base.join("gone")), &to), Some(false));
        assert!(to.is_dir() && std::fs::read_dir(&to).unwrap().next().is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_traced_profiles_warm_start_is_told_as_it_went() {
        assert_eq!(warm_text(None, false), "no template: empty");
        assert_eq!(warm_text(Some(false), false), "template copy failed: empty");
        assert_eq!(warm_text(Some(true), true), "template made, then copied");
        assert_eq!(warm_text(Some(true), false), "template copied");
    }

    #[test]
    fn a_wait_until_ends_when_its_condition_comes_true_or_at_its_end() {
        let mut asked = 0;
        assert!(wait_until(Instant::now() + Duration::from_secs(5), || {
            asked += 1;
            asked == 3
        }));
        assert_eq!(asked, 3);
        assert!(!wait_until(Instant::now(), || false));
    }

    #[test]
    fn a_template_that_cannot_be_made_is_none_and_leaves_nothing_behind_and_a_stale_claim_is_taken_over() {
        // A Firefox that does not start: no template, the launch starts as before. A claim a
        // launch that died left is taken over (and let go of) after a minute.
        let path = std::env::temp_dir().join(format!("no-such-firefox-{}", std::process::id()));
        let dir = template_dir(&path, None);
        let claim = dir.with_extension("making");
        std::fs::write(&claim, "").unwrap();
        let fresh = template(&path, None);
        assert!(fresh.is_none() && claim.exists(), "a fresh claim is another launch's: left to it");
        let old = std::time::SystemTime::now() - Duration::from_secs(120);
        std::fs::File::options().write(true).open(&claim).unwrap().set_modified(old).unwrap();
        assert!(template(&path, None).is_none(), "no Firefox to make it with");
        assert!(!claim.exists(), "the stale claim taken over and let go of");
        assert!(!dir.exists() && !dir.with_extension(format!("{}", std::process::id())).exists(), "nothing left of the attempt");
    }

    #[test]
    fn a_template_is_one_per_firefox_and_preferences() {
        let exe = std::env::current_exe().unwrap();
        let phone = crate::web::emulation("pixel-7").unwrap();
        assert_eq!(template_dir(&exe, None), template_dir(&exe, None));
        assert_ne!(template_dir(&exe, None), template_dir(&exe, Some(&phone)), "a phone's preferences: a template of its own");
        assert_ne!(template_dir(&exe, None), template_dir(Path::new("/no/such/firefox"), None), "another Firefox: another");
    }

    #[test]
    fn where_firefox_listens_is_read_from_its_announcement() {
        assert_eq!(listening_url("WebDriver BiDi listening on ws://127.0.0.1:51234"), Some("ws://127.0.0.1:51234".to_string()));
        assert_eq!(listening_url("1764000000000\tRemote Agent\tINFO\tWebDriver BiDi listening on ws://127.0.0.1:9222/"), Some("ws://127.0.0.1:9222".to_string()));
        assert_eq!(listening_url("Read port: 0"), None);
    }

    #[test]
    fn a_firefox_launched_as_a_phone_has_a_fingers_touch_and_firefox_for_androids_user_agent() {
        // Touch and a coarse pointer are the whole browser's (BiDi has no command for them): set
        // in the profile it starts with.
        let phone = crate::web::emulation("pixel-7").unwrap();
        let p = prefs(Some(&phone));
        for pref in [
            r#"user_pref("dom.w3c_touch_events.enabled", 1);"#,
            r#"user_pref("dom.w3c_touch_events.legacy_apis.enabled", true);"#,
            r#"user_pref("dom.maxtouchpoints.testing.value", 5);"#,
            r#"user_pref("ui.primaryPointerCapabilities", 1);"#,
            r#"user_pref("ui.allPointerCapabilities", 1);"#,
            &format!(r#"user_pref("general.useragent.override", "{}");"#, phone.firefox_user_agent),
            // As Chrome's phone has it (navigator.platform): BiDi's user agent leaves it be.
            r#"user_pref("general.platform.override", "Linux armv81");"#,
        ] {
            assert!(p.contains(pref), "{pref}");
        }
        assert!(p.starts_with(PREFS), "and a desktop's own");
        assert_eq!(prefs(None), PREFS, "a desktop: a mouse, Firefox's own user agent");
    }

    #[test]
    fn a_profile_starts_its_tabs_in_content_processes_of_their_own_making() {
        // On a Windows runner a fresh Firefox's first tab could wait for ever for a document
        // (DiscardedBrowsingContextError), and the Firefox started afresh in its place as well: a
        // tab handed the content process Firefox prelaunched at its start, the race in it.
        // As Playwright's Firefox has it: no prelaunched process, web content not split per site.
        for p in [prefs(None), prefs(Some(&crate::web::emulation("pixel-7").unwrap()))] {
            for pref in [
                r#"user_pref("dom.ipc.processPrelaunch.enabled", false);"#,
                r#"user_pref("fission.webContentIsolationStrategy", 0);"#,
                r#"user_pref("fission.bfcacheInParent", false);"#,
            ] {
                assert!(p.contains(pref), "{pref}");
            }
        }
    }

    #[test]
    fn a_profile_starts_with_firefoxs_background_work_off() {
        // Work no page sees: the disk cache (the memory cache still caches within the run),
        // background network services, the browser's own UI animations, form autofill and the
        // password manager, the hang monitor, and an accessibility engine a host's client would
        // start (virtuoso reads the page itself).
        for p in [prefs(None), prefs(Some(&crate::web::emulation("pixel-7").unwrap()))] {
            for pref in [
                r#"user_pref("browser.cache.disk.enable", false);"#,
                r#"user_pref("services.settings.server", "data:,#remote-settings-off");"#,
                r#"user_pref("app.normandy.enabled", false);"#,
                r#"user_pref("network.captive-portal-service.enabled", false);"#,
                r#"user_pref("network.connectivity-service.enabled", false);"#,
                r#"user_pref("browser.safebrowsing.malware.enabled", false);"#,
                r#"user_pref("browser.safebrowsing.phishing.enabled", false);"#,
                r#"user_pref("browser.safebrowsing.downloads.enabled", false);"#,
                r#"user_pref("browser.safebrowsing.update.enabled", false);"#,
                r#"user_pref("media.gmp-manager.updateEnabled", false);"#,
                r#"user_pref("browser.region.update.enabled", false);"#,
                r#"user_pref("extensions.update.enabled", false);"#,
                r#"user_pref("extensions.systemAddon.update.enabled", false);"#,
                r#"user_pref("browser.topsites.contile.enabled", false);"#,
                r#"user_pref("toolkit.telemetry.archive.enabled", false);"#,
                r#"user_pref("toolkit.cosmeticAnimations.enabled", false);"#,
                r#"user_pref("extensions.formautofill.addresses.enabled", false);"#,
                r#"user_pref("extensions.formautofill.creditCards.enabled", false);"#,
                r#"user_pref("signon.rememberSignons", false);"#,
                r#"user_pref("hangmonitor.timeout", 0);"#,
                r#"user_pref("dom.ipc.reportProcessHangs", false);"#,
                r#"user_pref("accessibility.force_disabled", 1);"#,
            ] {
                assert!(p.contains(pref), "{pref}");
            }
        }
    }

    #[test]
    fn each_preference_is_set_once() {
        let mut names: Vec<&str> = PREFS.lines().filter_map(|l| l.strip_prefix("user_pref(\"")?.split('"').next()).collect();
        let all = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), all, "a preference set twice");
    }

    #[test]
    fn firefox_is_looked_for_where_each_os_installs_it() {
        let env = |k: &str| (k == "ProgramFiles").then(|| r"C:\Program Files".to_string());
        assert_eq!(firefox_candidates("windows", &env), vec![PathBuf::from(r"C:\Program Files\Mozilla Firefox\firefox.exe")]);
        assert_eq!(firefox_candidates("macos", &env), vec![PathBuf::from("/Applications/Firefox.app/Contents/MacOS/firefox")]);
        assert!(firefox_candidates("linux", &env).contains(&PathBuf::from("/usr/bin/firefox")));
    }
}

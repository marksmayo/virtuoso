//! Runs the benchmark: every scenario, every tool, several times, with the device reset to the
//! same state before each run.
//!
//! Tools take turns within each iteration (a, b, c, a, b, c...) so a slow drift of the
//! emulator over time spreads across all of them instead of landing on one.

use crate::measure::{run, Measurement, Runner};
use crate::metrics::{keeps_best, RunRecord, StaticInfo};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tool {
    pub name: String,
    pub runner: Runner,
    /// The program and the arguments before the flow file.
    pub test_argv: Vec<String>,
    pub version_argv: Vec<String>,
    pub env: Vec<(String, String)>,
    /// The folder flows are run from (as the tool sees it: a Linux path for WSL tools).
    pub flows_dir: String,
    /// Each app suite's flows folder (as the tool sees it), by the suite's scenario prefix:
    /// `app` for the Speedrun Bench app's `app/<flow>`, `tam` for Tester Army's mobile
    /// benchmark's. A suite the tool has no tests for is not there.
    #[serde(default)]
    pub suite_dirs: BTreeMap<String, String>,
    /// The extension of its test files: `yaml` for flows, `e2e.ts` for e2e's tests.
    pub flow_ext: String,
    /// Scenarios the tool has no test for (Appium has no flow file to reject).
    #[serde(default)]
    pub skips: Vec<String>,
    /// Files whose size is the tool's install footprint (as the harness sees them).
    pub install_files: Vec<String>,
    /// Names of the tool's processes on the device, for the agent memory sample.
    pub agent_processes: Vec<String>,
    /// A field's own copies of flows that need them (a phone's screen points): a subfolder of
    /// a suite's folder; a flow with a copy there runs the copy, the rest the suite's own.
    #[serde(default)]
    pub flow_variant: Option<String>,
}

/// Stands for the device's serial in a tool's test command and environment: each tool names
/// the device its own way, and one that is not told picks a device itself (or gives up when
/// two are connected).
pub const DEVICE: &str = "{device}";

impl Tool {
    /// The tool with its test command and environment naming `serial` as the device.
    pub fn on_device(&self, serial: &str) -> Tool {
        let fill = |s: &String| s.replace(DEVICE, serial);
        Tool {
            test_argv: self.test_argv.iter().map(fill).collect(),
            env: self.env.iter().map(|(k, v)| (k.clone(), fill(v))).collect(),
            ..self.clone()
        }
    }
}

/// A field's results. Read from a file, those recorded before the project was renamed come back
/// under its name now (see [`RecordedResults`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "RecordedResults")]
pub struct Results {
    pub meta: BTreeMap<String, String>,
    pub tools: Vec<String>,
    pub statics: BTreeMap<String, StaticInfo>,
    pub runs: Vec<RunRecord>,
}

/// Results as a file holds them. Presto was virtuoso until December 2026, and results recorded
/// before then name it so: its tools (`virtuoso`, `virtuoso-base`, `virtuoso-windows`,
/// `virtuoso-wsl`), its version and the field's notes read as Presto's, so every table and
/// chart names it Presto. Every other tool's records are kept as they are.
#[derive(Deserialize)]
struct RecordedResults {
    meta: BTreeMap<String, String>,
    tools: Vec<String>,
    statics: BTreeMap<String, StaticInfo>,
    runs: Vec<RunRecord>,
}

const OLD_NAME: &str = "virtuoso";

/// A tool's name, or a version's, under the project's name now.
fn renamed(name: String) -> String {
    match name.strip_prefix(OLD_NAME) {
        Some(rest) if rest.is_empty() || rest.starts_with(['-', ' ']) => format!("presto{rest}"),
        _ => name,
    }
}

impl From<RecordedResults> for Results {
    fn from(r: RecordedResults) -> Results {
        let statics = r.statics.into_iter().map(|(tool, s)| (renamed(tool), StaticInfo { version: renamed(s.version), ..s })).collect();
        let runs = r
            .runs
            .into_iter()
            .map(|run| RunRecord { tool: renamed(run.tool), version: run.version.map(renamed), ..run })
            .collect();
        let meta = r.meta.into_iter().map(|(k, v)| (k, v.replace(OLD_NAME, "presto"))).collect();
        Results { meta, tools: r.tools.into_iter().map(renamed).collect(), statics, runs }
    }
}

/// What a field whose presto is its native Windows build says about it (see
/// [`native_windows_scored`]).
pub const NATIVE_WINDOWS_SCORED: &str = "presto here is its native Windows build, as every other tool here runs natively; its Linux build, run in WSL, is not scored";

/// A Windows runner's results with presto's native Windows build (`presto-windows`) as the
/// field's presto: every other tool there runs natively, so it compares like for like. Its
/// runs and static figures become presto's; the Linux build's (run in WSL) are kept as
/// `presto-wsl`, which no medal table lists. Results with no native build's runs (every other
/// field, or results already scored this way) come back as they were.
pub fn native_windows_scored(mut r: Results) -> Results {
    if !r.runs.iter().any(|x| x.tool == "presto-windows") {
        return r;
    }
    for run in &mut r.runs {
        run.tool = match run.tool.as_str() {
            "presto" => "presto-wsl".into(),
            "presto-windows" => "presto".into(),
            _ => continue,
        };
    }
    for (from, to) in [("presto", "presto-wsl"), ("presto-windows", "presto")] {
        if let Some(s) = r.statics.remove(from) {
            r.statics.insert(to.into(), s);
        }
    }
    if !r.tools.iter().any(|t| t == "presto") {
        r.tools.insert(0, "presto".into());
    }
    if let Some(w) = r.meta.get_mut("Where each tool ran") {
        *w = crate::tools::native_windows_placement(w);
    }
    r.meta.insert("Scored build".into(), NATIVE_WINDOWS_SCORED.into());
    r
}

/// Puts the device back where every run starts: no test agents or forwards, Settings and the
/// bench app with no saved state, animations at their defaults, the home screen.
pub fn reset_device(serial: &str, tools: &[Tool]) {
    reset_device_with(serial, tools, &|args: &[&str]| {
        Command::new("adb").args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
    });
}

/// The reset with `adb` starting each adb client (its arguments; the caller waits for it). The
/// forwards are the host's and the shell stops the device's agents: the two clients run at
/// once, and the reset ends when both have.
pub fn reset_device_with(serial: &str, tools: &[Tool], adb: &dyn Fn(&[&str]) -> std::io::Result<Child>) {
    let forward = adb(&["-s", serial, "forward", "--remove-all"]);
    if let Ok(mut c) = adb(&["-s", serial, "shell", &reset_script(tools)]) {
        let _ = c.wait();
    }
    if let Ok(mut c) = forward {
        let _ = c.wait();
    }
}

/// What puts the browser `pkg` (Chrome, or the field's Chromium) on an Android device back where
/// every web run starts, whichever tool ran before: no flags file in /data/local/tmp (both read
/// the same one), no debug app (so it would read none), and the browser stopped. Each tool then
/// starts the browser it sets up itself, and none starts one with the flags another tool (or a
/// crashed run) left. Each step runs whatever the one before did.
pub fn chrome_reset_script(pkg: &str) -> String {
    format!("rm -f /data/local/tmp/chrome-command-line; am clear-debug-app; am force-stop {pkg}")
}

/// The browser app of the web field on an Android device: the package PRESTO_ANDROID_BROWSER
/// names (`var`; a Chromium build, `org.chromium.chrome`), else Chrome, as presto and the other
/// tools read it.
pub fn android_browser_package(var: Option<&str>) -> String {
    var.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("com.android.chrome").to_string()
}

/// The reset of the browser `pkg` on the device `serial` (chrome_reset_script), with `adb`
/// starting the adb client (its arguments), waited for.
pub fn reset_chrome_with(serial: &str, pkg: &str, adb: &dyn Fn(&[&str]) -> std::io::Result<Child>) {
    if let Ok(mut c) = adb(&["-s", serial, "shell", &chrome_reset_script(pkg)]) {
        let _ = c.wait();
    }
}

/// The shell script of the reset: every tool's agent stopped, a shell process by `kill`, an app
/// (a name with a dot: maestro-runner's, Maestro's and Appium's drivers) by `am force-stop`.
/// The apps every iOS run starts afresh: Settings (it reopens where it was left, list scrolled),
/// speedrun's benchmark app and Tester Army's.
const IOS_APPS: [&str; 3] = ["com.apple.Preferences", "dev.speedrun.bench", "dev.e2e.benchmark"];

/// The simulator preferences a tool writes and leaves set, each put back to the simulator's
/// default (absent) before every run: maestro-runner 1.1.29 turns Reduce Motion on and password
/// AutoFill off (pkg/driver/devicelab_ios_legacy/simprefs.go), and every tool run after it
/// inherited them.
pub const IOS_TOOL_PREFS: [(&str, &str); 2] = [("com.apple.Accessibility", "ReduceMotionEnabled"), ("com.apple.WebUI", "AutoFillPasswords")];

/// What puts an iOS simulator back where every run starts, as `reset_script` does an Android
/// device: the benchmark apps stopped with no saved state, the preferences a tool left
/// (`IOS_TOOL_PREFS`) back at their defaults, light mode (after a failed run, the simulator is
/// rebooted first: `ios_reboot_script`). (sh, on the Mac.)
pub fn ios_reset_script(udid: &str) -> String {
    // simctl found once: `xcrun simctl` looks up the SDK on every call.
    let mut s = String::from("S=$(xcrun -f simctl); ");
    // Read by an app as it launches: every app is stopped here and launched afresh by the run.
    for (domain, key) in IOS_TOOL_PREFS {
        s += &format!("( \"$S\" spawn {udid} defaults delete {domain} {key} 2>/dev/null ) & ");
    }
    // Each app stopped and cleared at once with the others, its data folder remembered between
    // resets (a reinstall moves it: one that is gone is looked up again).
    for app in IOS_APPS {
        let note = format!("${{TMPDIR:-/tmp}}/presto-bench-container-{udid}-{app}");
        s += &format!(
            "( \"$S\" terminate {udid} {app} 2>/dev/null; \
             d=$(cat \"{note}\" 2>/dev/null); \
             [ -d \"$d\" ] || {{ d=$(\"$S\" get_app_container {udid} {app} data 2>/dev/null) && echo \"$d\" > \"{note}\"; }}; \
             [ -n \"$d\" ] && [ -d \"$d\" ] && rm -rf \"$d/Documents\"/* \"$d/Library\"/* \"$d/tmp\"/* 2>/dev/null ) & "
        );
    }
    s + &format!("wait; [ \"$(\"$S\" ui {udid} appearance)\" = light ] || \"$S\" ui {udid} appearance light")
}

/// The simulator shut down and booted again, ready once `bootstatus` says so: what a failed
/// run left (a system prompt over every app) gone. Restarting SpringBoard alone cleared the
/// prompt but left the simulator unable to rotate or to answer the photos prompt.
pub fn ios_reboot_script(udid: &str) -> String {
    format!("xcrun simctl shutdown {udid}; xcrun simctl boot {udid}; xcrun simctl bootstatus {udid} -b >/dev/null")
}

/// Whether the agent memory sampler can read anything for `tool`: it reads `adb shell ps`, so
/// on Android only, and only for a tool whose processes are named.
pub fn samples_agent_memory(platform: crate::tools::Platform, tool: &Tool) -> bool {
    platform == crate::tools::Platform::Android && !tool.agent_processes.is_empty()
}

/// Stops every tool's agent: the `xcodebuild test-without-building` hosts first, and waits for
/// them to exit (a host relaunches a stopped runner), then every XCTest runner on the simulator
/// (bundle ids ending `.xctrunner`). Left up, they slow whichever tool runs next. What is left
/// is listed, for the job's log.
pub fn ios_stop_agents_script(udid: &str) -> String {
    format!(
        "pkill -f 'xcodebuild.*test-without-building' 2>/dev/null; \
         for i in $(seq 1 50); do pgrep -f 'xcodebuild.*test-without-building' >/dev/null || break; sleep 0.2; done; \
         pkill -9 -f 'xcodebuild.*test-without-building' 2>/dev/null; \
         for b in $(xcrun simctl spawn {udid} launchctl list | grep -o 'UIKitApplication:[^[]*\\.xctrunner' | sed 's/^UIKitApplication://' | sort -u); do xcrun simctl terminate {udid} $b 2>/dev/null; done; \
         echo \"agents stopped; still running: $(pgrep -fl 'xcodebuild|xctrunner|WebDriverAgent' | tr '\\n' ';')\""
    )
}

/// The base build's presto in an A/B job (web-bench's `ab_base`).
pub const AB_BASE: &str = "presto-base";

/// One step of a scenario's runs: the tool at an index of the scenario's tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Every tool's agent stopped (iOS, before a tool's block).
    StopAgents,
    /// The tool's unrecorded warm-up run.
    Warmup(usize),
    /// The tool's recorded run of that iteration.
    Run(usize, usize),
}

/// The order of a scenario's runs. Android: the tools take turns each iteration, its reset
/// stopping every agent before every run. iOS: a test runner stays up between runs and an idle
/// one slows the others, so each tool runs as a block after every runner is stopped, its agent
/// started in its warm-up and kept for its runs.
pub fn schedule(platform: crate::tools::Platform, tools: &[&str], iterations: usize) -> Vec<Step> {
    schedule_from(platform, tools, iterations, 0)
}

/// `schedule`, its first iteration being round `first` of an A/B (a round a harness run,
/// run-web-android.sh's): who goes first alternates by round, not by iteration of this run.
pub fn schedule_from(platform: crate::tools::Platform, tools: &[&str], iterations: usize, first: usize) -> Vec<Step> {
    let mut steps = Vec::new();
    match platform {
        // The web like Android: each run starts a Chrome of its own, nothing kept between runs.
        crate::tools::Platform::Android | crate::tools::Platform::Web => {
            steps.extend((0..tools.len()).map(Step::Warmup));
            // An A/B job (the base build among the tools): who goes first alternates by round.
            let ab = tools.contains(&AB_BASE);
            for i in 0..iterations {
                if ab && (first + i) % 2 == 1 {
                    steps.extend((0..tools.len()).rev().map(|t| Step::Run(t, i)));
                } else {
                    steps.extend((0..tools.len()).map(|t| Step::Run(t, i)));
                }
            }
        }
        crate::tools::Platform::Ios => {
            for t in 0..tools.len() {
                steps.push(Step::StopAgents);
                steps.push(Step::Warmup(t));
                steps.extend((0..iterations).map(|i| Step::Run(t, i)));
            }
        }
    }
    steps
}

pub fn reset_script(tools: &[Tool]) -> String {
    // The system server can restart under the runs (the Windows runner's emulator: "Can't find
    // service: settings"): the services every tool's launch needs, waited for first, at most a
    // minute, before any run's timer.
    let mut s = String::from(
        "i=0; while [ $i -lt 60 ] && ! { service check activity | grep -q ': found' && service check package | grep -q ': found' && service check settings | grep -q ': found' && service check window | grep -q ': found'; }; do sleep 1; i=$((i+1)); done; ",
    );
    for name in tools.iter().flat_map(|t| &t.agent_processes) {
        if name.contains('.') {
            s += &format!("am force-stop {name}; am force-stop {name}.test; ");
        } else {
            s += &format!("p=$(pidof {name}) && kill $p; ");
        }
    }
    s + "pm clear com.android.settings >/dev/null; pm clear dev.speedrun.bench >/dev/null 2>&1; pm clear dev.e2e.benchmark >/dev/null 2>&1;         for k in window_animation_scale transition_animation_scale animator_duration_scale; do settings put global $k 1; done;         settings put system accelerometer_rotation 0; settings put system user_rotation 0; settings put secure stylus_handwriting_enabled 0; cmd uimode night no >/dev/null;         input keyevent KEYCODE_HOME; sleep 1"
}

/// Samples the resident memory of the tool's device processes every half second while a run
/// goes on, and keeps the highest total. With a breakdown asked for (PRESTO_BENCH_AGENT_MEMINFO,
/// a diagnostic: off in field runs), also `dumpsys meminfo` of the first process at each new peak.
pub struct AgentSampler {
    stop: Arc<AtomicBool>,
    peak: Arc<Mutex<Option<f64>>>,
    breakdown: Arc<Mutex<Option<String>>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

/// PRESTO_BENCH_AGENT_MEMINFO's `value` set (not empty): the agents' memory broken down at
/// their peaks.
pub fn meminfo_wanted(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| !v.is_empty())
}

/// Whether a sample of `kb` calls for a breakdown: the first, or 1 MB past the last one taken.
pub fn worth_a_breakdown(last_taken: Option<f64>, kb: f64) -> bool {
    last_taken.is_none_or(|was| kb >= was + 1024.0)
}

/// One look at the agent's memory: its RSS from `ps` kept as the peak, and with a breakdown asked
/// for, `dumpsys meminfo` of the first process at each new peak. `shell` runs a device command.
pub struct Sample {
    pub names: Vec<String>,
    pub breakdown: bool,
    pub taken: Option<f64>,
    pub peak: Arc<Mutex<Option<f64>>>,
    pub dump: Arc<Mutex<Option<String>>>,
}

impl Sample {
    pub fn once(&mut self, shell: &dyn Fn(&str) -> Option<String>) {
        let Some(kb) = shell("ps -A -o RSS,NAME").and_then(|ps| rss_of(&ps, &self.names)) else { return };
        let peak = self.peak.lock().unwrap().map_or(kb, |old| old.max(kb));
        *self.peak.lock().unwrap() = Some(peak);
        let Some(name) = self.names.first().filter(|_| self.breakdown && worth_a_breakdown(self.taken, kb)) else { return };
        // None taken (the device did not answer): the next sample asks again.
        let Some(m) = shell(&breakdown_command(name)) else { return };
        *self.dump.lock().unwrap() = Some(format!("{name} at {kb:.0} KB RSS\n{m}"));
        self.taken = Some(kb);
    }
}

/// The device command that breaks a process's memory down: `dumpsys meminfo` for an app, and for
/// a process ActivityManager does not know (presto's and speedrun's agents are app_process
/// processes the shell starts: "No process found"), its own mappings from /proc, summed by name.
pub fn breakdown_command(name: &str) -> String {
    format!(
        "m=$(dumpsys meminfo {name}); case \"$m\" in *\"No process found\"*) p=$(pidof {name}); \
         echo \"smaps of {name} ($p)\"; cat /proc/$p/smaps_rollup; \
         awk '/^[0-9a-f]+-/{{n=$6}} /^Rss:/{{r[n]+=$2}} END{{for(k in r) print r[k], k}}' /proc/$p/smaps | sort -rn | head -40;; \
         *) echo \"$m\";; esac"
    )
}

/// Where a run's breakdown is kept, beside its outputs.
pub fn meminfo_file(outputs: &std::path::Path, scenario: &str, run: &str) -> std::path::PathBuf {
    outputs.join("meminfo").join(format!("{}-{run}.txt", scenario.replace('/', "_")))
}

/// A run's breakdown, if one was taken, written beside its outputs (when they are kept).
pub fn keep_breakdown(outputs: Option<&std::path::Path>, scenario: &str, run: &str, text: Option<String>) {
    let (Some(out), Some(text)) = (outputs, text) else { return };
    let f = meminfo_file(out, scenario, run);
    let _ = f.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(f, text);
}

/// The total RSS (KB) of the named processes in `ps -A -o RSS,NAME` output.
pub fn rss_of(ps: &str, names: &[String]) -> Option<f64> {
    let mut total = 0.0;
    let mut found = false;
    for line in ps.lines() {
        let mut f = line.split_whitespace();
        let (Some(rss), Some(name)) = (f.next(), f.next()) else { continue };
        if names.iter().any(|n| n == name) {
            if let Ok(kb) = rss.parse::<f64>() {
                total += kb;
                found = true;
            }
        }
    }
    found.then_some(total)
}

impl AgentSampler {
    pub fn start(serial: &str, names: Vec<String>, breakdown: bool) -> AgentSampler {
        let stop = Arc::new(AtomicBool::new(false));
        let peak = Arc::new(Mutex::new(None));
        let dump = Arc::new(Mutex::new(None));
        let (s, p, d, serial) = (stop.clone(), peak.clone(), dump.clone(), serial.to_string());
        let handle = std::thread::spawn(move || {
            let adb = |cmd: &str| Command::new("adb").args(["-s", &serial, "shell", cmd]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
            let mut sample = Sample { names, breakdown, taken: None, peak: p, dump: d };
            while !s.load(Ordering::Relaxed) {
                sample.once(&adb);
                std::thread::sleep(Duration::from_millis(500));
            }
        });
        AgentSampler { stop, peak, breakdown: dump, handle: Some(handle) }
    }

    pub fn finish(self) -> Option<f64> {
        self.finish_with_breakdown().0
    }

    /// The peak, and the breakdown taken at it (with one asked for).
    pub fn finish_with_breakdown(mut self) -> (Option<f64>, Option<String>) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        let peak = *self.peak.lock().unwrap();
        (peak, self.breakdown.lock().unwrap().take())
    }
}

pub fn install_bytes(files: &[String]) -> Option<f64> {
    let mut total = 0u64;
    for f in files {
        total += dir_size(std::path::Path::new(f))?;
    }
    Some(total as f64)
}

fn dir_size(p: &std::path::Path) -> Option<u64> {
    let md = std::fs::metadata(p).ok()?;
    if md.is_file() {
        return Some(md.len());
    }
    let mut t = 0;
    for e in std::fs::read_dir(p).ok()?.flatten() {
        t += dir_size(&e.path()).unwrap_or(0);
    }
    Some(t)
}

/// Whether a run counts as passed: device scenarios must exit 0; the invalid flow must be
/// rejected (non-zero) without the run hanging.
pub fn passed(scenario: &str, m: &Measurement) -> bool {
    match scenario {
        "invalid" => m.exit != 0,
        _ => m.exit == 0,
    }
}

/// `old` with `new` added: presto's runs of every (tool, scenario) in `new` replace its old ones; the
/// competition's old runs stay unless they are of another version.
pub fn merge_runs(old: Vec<RunRecord>, new: Vec<RunRecord>) -> Vec<RunRecord> {
    // The new version of each tool and scenario rerun.
    let rerun: std::collections::HashMap<(String, String), Option<String>> =
        new.iter().map(|r| ((r.tool.clone(), r.scenario.clone()), r.version.clone())).collect();
    old.into_iter()
        .filter(|r| match rerun.get(&(r.tool.clone(), r.scenario.clone())) {
            None => true,
            // The competition keeps earlier batches of the same version: it is scored on its best.
            Some(version) => keeps_best(&r.tool) && (r.version.is_none() || version.is_none() || &r.version == version),
        })
        .chain(new)
        .collect()
}

/// A run the harness could not even start counts as a failed run with the reason, so one
/// broken invocation does not end a benchmark that has been going for hours.
pub fn measured(r: Result<Measurement>) -> Measurement {
    r.unwrap_or_else(|e| Measurement { wall_ms: 0.0, peak_rss_kb: None, cpu_ms: None, exit: -1, output: format!("harness: {e:#}"), processes: None })
}

/// Each tool's version and install size, by name: every tool at once (each `--version` is a
/// JVM, Node or WSL start), unrecorded. The CLI-start runs that are measured are `execute`'s.
pub fn statics_of(tools: &[Tool]) -> BTreeMap<String, StaticInfo> {
    std::thread::scope(|s| {
        let each: Vec<_> = tools
            .iter()
            .map(|t| {
                s.spawn(move || {
                    // The version run starts WSL first, so its files can be read after it.
                    let version = version_text(t);
                    (t.name.clone(), StaticInfo { install_bytes: install_bytes(&t.install_files), version })
                })
            })
            .collect();
        each.into_iter().filter_map(|h| h.join().ok()).collect()
    })
}

pub fn version_text(tool: &Tool) -> String {
    match run(&tool.runner, &tool.version_argv, &tool.env, &tool.flows_dir) {
        Ok(m) => m.output.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string(),
        Err(e) => format!("unknown ({e})"),
    }
}

pub struct Plan<'a> {
    pub serial: &'a str,
    /// Android (reset over adb) or an iOS simulator (reset with simctl).
    pub platform: crate::tools::Platform,
    /// On the web field on an Android device (PRESTO_BENCH_WEB_DEVICE=android), the browser's
    /// package (android_browser_package); on any other field, none.
    pub web_android_browser: Option<&'a str>,
    pub tools: &'a [Tool],
    /// Every tool the benchmark knows: the reset stops their agents too, as one that a run of
    /// other tools left behind (Argent's holds the UiAutomation connection) blocks these.
    pub known: &'a [Tool],
    pub scenarios: &'a [String],
    pub iterations: usize,
    pub version_runs: usize,
    /// The round this run's first iteration is (`--first-round`): an A/B run a round at a time
    /// alternates who goes first by it. 0 for a run of every round.
    pub first_round: usize,
    pub progress: &'a dyn Fn(&str),
    /// Called with every run so far after each run, to save progress.
    pub checkpoint: &'a dyn Fn(&[RunRecord]),
    /// Where each run's whole output goes (`<scenario>/<tool>-<iteration>.txt`), if anywhere.
    pub outputs: Option<&'a std::path::Path>,
}

impl Plan<'_> {
    pub fn reset_script(&self) -> String {
        reset_script(self.known)
    }

    /// The shell script that resets Chrome on the device before each web run, on the field of
    /// Chrome on an Android device; on any other field, none.
    pub fn web_reset_script(&self) -> Option<String> {
        self.web_android_browser.filter(|_| self.platform == crate::tools::Platform::Web).map(chrome_reset_script)
    }

    /// The device back where every run starts, as its platform does it.
    pub fn reset(&self) {
        match self.platform {
            crate::tools::Platform::Android => reset_device(self.serial, self.known),
            crate::tools::Platform::Ios => {
                let _ = Command::new("sh").args(["-c", &ios_reset_script(self.serial)]).output();
            }
            // A desktop run's browser is its own and each flow clears the site's state: nothing
            // to reset. Chrome on a device is shared: its flags and debug-app setting reset.
            crate::tools::Platform::Web => {
                if let Some(pkg) = self.web_android_browser {
                    reset_chrome_with(self.serial, pkg, &|args: &[&str]| {
                        Command::new("adb").args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
                    });
                }
            }
        }
    }

    /// iOS: the simulator rebooted, after a failed run.
    fn reboot(&self) {
        let _ = Command::new("sh").args(["-c", &ios_reboot_script(self.serial)]).output();
        (self.progress)("simulator rebooted after a failed run");
    }

    /// Keeps a run's whole output, when asked to.
    fn keep(&self, scenario: &str, name: &str, m: &Measurement) {
        if let Some(dir) = self.outputs {
            let dir = dir.join(scenario.replace('/', "_"));
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join(format!("{name}.txt")), &m.output);
        }
    }
}

pub fn execute(plan: &Plan) -> Result<Vec<RunRecord>> {
    let mut runs = Vec::new();
    let tools: Vec<Tool> = plan.tools.iter().map(|t| t.on_device(plan.serial)).collect();
    // Each presto build's agent, from its version text: on Android a build pushes its own over
    // another's, and a run that would do that is primed by an unrecorded run first.
    let mut agents: BTreeMap<String, String> = BTreeMap::new();
    for tool in &tools {
        for i in 0..plan.version_runs {
            let m = measured(run(&tool.runner, &tool.version_argv, &tool.env, &tool.flows_dir));
            agents.extend(agent_of(&m.output).map(|a| (tool.name.clone(), a.to_string())));
            runs.push(record(tool, "version", i, &m, None, m.exit == 0));
        }
    }
    let android = plan.platform == crate::tools::Platform::Android;
    // No recorded version runs (an A/B job's): the agent from one unrecorded.
    if android && plan.version_runs == 0 {
        for tool in tools.iter().filter(|t| !t.version_argv.is_empty()) {
            let m = measured(run(&tool.runner, &tool.version_argv, &tool.env, &tool.flows_dir));
            agents.extend(agent_of(&m.output).map(|a| (tool.name.clone(), a.to_string())));
        }
    }
    // The agent the device holds: the last run's (a run of a build with none leaves it).
    let mut on_device: Option<String> = None;
    let ios = plan.platform == crate::tools::Platform::Ios;
    // Whether the run before failed: on iOS the simulator is rebooted before the next run, what
    // the failure left (a system prompt) gone.
    let mut failed = false;
    for scenario in plan.scenarios {
        let active: Vec<(&Tool, (Vec<String>, String))> = tools.iter().filter_map(|t| invocation(t, scenario).map(|inv| (t, inv))).collect();
        let names: Vec<&str> = active.iter().map(|(t, _)| t.name.as_str()).collect();
        for step in schedule_from(plan.platform, &names, plan.iterations, plan.first_round) {
            match step {
                Step::StopAgents => {
                    if let Ok(out) = Command::new("sh").args(["-c", &ios_stop_agents_script(plan.serial)]).output() {
                        (plan.progress)(String::from_utf8_lossy(&out.stdout).trim());
                    }
                }
                // One unrecorded warm-up per tool: the first run after a fresh agent install or
                // a cold file cache is not what a user sees on the second run of the day.
                Step::Warmup(t) => {
                    let (tool, (argv, dir)) = &active[t];
                    if failed && ios {
                        plan.reboot();
                    }
                    plan.reset();
                    let m = measured(run(&tool.runner, argv, &tool.env, dir));
                    failed = !passed(scenario, &m);
                    plan.keep(scenario, &format!("{}-warmup", tool.name), &m);
                    if let Some(a) = agents.get(&tool.name) {
                        on_device = Some(a.clone());
                    }
                }
                Step::Run(t, i) => {
                    let (tool, (argv, dir)) = &active[t];
                    let (tool, argv, dir) = (*tool, argv.clone(), dir.clone());
                    // iOS: the reboot takes the tool's test runner with it; the tool starts it
                    // again on an unrecorded run first.
                    if failed && ios {
                        plan.reboot();
                        plan.reset();
                        let m = measured(run(&tool.runner, &argv, &tool.env, &dir));
                        plan.keep(scenario, &format!("{}-{i}-rewarm", tool.name), &m);
                    }
                    // Android: another build's agent last on the device. This build's push and
                    // its agent's first start go in an unrecorded run, as the warm-up's do in a
                    // field run.
                    let agent = agents.get(&tool.name);
                    if android && agent.is_some() && agent != on_device.as_ref() {
                        plan.reset();
                        let m = measured(run(&tool.runner, &argv, &tool.env, &dir));
                        plan.keep(scenario, &format!("{}-{i}-prime", tool.name), &m);
                    }
                    if let Some(a) = agent {
                        on_device = Some(a.clone());
                    }
                    plan.reset();
                    let sampler = (scenario != "invalid" && samples_agent_memory(plan.platform, tool)).then(|| AgentSampler::start(plan.serial, tool.agent_processes.clone(), meminfo_wanted(std::env::var_os("PRESTO_BENCH_AGENT_MEMINFO").as_deref())));
                    let m = measured(run(&tool.runner, &argv, &tool.env, &dir));
                    let (agent, breakdown) = sampler.map_or((None, None), AgentSampler::finish_with_breakdown);
                    keep_breakdown(plan.outputs, scenario, &format!("{}-{i}", tool.name), breakdown);
                    let ok = passed(scenario, &m);
                    failed = !ok;
                    plan.keep(scenario, &format!("{}-{i}", tool.name), &m);
                    (plan.progress)(&format!(
                        "{scenario:<11} {:<16} #{i} {:>8.0} ms  {}{}",
                        tool.name,
                        m.wall_ms,
                        if ok { "pass".to_string() } else { format!("FAIL (exit {})", m.exit) },
                        // A presto run starts no process but itself: more means a spawn crept in
                        // (on the web, the browser's are its own).
                        match m.processes {
                            Some(n) if n > 1 && tool.name.starts_with("presto") && plan.platform != crate::tools::Platform::Web => format!("  ({n} processes)"),
                            _ => String::new(),
                        }
                    ));
                    runs.push(record(tool, scenario, i, &m, agent, ok));
                    (plan.checkpoint)(&runs);
                }
            }
        }
    }
    Ok(runs)
}

/// The command line and the folder that run `scenario` with `tool`: a Settings scenario's flow
/// from the flows folder, an app suite's `<suite>/<flow>` from that suite's. None when the tool
/// has no test for it.
pub fn invocation(tool: &Tool, scenario: &str) -> Option<(Vec<String>, String)> {
    if tool.skips.iter().any(|s| s == scenario) {
        return None;
    }
    let (file, dir) = match scenario.split_once('/') {
        Some((suite, flow)) => (flow, tool.suite_dirs.get(suite)?.clone()),
        None => (scenario, tool.flows_dir.clone()),
    };
    let mut argv = tool.test_argv.clone();
    let name = format!("{file}.{}", tool.flow_ext);
    match &tool.flow_variant {
        Some(v) if scenario.contains('/') && std::path::Path::new(&dir).join(v).join(&name).is_file() => argv.push(format!("{v}/{name}")),
        _ => argv.push(name),
    }
    Some((argv, dir))
}

fn record(tool: &Tool, scenario: &str, i: usize, m: &Measurement, agent: Option<f64>, ok: bool) -> RunRecord {
    let error = (!ok).then(|| {
        let lines: Vec<&str> = m.output.lines().filter(|l| !l.trim().is_empty()).collect();
        lines[lines.len().saturating_sub(6)..].join("\n")
    });
    RunRecord {
        tool: tool.name.clone(),
        scenario: scenario.into(),
        iteration: i,
        wall_ms: m.wall_ms,
        peak_rss_kb: m.peak_rss_kb,
        cpu_ms: m.cpu_ms,
        processes: m.processes,
        passed: ok,
        agent_rss_kb: agent,
        error,
        ..Default::default()
    }
}

/// The most recently built `exe` under `repo/target`: `target/release` or any
/// `target/<dir>/release` (a build with its own CARGO_TARGET_DIR).
pub fn newest_build(repo: &std::path::Path, exe: &str) -> Option<std::path::PathBuf> {
    let target = repo.join("target");
    let mut candidates = vec![target.join("release").join(exe)];
    if let Ok(dirs) = std::fs::read_dir(&target) {
        candidates.extend(dirs.flatten().map(|d| d.path().join("release").join(exe)));
    }
    candidates
        .into_iter()
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
        .max_by_key(|(t, _)| *t)
        .map(|(_, p)| p)
}

/// Why the presto builds being compared cannot share a device, if they cannot: each deletes
/// the other's agent and pushes its own on every run. `versions` are (tool, `--version` text).
pub fn agent_mismatch(versions: &[(String, String)]) -> Option<String> {
    let agents: Vec<(&str, &str)> = versions.iter().filter_map(|(tool, v)| Some((tool.as_str(), agent_of(v)?))).collect();
    let first = agents.first()?;
    agents.iter().any(|(_, a)| a != &first.1).then(|| {
        let list: Vec<String> = agents.iter().map(|(t, a)| format!("{t}: {a}")).collect();
        format!("the presto builds embed different agents ({}); build them with the same PRESTO_AGENT_JAR", list.join(", "))
    })
}

/// The agent a presto build embeds, from its `--version` text (`presto 0.1.0 (agent 00aa)`).
pub fn agent_of(version: &str) -> Option<&str> {
    Some(version.split("(agent ").nth(1)?.split(')').next()?.trim())
}

/// Whether builds embedding different agents cannot be benchmarked together on the platform.
/// Android: a run that finds another build's agent last on the device is primed by an
/// unrecorded run of its own first (`execute`), so an A/B of an agent change can run there.
pub fn agent_mismatch_refused(platform: crate::tools::Platform) -> bool {
    platform == crate::tools::Platform::Ios
}

/// An app suite's flows, as `<suite>/<flow>` scenarios in name order: each `.yaml` in its flows
/// folder but the suite's `config.yaml` (subflows live in folders below it).
pub fn app_scenarios(dir: &std::path::Path, suite: &str) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let stem = name.strip_suffix(".yaml")?;
            (stem != "config" && e.path().is_file()).then(|| format!("{suite}/{stem}"))
        })
        .collect();
    out.sort();
    out
}

/// The tools of results merged into older ones: the old ones in their order, then any new.
/// The results of separate jobs (a CI run's, one per group of scenarios) as one: every job's
/// runs, the tools in the order they first appear, each tool's static figures, and the first
/// job's meta with any keys the others add.
pub fn combine_results(jobs: Vec<Results>) -> Results {
    let mut all = Results { meta: BTreeMap::new(), tools: vec![], statics: BTreeMap::new(), runs: vec![] };
    for job in jobs {
        for (k, v) in job.meta {
            all.meta.entry(k).or_insert(v);
        }
        all.tools = merge_tools(&all.tools, &job.tools);
        for (t, s) in job.statics {
            all.statics.entry(t).or_insert(s);
        }
        all.runs.extend(job.runs);
    }
    all
}

/// Several benchmark runs of one field as one (`presto-bench merge --pool`): every run in a
/// single batch, so each tool and scenario is scored on all of its runs together, the same for
/// every tool (unpooled, presto is scored on its latest batch and the competition on its best).
/// The meta's iterations line gives the pooled count. A tool recorded at different versions in
/// different inputs is an error: scoring would drop the runs of every version but one.
pub fn pool_results(inputs: Vec<Results>) -> Result<Results> {
    let mut versions: BTreeMap<String, std::collections::BTreeSet<String>> = BTreeMap::new();
    for input in &inputs {
        let recorded = input.statics.iter().map(|(t, s)| (t, &s.version)).chain(input.runs.iter().filter_map(|r| r.version.as_ref().map(|v| (&r.tool, v))));
        for (tool, version) in recorded {
            versions.entry(tool.clone()).or_default().insert(version.clone());
        }
    }
    if let Some((tool, vs)) = versions.iter().find(|(_, vs)| vs.len() > 1) {
        anyhow::bail!("{tool} was recorded at different versions ({}): runs of different versions cannot be pooled", vs.iter().cloned().collect::<Vec<_>>().join(", "));
    }
    let count = inputs.len();
    let mut all = combine_results(inputs);
    let batch = all.runs.iter().filter_map(|r| r.batch.clone()).min_by_key(|b| b.parse::<u64>().unwrap_or(u64::MAX));
    for r in &mut all.runs {
        r.batch = batch.clone();
    }
    // The usual number of recorded runs of a tool's scenario, its `--version` runs aside.
    let mut per: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for r in all.runs.iter().filter(|r| r.scenario != "version") {
        *per.entry((&r.tool, &r.scenario)).or_default() += 1;
    }
    let mut tally: BTreeMap<usize, usize> = BTreeMap::new();
    for n in per.values() {
        *tally.entry(*n).or_default() += 1;
    }
    if let Some((n, _)) = tally.iter().max_by_key(|(n, c)| (**c, **n)) {
        all.meta.insert("Iterations".into(), format!("{n} recorded runs per tool and scenario, pooled from {count} benchmark runs, after one warm-up each"));
    }
    Ok(all)
}

pub fn merge_tools(old: &[String], new: &[String]) -> Vec<String> {
    let mut out = old.to_vec();
    out.extend(new.iter().filter(|t| !old.contains(t)).cloned());
    out
}

/// `java.home` from `java -XshowSettings:properties -version`. The `java` on Windows' PATH is
/// often Oracle's javapath redirector, which starts the real one as a child: measured, it would
/// stand for Maestro's memory.
pub fn java_home(settings: &str) -> Option<String> {
    settings.lines().find_map(|l| l.trim().strip_prefix("java.home = ")).map(|h| h.trim().to_string())
}

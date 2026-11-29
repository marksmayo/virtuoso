//! The tools the benchmark runs, and how each runs on this kind of host.

use crate::measure::Runner;
use crate::orchestrate::{newest_build, Tool, DEVICE};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Where the benchmark runs.
#[derive(Debug, Clone)]
pub enum Host {
    /// Windows, with the POSIX-only tools in this WSL distribution.
    WindowsWsl { distro: String },
    /// Linux or macOS: every tool natively.
    Unix,
}

/// Where each tool ran, for the results' notes.
pub fn where_tools_ran(host: &Host, platform: Platform) -> String {
    match (host, platform) {
        (Host::WindowsWsl { distro }, Platform::Android | Platform::Ios) => format!(
            "speedrun (which runs on macOS/Linux only) and virtuoso's Linux build (a supplement, not scored) in WSL ({distro}); maestro-runner natively on Windows (its Linux build cannot forward ports through WSL to the Windows adb server); Maestro (Java 17) and Appium (Node.js, the server in the test's process) natively on Windows; virtuoso natively on Windows. All drive the same emulator through the same Windows adb server."
        ),
        (Host::Unix, Platform::Android) => "Every tool natively on the host, driving the same emulator through the same adb server.".into(),
        (Host::Unix, Platform::Ios) => "Every tool natively on the Mac, driving the same simulator; each tool's runs in a block of their own, every other tool's test runner stopped first.".into(),
        (_, Platform::Web) => where_web_tools_ran(Browser::from_env()),
    }
}

/// The browser a web field drives: Chrome, unless VIRTUOSO_BENCH_WEB_BROWSER names Firefox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Browser {
    Chrome,
    Firefox,
}

impl Browser {
    /// The browser called `name` (any case), if it is one a web field drives.
    pub fn named(name: &str) -> Option<Browser> {
        match name.to_ascii_lowercase().as_str() {
            "chrome" => Some(Browser::Chrome),
            "firefox" => Some(Browser::Firefox),
            _ => None,
        }
    }

    /// The browser a setting names, Chrome when it names none (or one there is no field for).
    pub fn parse(setting: Option<&str>) -> Browser {
        setting.and_then(Browser::named).unwrap_or(Browser::Chrome)
    }

    /// This run's: VIRTUOSO_BENCH_WEB_BROWSER.
    pub fn from_env() -> Browser {
        Browser::parse(std::env::var("VIRTUOSO_BENCH_WEB_BROWSER").ok().as_deref())
    }

    /// As a field's name has it: "Chrome", "Firefox".
    pub fn name(self) -> &'static str {
        match self {
            Browser::Chrome => "Chrome",
            Browser::Firefox => "Firefox",
        }
    }

    /// As settings and file names have it: "chrome", "firefox".
    pub fn id(self) -> &'static str {
        match self {
            Browser::Chrome => "chrome",
            Browser::Firefox => "firefox",
        }
    }
}

/// Where each tool ran in a web field, for the results' notes.
pub fn where_web_tools_ran(browser: Browser) -> String {
    match browser {
        Browser::Chrome => "Every tool natively on the host, each run driving a headless Chrome of its own (the same Chrome, in a 1280 x 800 window), against the same local server of the app.".into(),
        Browser::Firefox => "Every tool natively on the host, each run driving a headless Firefox of its own (the same pinned Firefox release, in a 1280 x 800 window; Playwright and e2e their own build of Firefox, Playwright's patched one, which stock Firefox cannot stand in for), against the same local server of the app.".into(),
    }
}

/// A Windows runner's "where each tool ran" with virtuoso's native build as the field's
/// virtuoso and its Linux build (in WSL) as the supplement: what results recorded before it
/// said becomes what a run now says.
pub fn native_windows_placement(old: &str) -> String {
    old.replace("virtuoso and speedrun (which runs on macOS/Linux only) in WSL", "speedrun (which runs on macOS/Linux only) and virtuoso's Linux build (a supplement, not scored) in WSL")
        .replace("virtuoso-windows natively on Windows as a supplement", "virtuoso natively on Windows")
}

impl Host {
    /// This machine: Windows with VIRTUOSO_BENCH_WSL's distribution (default VirtuosoUbuntu),
    /// else Unix.
    pub fn here() -> Host {
        if cfg!(windows) {
            Host::WindowsWsl { distro: env_or("VIRTUOSO_BENCH_WSL", "VirtuosoUbuntu") }
        } else {
            Host::Unix
        }
    }
}

/// The Maestro release every field runs (its latest, cli-2.12.1): unpacked into
/// bench/tools/maestro-<version> by the setup scripts.
pub const MAESTRO_VERSION: &str = "2.12.1";

pub fn env_or(k: &str, d: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| d.to_string())
}

pub fn tools(repo: &Path, host: &Host) -> Vec<Tool> {
    // On Windows, speedrun (POSIX only) and virtuoso's Linux build run in WSL, so they compare
    // like for like; on Linux and macOS everything runs natively.
    let (wsl, distro) = match host {
        Host::WindowsWsl { distro } => (Runner::Wsl { distro: distro.clone() }, distro.clone()),
        Host::Unix => (Runner::Native, String::new()),
    };
    let unix = matches!(host, Host::Unix);
    let flows = repo.join("bench").join("flows");
    let flows_s = flows.display().to_string();
    let to_wsl = |p: &Path| {
        if unix {
            return p.display().to_string();
        }
        let s = p.display().to_string().replace('\\', "/");
        match s.split_once(":/") {
            Some((drive, rest)) => format!("/mnt/{}/{rest}", drive.to_lowercase()),
            None => s,
        }
    };
    let unc = |linux: &str| if unix { linux.to_string() } else { format!(r"\\wsl.localhost\{distro}{}", linux.replace('/', r"\")) };
    // The newest build, whichever target dir it went to: a stale one measures old code.
    let virtuoso = env_or(
        "VIRTUOSO_WINDOWS_BIN",
        &newest_build(repo, "virtuoso.exe").unwrap_or_else(|| repo.join("target").join("release").join("virtuoso.exe")).display().to_string(),
    );
    let exe = if unix { "" } else { ".exe" };
    let mr = env_or("MAESTRO_RUNNER_BIN", &repo.join("bench").join("tools").join(format!("maestro-runner{exe}")).display().to_string());
    let mr_home = env_or("MAESTRO_RUNNER_HOME", &repo.parent().unwrap().join("maestro-runner").display().to_string());
    let mr_out = std::env::temp_dir().join("virtuoso-bench-maestro-runner").display().to_string();
    let speedrun = env_or("SPEEDRUN_BIN", "/opt/bench/speedrun/speedrun-v0.2.11-linux-x86_64/speedrun");
    // On a Unix host, the newest build in this checkout, else VIRTUOSO_LINUX_BIN.
    let local = || newest_build(repo, "virtuoso").unwrap_or_else(|| repo.join("target").join("release").join("virtuoso")).display().to_string();
    let virtuoso_linux = env_or("VIRTUOSO_LINUX_BIN", &if unix { local() } else { "/opt/bench/virtuoso".into() });
    let app_flows = app_flows(repo);
    let tam_flows = repo.join("bench").join("tam-flows");
    // The app suites' flows folders by scenario prefix, as a native tool and as a WSL one sees them.
    let suites = |dirs: &[(&str, &Path)], wsl: bool| -> BTreeMap<String, String> {
        dirs.iter().map(|(k, d)| (k.to_string(), if wsl { to_wsl(d) } else { d.display().to_string() })).collect()
    };
    let maestro_suites = [("app", app_flows.as_path()), ("tam", tam_flows.as_path())];
    // Maestro itself, launched as its maestro.bat does, but straight into the JVM so the
    // process measured is the one doing the work.
    let maestro_home = PathBuf::from(env_or("MAESTRO_HOME", &repo.join("bench").join("tools").join(format!("maestro-{MAESTRO_VERSION}")).join("maestro").display().to_string()));
    let java = real_java(unix);
    let maestro = |args: &[&str]| -> Vec<String> {
        let mut v: Vec<String> = vec![java.clone(), "--enable-native-access=ALL-UNNAMED".into(), "-classpath".into()];
        v.push(maestro_home.join("lib").join("*").display().to_string());
        v.push("maestro.cli.AppKt".into());
        v.extend(args.iter().map(|a| a.to_string()));
        v
    };
    let appium_dir = repo.join("bench").join("appium");
    let appium_home = PathBuf::from(env_or("APPIUM_HOME", &dirs_home().join(".appium").display().to_string()));
    let appium_run = appium_dir.join("run.mjs").display().to_string();
    // Tester Army's e2e and Software Mansion's Argent: tests of their own, one folder per suite.
    let e2e_dir = repo.join("bench").join("e2e");
    let e2e_run = e2e_dir.join("run.mjs").display().to_string();
    let argent_dir = repo.join("bench").join("argent");
    let argent_cli = argent_dir.join("node_modules").join("@swmansion").join("argent").join("dist").join("cli.js").display().to_string();
    let own_suites = |dir: &Path| suites(&[("app", dir.join("app").as_path()), ("tam", dir.join("tam").as_path())], false);
    let mut all = vec![
        Tool {
            name: "virtuoso-windows".into(),
            runner: Runner::Native,
            test_argv: vec![virtuoso.clone(), "test".into(), "--no-ansi".into(), "--device".into(), DEVICE.into()],
            version_argv: vec![virtuoso.clone(), "--version".into()],
            env: vec![],
            flows_dir: flows_s.clone(),
            suite_dirs: suites(&maestro_suites, false),
            flow_ext: "yaml".into(),
            skips: vec![],
            install_files: vec![virtuoso],
            agent_processes: vec!["virtuoso-agent".into()],
            flow_variant: None,
        },
        Tool {
            name: "maestro-runner".into(),
            runner: Runner::Native,
            test_argv: vec![mr.clone(), "--device".into(), DEVICE.into(), "test".into(), "--output".into(), mr_out],
            version_argv: vec![mr.clone(), "--version".into()],
            env: vec![
                ("MAESTRO_RUNNER_HOME".into(), mr_home.clone()),
                ("MAESTRO_RUNNER_NO_TELEMETRY".into(), "1".into()),
                ("MAESTRO_RUNNER_NO_UPDATE_CHECK".into(), "1".into()),
            ],
            flows_dir: flows_s.clone(),
            suite_dirs: suites(&maestro_suites, false),
            flow_ext: "yaml".into(),
            skips: vec![],
            install_files: vec![mr, Path::new(&mr_home).join("drivers").join("android").display().to_string()],
            agent_processes: vec!["dev.devicelab.driver.android".into()],
            flow_variant: None,
        },
        Tool {
            name: "speedrun".into(),
            runner: wsl.clone(),
            test_argv: vec![speedrun.clone(), "test".into(), "--no-ansi".into(), "--device".into(), DEVICE.into()],
            version_argv: vec![speedrun.clone(), "--version".into()],
            env: vec![("SPEEDRUN_NO_UPDATE_CHECK".into(), "1".into()), ("CI".into(), "1".into())],
            flows_dir: to_wsl(&flows),
            suite_dirs: suites(&maestro_suites, true),
            flow_ext: "yaml".into(),
            skips: vec![],
            install_files: vec![unc(&speedrun)],
            agent_processes: vec!["speedrun-agent".into()],
            flow_variant: None,
        },
        Tool {
            name: "virtuoso".into(),
            runner: wsl,
            test_argv: vec![virtuoso_linux.clone(), "test".into(), "--no-ansi".into(), "--device".into(), DEVICE.into()],
            version_argv: vec![virtuoso_linux.clone(), "--version".into()],
            env: vec![],
            flows_dir: to_wsl(&flows),
            suite_dirs: suites(&maestro_suites, true),
            flow_ext: "yaml".into(),
            skips: vec![],
            install_files: vec![unc(&virtuoso_linux)],
            agent_processes: vec!["virtuoso-agent".into()],
            flow_variant: None,
        },
        Tool {
            name: "maestro".into(),
            runner: Runner::Native,
            test_argv: maestro(&["test", "--device", DEVICE]),
            version_argv: maestro(&["--version"]),
            env: vec![
                ("MAESTRO_CLI_NO_ANALYTICS".into(), "1".into()),
                ("MAESTRO_CLI_ANALYSIS_NOTIFICATION_DISABLED".into(), "true".into()),
                ("MAESTRO_DISABLE_UPDATE_CHECK".into(), "true".into()),
            ],
            flows_dir: flows_s.clone(),
            suite_dirs: suites(&maestro_suites, false),
            flow_ext: "yaml".into(),
            skips: vec![],
            // Its lib/ folder; the Java 17 runtime it needs is not counted.
            install_files: vec![maestro_home.display().to_string()],
            agent_processes: vec!["dev.mobile.maestro".into()],
            flow_variant: None,
        },
        Tool {
            name: "appium".into(),
            runner: Runner::Native,
            test_argv: vec!["node".into(), appium_run.clone()],
            version_argv: vec!["node".into(), appium_run, "--version".into()],
            env: vec![("APPIUM_HOME".into(), appium_home.display().to_string()), ("VIRTUOSO_BENCH_DEVICE".into(), DEVICE.into())],
            flows_dir: flows_s,
            // Its tests are code, not flow files: the Speedrun Bench app's flows and Tester Army's
            // mobile benchmark have Appium versions (app/scenarios.mjs and tam/scenarios.mjs, run
            // from their folders); the invalid flow does not.
            suite_dirs: suites(&[("app", appium_dir.join("app").as_path()), ("tam", appium_dir.join("tam").as_path())], false),
            flow_ext: "yaml".into(),
            skips: vec!["invalid".into()],
            // The server and its UiAutomator2 driver; the Node.js runtime is not counted.
            install_files: vec![appium_dir.join("node_modules").display().to_string(), appium_home.display().to_string()],
            agent_processes: vec!["io.appium.uiautomator2.server".into(), "io.appium.settings".into()],
            flow_variant: None,
        },
        Tool {
            name: "e2e".into(),
            runner: Runner::Native,
            test_argv: vec!["node".into(), e2e_run.clone()],
            version_argv: vec!["node".into(), e2e_run, "--version".into()],
            env: vec![("VIRTUOSO_BENCH_DEVICE".into(), DEVICE.into())],
            flows_dir: e2e_dir.join("settings").display().to_string(),
            suite_dirs: own_suites(&e2e_dir),
            flow_ext: "e2e.ts".into(),
            // A test is code: there is no flow file with an unknown command to reject.
            skips: vec!["invalid".into()],
            // The SDK, runner and mobile engine (agent-device); the Node.js runtime is not counted.
            install_files: vec![e2e_dir.join("node_modules").display().to_string()],
            agent_processes: vec![],
            flow_variant: None,
        },
        Tool {
            name: "argent".into(),
            runner: Runner::Native,
            test_argv: vec!["node".into(), argent_cli.clone(), "e2e".into(), "run".into(), "--device".into(), DEVICE.into(), "--platform".into(), "android".into()],
            version_argv: vec!["node".into(), argent_cli, "--version".into()],
            env: vec![("ARGENT_TELEMETRY".into(), "0".into())],
            flows_dir: argent_dir.join("settings").display().to_string(),
            suite_dirs: own_suites(&argent_dir),
            flow_ext: "yaml".into(),
            skips: vec![],
            // The CLI, tool-server and its bundled binaries; the Node.js runtime is not counted.
            install_files: vec![argent_dir.join("node_modules").display().to_string()],
            // Its devtools app, run as an instrumentation that holds the UiAutomation connection.
            agent_processes: vec!["com.argent.androiddevtools".into()],
            flow_variant: None,
        },
    ];
    // The native Windows build is a Windows host's supplement.
    if unix {
        all.retain(|t| t.name != "virtuoso-windows");
    }
    all
}

/// Speedrun's own benchmark app (github.com/hubastard/speedrun, bench/app): its flows, run from
/// that checkout next to this repository, with its prebuilt APK installed.
pub fn app_flows(repo: &Path) -> PathBuf {
    PathBuf::from(env_or(
        "VIRTUOSO_BENCH_APP_FLOWS",
        &repo.parent().unwrap().join("speedrun").join("bench").join("app").join("flows").display().to_string(),
    ))
}

/// The JVM itself, not the PATH's redirector to it (see orchestrate::java_home).
fn real_java(unix: bool) -> String {
    std::process::Command::new("java")
        .args(["-XshowSettings:properties", "-version"])
        .output()
        .ok()
        .and_then(|o| crate::orchestrate::java_home(&String::from_utf8_lossy(&o.stderr)))
        .map(|h| Path::new(&h).join("bin").join(if unix { "java" } else { "java.exe" }).display().to_string())
        .unwrap_or_else(|| "java".into())
}

fn dirs_home() -> PathBuf {
    PathBuf::from(std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_default())
}


/// The platform the tools drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Android,
    /// A booted iOS simulator on a Mac.
    Ios,
    /// Web pages in Chrome: a field of its own, with its own tools.
    Web,
}

/// The web field's tools: each drives a headless Chrome of its own, natively on every host (no
/// device, no WSL), on Tester Army's web benchmark (bench/web-flows; the tools whose tests are
/// code, their own ports of those flows). Its scenarios are `web/<flow>`. A phone field emulates
/// the phone VIRTUOSO_BENCH_EMULATE names (bench/web/phones.json).
/// An A/B job adds the base build's virtuoso, VIRTUOSO_WEB_BASE_BIN (`with_ab_base`).
pub fn web_tools(repo: &Path) -> Vec<Tool> {
    let base = std::env::var("VIRTUOSO_WEB_BASE_BIN").ok().filter(|s| !s.is_empty());
    let all = if web_on_android() {
        web_android_tools(repo)
    } else {
        let phone = std::env::var("VIRTUOSO_BENCH_EMULATE").ok().filter(|s| !s.is_empty());
        web_tools_in(repo, phone.as_deref(), Browser::from_env())
    };
    with_ab_base(all, base.as_deref())
}

/// `web_tools_for` in the browser given. In Firefox: virtuoso `--device firefox`, the code tools
/// told so (VIRTUOSO_BENCH_WEB_BROWSER), and no Maestro (its web mode drives Chrome only, through
/// chromedriver and CDP).
pub fn web_tools_in(repo: &Path, phone: Option<&str>, browser: Browser) -> Vec<Tool> {
    let mut all = web_tools_for(repo, phone);
    if browser == Browser::Firefox {
        all.retain(|t| t.name != "maestro");
        for t in &mut all {
            match t.name.as_str() {
                "virtuoso" => t.test_argv.splice(3..3, ["--device".to_string(), "firefox".to_string()]).for_each(drop),
                _ => t.env.push(("VIRTUOSO_BENCH_WEB_BROWSER".into(), browser.id().into())),
            }
        }
    }
    all
}

/// Whether the web field is on Chrome on an Android device (VIRTUOSO_BENCH_WEB_DEVICE=android).
pub fn web_on_android() -> bool {
    std::env::var("VIRTUOSO_BENCH_WEB_DEVICE").is_ok_and(|d| d == "android")
}

/// The web field on Chrome on an Android device (VIRTUOSO_BENCH_WEB_DEVICE=android; the device
/// the run's --device names): virtuoso `--device android:<serial>`, Maestro through Chrome the
/// app (bench/web/maestro-android.mjs: its web mode drives a desktop Chrome only), the code
/// tools told the serial (VIRTUOSO_BENCH_ANDROID), and Appium, whose tests are the Selenium
/// port's (bench/web/appium). Cypress cannot drive a device, nor e2e Chrome there: not in it. The flows' phone copies
/// are the Pixel 7's, whose screen the device's is.
pub fn web_android_tools(repo: &Path) -> Vec<Tool> {
    web_android_tools_in(repo, Browser::from_env())
}

/// `web_android_tools` in the browser given. Firefox for Android (GeckoView): virtuoso over
/// WebDriver BiDi (its browser is VIRTUOSO_ANDROID_BROWSER's) against Selenium through
/// geckodriver's Android mode, told so (VIRTUOSO_BENCH_WEB_BROWSER). Playwright's and Puppeteer's
/// Android support is Chrome's, and Maestro and Appium drive Chrome there.
pub fn web_android_tools_in(repo: &Path, browser: Browser) -> Vec<Tool> {
    let mut all = web_android_chrome_tools(repo);
    if browser == Browser::Firefox {
        all.retain(|t| t.name == "virtuoso" || t.name == "selenium");
        for t in all.iter_mut().filter(|t| t.name == "selenium") {
            t.env.push(("VIRTUOSO_BENCH_WEB_BROWSER".into(), browser.id().into()));
        }
    }
    all
}

fn web_android_chrome_tools(repo: &Path) -> Vec<Tool> {
    let web = repo.join("bench").join("web");
    let on_device = ("VIRTUOSO_BENCH_ANDROID".to_string(), DEVICE.to_string());
    let maestro_home = PathBuf::from(env_or("MAESTRO_HOME", &repo.join("bench").join("tools").join(format!("maestro-{MAESTRO_VERSION}")).join("maestro").display().to_string()));
    let maestro_bin = maestro_home.join("bin").join(if cfg!(windows) { "maestro.bat" } else { "maestro" });
    // Cypress drives no device; e2e's web engine needs a fresh browser context per attempt, which
    // Chrome on Android cannot make, and its persistent mode fails there ("the default context
    // identity is unavailable").
    let mut all: Vec<Tool> = web_tools_for(repo, None).into_iter().filter(|t| t.name != "cypress" && t.name != "e2e").collect();
    for t in &mut all {
        t.flow_variant = Some("android".into());
        match t.name.as_str() {
            "virtuoso" => {
                t.test_argv.splice(3..3, ["--device".to_string(), format!("android:{DEVICE}")]);
            }
            "maestro" => {
                let run = web.join("maestro-android.mjs").display().to_string();
                t.test_argv = vec!["node".into(), run.clone()];
                t.version_argv = vec!["node".into(), run, "--version".into()];
                t.env.push(("MAESTRO_BIN".into(), maestro_bin.display().to_string()));
                t.env.push(on_device.clone());
            }
            _ => t.env.push(on_device.clone()),
        }
    }
    let appium_run = web.join("appium").join("run.mjs").display().to_string();
    let appium_home = PathBuf::from(env_or("APPIUM_HOME", &dirs_home().join(".appium").display().to_string()));
    let flows = repo.join("bench").join("web-flows");
    all.push(Tool {
        name: "appium".into(),
        runner: Runner::Native,
        test_argv: vec!["node".into(), appium_run.clone()],
        version_argv: vec!["node".into(), appium_run, "--version".into()],
        env: vec![("APPIUM_HOME".into(), appium_home.display().to_string()), on_device],
        flows_dir: flows.display().to_string(),
        suite_dirs: [("web".to_string(), flows.display().to_string())].into_iter().collect(),
        flow_ext: "yaml".into(),
        skips: vec![],
        // The Appium server and its UiAutomator2 driver (the mobile benchmark's install).
        install_files: vec![repo.join("bench").join("appium").join("node_modules").display().to_string(), appium_home.display().to_string()],
        agent_processes: vec![],
        flow_variant: Some("android".into()),
    });
    all
}

/// The field's tools and, given the base build's binary (an A/B job: web-bench's `ab_base`), a
/// second virtuoso run from it (`AB_BASE`), told everything the field tells virtuoso.
pub fn with_ab_base(tools: Vec<Tool>, base: Option<&str>) -> Vec<Tool> {
    with_ab_base_of(tools, base, "virtuoso")
}

/// Which of the field's virtuoso builds an Android A/B's base copies (android-bench's `ab_base`):
/// VIRTUOSO_AB_BASE_OF, else `virtuoso`. The Windows runner's field scores the native build,
/// `virtuoso-windows` (#87).
pub fn ab_base_of(of: Option<String>) -> String {
    of.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "virtuoso".into())
}

/// `with_ab_base`, the base copying the field's tool named `of`.
pub fn with_ab_base_of(mut tools: Vec<Tool>, base: Option<&str>, of: &str) -> Vec<Tool> {
    let Some(bin) = base else { return tools };
    if let Some(v) = tools.iter().find(|t| t.name == of) {
        let mut b = v.clone();
        b.name = crate::orchestrate::AB_BASE.into();
        b.test_argv[0] = bin.into();
        b.version_argv = vec![bin.into(), "--version".into()];
        b.install_files = vec![bin.into()];
        tools.push(b);
    }
    tools
}

/// Why Maestro cannot be measured on Chrome 158 and later on Android: what its report says.
const MAESTRO_NO_TREE: &str = "maestro, which reads the page through Android's accessibility tree: from Chrome 158 an \
ordinary tab builds that tree only while an accessibility service runs, and Maestro's driver (its UiAutomation) \
suppresses every accessibility service while it is connected, so it sees no page";

/// The Android field's tools that can read the browser whose `dumpsys package` text this is, and
/// why the rest cannot: Maestro from Chrome 158 (Chromium 79d81f252e11). With no version (adb not
/// answering), every tool.
pub fn without_unreadable(all: Vec<Tool>, dumpsys: &str) -> (Vec<Tool>, Option<String>) {
    let major = dumpsys.lines().find_map(|l| l.trim().strip_prefix("versionName=")).and_then(|v| v.split('.').next()?.trim().parse::<u32>().ok());
    if major.is_some_and(|m| m >= 158) {
        (all.into_iter().filter(|t| t.name != "maestro").collect(), Some(MAESTRO_NO_TREE.to_string()))
    } else {
        (all, None)
    }
}

/// A run's tools (tools_for) and why any are left out: in the web field on a device
/// (VIRTUOSO_BENCH_WEB_DEVICE=android), those that cannot read its browser (the package
/// VIRTUOSO_ANDROID_BROWSER names, else Chrome), whose `dumpsys package` text `dumpsys` gives.
pub fn field_tools(repo: &Path, host: &Host, platform: Platform, env: &dyn Fn(&str) -> Option<String>, dumpsys: &dyn Fn(&str) -> String) -> (Vec<Tool>, Option<String>) {
    let all = tools_for(repo, host, platform);
    if platform != Platform::Web || env("VIRTUOSO_BENCH_WEB_DEVICE").as_deref() != Some("android") {
        return (all, None);
    }
    let pkg = env("VIRTUOSO_ANDROID_BROWSER").map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).unwrap_or_else(|| "com.android.chrome".into());
    without_unreadable(all, &dumpsys(&pkg))
}

/// The browser a web field's tools drive, as its report names it: the label CI gives
/// (VIRTUOSO_BENCH_BROWSER), on a device (VIRTUOSO_BENCH_WEB_DEVICE=android) with its browser's
/// version (android_field_browser), else headless Chrome.
pub fn web_browser_label(env: &dyn Fn(&str) -> Option<String>, dumpsys: &dyn Fn(&str) -> String) -> String {
    let label = env("VIRTUOSO_BENCH_BROWSER");
    if env("VIRTUOSO_BENCH_WEB_DEVICE").as_deref() == Some("android") {
        return android_field_browser(label.as_deref(), env("VIRTUOSO_ANDROID_BROWSER").as_deref(), dumpsys);
    }
    label.unwrap_or_else(|| "headless Chrome, 1280 x 800 window".into())
}

/// A field's "Not measured" note: the one it was given (VIRTUOSO_BENCH_NOT_MEASURED) and the one
/// found on the device, either or both.
pub fn not_measured(given: Option<String>, found: Option<String>) -> Option<String> {
    let parts: Vec<String> = [given, found].into_iter().flatten().filter(|s| !s.trim().is_empty()).collect();
    (!parts.is_empty()).then(|| parts.join("; "))
}

/// The Android field's browser label (VIRTUOSO_BENCH_BROWSER) with the browser it ran: the
/// package's version (the first versionName in its `dumpsys package` text) and the package,
/// Chromium for a Chromium build (org.chromium.chrome). The label alone when there is none.
pub fn android_browser_named(label: &str, pkg: &str, dumpsys: &str) -> String {
    let version = dumpsys.lines().find_map(|l| l.trim().strip_prefix("versionName=")).map(str::trim).filter(|v| !v.is_empty());
    match version {
        Some(v) => {
            let name = if pkg.starts_with("org.chromium.") { "Chromium" } else { "Chrome" };
            format!("{label}: {name} {v} ({pkg})")
        }
        None => label.to_string(),
    }
}

/// The Android field's browser as its report names it: the label (VIRTUOSO_BENCH_BROWSER) with
/// the browser package's version, the package VIRTUOSO_ANDROID_BROWSER names (else Chrome's);
/// `dumpsys` is the device's `dumpsys package <pkg>` text.
pub fn android_field_browser(label: Option<&str>, pkg: Option<&str>, dumpsys: impl Fn(&str) -> String) -> String {
    let pkg = pkg.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("com.android.chrome");
    android_browser_named(label.unwrap_or("Chrome on an Android device"), pkg, &dumpsys(pkg))
}

/// `adb -s <serial> shell dumpsys package <pkg>` with the adb at `adb`, for
/// android_field_browser: its output, nothing when adb cannot be run.
pub fn dumpsys_with<'a>(adb: &'a Path, serial: &'a str) -> impl Fn(&str) -> String + 'a {
    move |pkg| std::process::Command::new(adb).args(["-s", serial, "shell", "dumpsys", "package", pkg]).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

/// The phones a field can emulate, by name: their viewport (bench/web/phones.json has the rest).
fn phone_size(name: &str) -> (u32, u32) {
    match name {
        "pixel-7" => (412, 839),
        _ => (1280, 800),
    }
}

/// `web_tools` for a desktop field (`None`) or the phone named: every tool told it its own way
/// (virtuoso `--emulate`, the code tools VIRTUOSO_BENCH_EMULATE, Maestro the one setting its web
/// mode has, the window size).
pub fn web_tools_for(repo: &Path, phone: Option<&str>) -> Vec<Tool> {
    let flows = repo.join("bench").join("web-flows");
    let web = |dir: &Path| -> BTreeMap<String, String> { [("web".to_string(), dir.display().to_string())].into_iter().collect() };
    let virtuoso = env_or(
        "VIRTUOSO_WEB_BIN",
        &newest_build(repo, if cfg!(windows) { "virtuoso.exe" } else { "virtuoso" })
            .unwrap_or_else(|| repo.join("target").join("release").join(if cfg!(windows) { "virtuoso.exe" } else { "virtuoso" }))
            .display()
            .to_string(),
    );
    let maestro_home = PathBuf::from(env_or("MAESTRO_HOME", &repo.join("bench").join("tools").join(format!("maestro-{MAESTRO_VERSION}")).join("maestro").display().to_string()));
    let java = real_java(!cfg!(windows));
    let maestro = |args: &[&str]| -> Vec<String> {
        let mut v: Vec<String> = vec![java.clone(), "--enable-native-access=ALL-UNNAMED".into(), "-classpath".into()];
        v.push(maestro_home.join("lib").join("*").display().to_string());
        v.push("maestro.cli.AppKt".into());
        v.extend(args.iter().map(|a| a.to_string()));
        v
    };
    let screen = phone.map(phone_size).unwrap_or((1280, 800));
    let mut all = vec![
        Tool {
            name: "virtuoso".into(),
            runner: Runner::Native,
            test_argv: vec![virtuoso.clone(), "--platform".into(), "web".into(), "test".into(), "--no-ansi".into()],
            version_argv: vec![virtuoso.clone(), "--version".into()],
            env: phone.map(|p| vec![("VIRTUOSO_EMULATE".to_string(), p.to_string())]).unwrap_or_default(),
            flows_dir: flows.display().to_string(),
            suite_dirs: web(&flows),
            flow_ext: "yaml".into(),
            skips: vec![],
            install_files: vec![virtuoso],
            agent_processes: vec![],
            flow_variant: phone.map(String::from),
        },
        Tool {
            name: "maestro".into(),
            runner: Runner::Native,
            // Its web mode: a flow's url: is its app; headless, as every tool here runs.
            // Its window the size every tool has (its own default is 1024 x 768): the desktop
            // field's 1280 x 800, or the phone's viewport (no touch or user agent in its web mode).
            test_argv: maestro(&["test", "--headless", "--screen-size", &format!("{}x{}", screen.0, screen.1)]),
            version_argv: maestro(&["--version"]),
            env: vec![
                ("MAESTRO_CLI_NO_ANALYTICS".into(), "1".into()),
                ("MAESTRO_CLI_ANALYSIS_NOTIFICATION_DISABLED".into(), "true".into()),
                ("MAESTRO_DISABLE_UPDATE_CHECK".into(), "true".into()),
            ],
            flows_dir: flows.display().to_string(),
            suite_dirs: web(&flows),
            flow_ext: "yaml".into(),
            skips: vec![],
            install_files: vec![maestro_home.display().to_string()],
            agent_processes: vec![],
            flow_variant: phone.map(String::from),
        },
    ];
    // The tools whose tests are code: each its own port of every flow in bench/web/<tool>, run by
    // its run.mjs given the flow's file name, from bench/web-flows like the rest.
    for name in ["playwright", "puppeteer", "selenium", "cypress", "e2e"] {
        let dir = repo.join("bench").join("web").join(name);
        let run = dir.join("run.mjs").display().to_string();
        all.push(Tool {
            name: name.into(),
            runner: Runner::Native,
            test_argv: vec!["node".into(), run.clone()],
            version_argv: vec!["node".into(), run, "--version".into()],
            env: phone.map(|p| vec![("VIRTUOSO_BENCH_EMULATE".to_string(), p.to_string())]).unwrap_or_default(),
            flows_dir: flows.display().to_string(),
            suite_dirs: web(&flows),
            flow_ext: "yaml".into(),
            skips: vec![],
            // The library (Cypress's app binary is in its own cache, outside, and not counted);
            // the Node.js runtime and Chrome are not counted.
            install_files: vec![dir.join("node_modules").display().to_string()],
            agent_processes: vec![],
            flow_variant: phone.map(String::from),
        });
    }
    all
}

/// The tools for a platform: on iOS, each told so its own way (a flag, or for the tools whose
/// tests are code, VIRTUOSO_BENCH_PLATFORM). Agent memory is sampled through adb, so on iOS no
/// tool has device processes to sample; the native Windows build has no part (iOS is a Mac's).
pub fn tools_for(repo: &Path, host: &Host, platform: Platform) -> Vec<Tool> {
    if platform == Platform::Web {
        return web_tools(repo);
    }
    let mut all = tools(repo, host);
    if platform == Platform::Android {
        // An A/B job (android-bench's ab_base): the base ref's build of the field's virtuoso.
        let base = std::env::var("VIRTUOSO_AB_BASE_BIN").ok().filter(|s| !s.is_empty());
        return with_ab_base_of(all, base.as_deref(), &ab_base_of(std::env::var("VIRTUOSO_AB_BASE_OF").ok()));
    }
    if platform == Platform::Ios {
        all.retain(|t| t.name != "virtuoso-windows");
        for t in &mut all {
            t.agent_processes.clear();
            // The Settings scenarios as iOS's Settings app has them (bench/flows-ios; e2e's and
            // Argent's own tests of it in their settings-ios).
            if t.flows_dir.ends_with("flows") || (t.name == "e2e" || t.name == "argent") && t.flows_dir.ends_with("settings") {
                t.flows_dir.push_str("-ios");
            }
            let ios = || ["--platform".to_string(), "ios".to_string()];
            match t.name.as_str() {
                // Global flags, before the command.
                "virtuoso" | "maestro-runner" => t.test_argv.splice(1..1, ios()).for_each(drop),
                "speedrun" => {
                    let at = t.test_argv.iter().position(|a| a == "test").map_or(1, |i| i + 1);
                    t.test_argv.splice(at..at, ["-p".to_string(), "ios".to_string()]).for_each(drop);
                }
                "maestro" => {
                    let at = t.test_argv.iter().position(|a| a == "test").unwrap_or(t.test_argv.len());
                    t.test_argv.splice(at..at, ios()).for_each(drop);
                }
                "argent" => {
                    if let Some(i) = t.test_argv.iter().position(|a| a == "android") {
                        t.test_argv[i] = "ios".into();
                    }
                }
                _ => t.env.push(("VIRTUOSO_BENCH_PLATFORM".into(), "ios".into())),
            }
            // Every tool has its own tests of iOS's Settings app (Appium's in run.mjs).
            // Argent's tests of five Speedrun app flows run adb scripts (dark mode, rotation, launch
            // arguments): Android's too.
            if t.name == "argent" {
                for s in ["app/appearance", "app/device", "app/inputs", "app/remember_me", "app/scripting"] {
                    t.skips.push(s.to_string());
                }
            }
        }
    }
    all
}

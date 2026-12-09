//! Pieces of the benchmark run that need no device.

use presto_bench::measure::Measurement;
use presto_bench::orchestrate::{install_bytes, passed, rss_of, Results};

#[test]
fn agent_memory_sums_the_named_processes() {
    let ps = "     RSS NAME\n  123456 system_server\n   51200 presto-agent\n   10240 dev.devicelab.driver.android\n    2048 sh\n";
    assert_eq!(rss_of(ps, &["presto-agent".into()]), Some(51200.0));
    assert_eq!(rss_of(ps, &["dev.devicelab.driver.android".into(), "presto-agent".into()]), Some(61440.0));
    assert_eq!(rss_of(ps, &["speedrun-agent".into()]), None);
}

#[test]
fn an_invalid_flow_passes_when_it_is_rejected() {
    let m = |exit| Measurement { exit, ..Default::default() };
    assert!(passed("invalid", &m(1)));
    assert!(!passed("invalid", &m(0)));
    assert!(passed("navigate", &m(0)));
    assert!(!passed("navigate", &m(1)));
}

#[test]
fn install_size_adds_files_and_folders() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("bin"), vec![0u8; 1000]).unwrap();
    std::fs::create_dir(d.path().join("drivers")).unwrap();
    std::fs::write(d.path().join("drivers/a.apk"), vec![0u8; 500]).unwrap();
    let files = vec![d.path().join("bin").display().to_string(), d.path().join("drivers").display().to_string()];
    assert_eq!(install_bytes(&files), Some(1500.0));
    assert_eq!(install_bytes(&["/no/such/file".into()]), None);
}

#[test]
fn a_run_the_harness_could_not_start_is_a_failed_run_not_an_abort() {
    use presto_bench::orchestrate::measured;
    let m = measured(Err(anyhow::anyhow!("wsl: distro not found")));
    assert_eq!(m.exit, -1);
    assert!(m.output.contains("distro not found"));
    assert!(!passed("navigate", &m));
}

#[test]
fn merging_replaces_only_the_runs_of_the_tools_and_scenarios_rerun() {
    use presto_bench::metrics::RunRecord;
    use presto_bench::orchestrate::merge_runs;
    let r = |tool: &str, scenario: &str, wall: f64| RunRecord {
        tool: tool.into(),
        scenario: scenario.into(),
        iteration: 0,
        wall_ms: wall,
        peak_rss_kb: None,
        cpu_ms: None,
        passed: true,
        agent_rss_kb: None,
        error: None,
        ..Default::default()
    };
    let old = vec![r("presto", "version", 0.0), r("b", "version", 0.0), r("presto", "navigate", 5.0)];
    let new = vec![r("presto", "version", 3.2)];
    let merged = merge_runs(old, new);
    assert_eq!(merged.len(), 3);
    assert!(merged.iter().any(|x| x.tool == "presto" && x.scenario == "version" && x.wall_ms == 3.2));
    assert!(merged.iter().any(|x| x.tool == "b" && x.scenario == "version" && x.wall_ms == 0.0));
    assert!(merged.iter().any(|x| x.scenario == "navigate"));
}

#[test]
fn merging_keeps_a_competitors_earlier_batches_of_the_same_version() {
    use presto_bench::metrics::RunRecord;
    use presto_bench::orchestrate::merge_runs;
    let r = |tool: &str, batch: &str, version: &str| RunRecord {
        tool: tool.into(),
        scenario: "navigate".into(),
        batch: Some(batch.into()),
        version: Some(version.into()),
        passed: true,
        ..Default::default()
    };
    let old = vec![r("speedrun", "1", "0.2.8"), r("maestro-runner", "1", "1.0"), r("presto", "1", "0.1")];
    let new = vec![r("speedrun", "2", "0.2.8"), r("maestro-runner", "2", "1.1"), r("presto", "2", "0.1")];
    let merged = merge_runs(old, new);
    let batches = |tool: &str| merged.iter().filter(|x| x.tool == tool).map(|x| x.batch.clone().unwrap()).collect::<Vec<_>>();
    assert_eq!(batches("speedrun"), ["1", "2"], "same version: the earlier batch stays");
    assert_eq!(batches("maestro-runner"), ["2"], "new version: earlier batches go");
    assert_eq!(batches("presto"), ["2"], "presto: only the latest run counts");
}

#[test]
fn the_bench_runs_the_newest_build() {
    // A stale target/release binary once cost presto 100-280 ms of CPU a run.
    let d = tempfile::tempdir().unwrap();
    let put = |dir: &str| {
        let p = d.path().join(dir);
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join("presto.exe"), b"x").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    put("target/release");
    put("target/dev3/release");
    let newest = presto_bench::orchestrate::newest_build(d.path(), "presto.exe").unwrap();
    assert!(newest.ends_with("target/dev3/release/presto.exe"), "{}", newest.display());
    assert!(presto_bench::orchestrate::newest_build(d.path(), "other.exe").is_none());
}

#[test]
fn presto_builds_with_different_agents_are_refused() {
    use presto_bench::orchestrate::agent_mismatch;
    let v = |n: &str, s: &str| (n.to_string(), s.to_string());
    assert_eq!(agent_mismatch(&[v("presto", "presto 0.1.0 (agent 00aa)"), v("presto-windows", "presto 0.1.0 (agent 00aa)"), v("speedrun", "speedrun v0.2.8")]), None);
    let m = agent_mismatch(&[v("presto", "presto 0.1.0 (agent 00aa)"), v("presto-windows", "presto 0.1.0 (agent 11bb)")]).unwrap();
    assert!(m.contains("00aa") && m.contains("11bb"), "{m}");
}

#[test]
fn only_ios_refuses_presto_builds_with_different_agents() {
    // On Android each run whose agent is not the one last on the device is primed by an
    // unrecorded run of its own first (`execute`): an A/B of an agent change can run there.
    use presto_bench::orchestrate::agent_mismatch_refused;
    use presto_bench::tools::Platform;
    assert!(agent_mismatch_refused(Platform::Ios));
    assert!(!agent_mismatch_refused(Platform::Android));
    assert!(!agent_mismatch_refused(Platform::Web));
}

#[test]
fn an_android_run_whose_agent_is_not_on_the_device_is_primed_by_an_unrecorded_run_first() {
    // An A/B of an agent change: each build deletes the other's agent and pushes its own. The
    // push and the agent's first start belong to no recorded run, as in a field run, where the
    // warm-up installs it: a run that finds another build's agent last on the device has an
    // unrecorded run of its own first. A run after its own build's, as the alternation's second
    // of a pair, finds its agent already there.
    use presto_bench::orchestrate::{execute, Plan, AB_BASE};
    let echo = |s: &str| if cfg!(windows) { vec!["cmd".into(), "/c".into(), format!("echo {s}")] } else { vec!["sh".into(), "-c".into(), format!("echo '{s}'")] };
    let mut pr = tool(Some("."), &[]);
    pr.name = "presto".into();
    pr.version_argv = echo("presto 0.1.0 (agent aaaa)");
    pr.test_argv = echo("step");
    pr.flows_dir = ".".into();
    let mut base = pr.clone();
    base.name = AB_BASE.into();
    base.version_argv = echo("presto 0.1.0 (agent bbbb)");
    let d = tempfile::tempdir().unwrap();
    let tools = [pr, base];
    let plan = Plan {
        serial: "no-such-device",
        platform: presto_bench::tools::Platform::Android,
        web_android_browser: None,
        tools: &tools,
        known: &tools,
        scenarios: &["app/x".to_string()],
        iterations: 2,
        // An A/B job records no version runs (run-android.sh): the agent is still read.
        version_runs: 0,
        first_round: 0,
        progress: &|_| {},
        checkpoint: &|_| {},
        outputs: Some(d.path()),
    };
    let runs = execute(&plan).unwrap();
    assert_eq!(runs.len(), 4, "only the recorded runs: no version runs either");
    let out = |name: &str| d.path().join("app_x").join(name).exists();
    // Warm-ups: presto, base. Round 0: presto (base's agent last: primed), base (primed).
    // Round 1, base first: its agent is last (no prime), then presto (primed).
    for name in ["presto-0-prime.txt", "presto-base-0-prime.txt", "presto-1-prime.txt"] {
        assert!(out(name), "{name}");
    }
    assert!(!out("presto-base-1-prime.txt"), "its own agent was last on the device");
}

#[test]
fn builds_with_the_same_agent_are_never_primed() {
    use presto_bench::orchestrate::{execute, Plan, AB_BASE};
    let echo = |s: &str| if cfg!(windows) { vec!["cmd".into(), "/c".into(), format!("echo {s}")] } else { vec!["sh".into(), "-c".into(), format!("echo '{s}'")] };
    let mut pr = tool(Some("."), &[]);
    pr.name = "presto".into();
    pr.version_argv = echo("presto 0.1.0 (agent aaaa)");
    pr.test_argv = echo("step");
    pr.flows_dir = ".".into();
    let mut base = pr.clone();
    base.name = AB_BASE.into();
    let d = tempfile::tempdir().unwrap();
    let tools = [pr, base];
    let plan = Plan {
        serial: "no-such-device",
        platform: presto_bench::tools::Platform::Android,
        web_android_browser: None,
        tools: &tools,
        known: &tools,
        scenarios: &["app/x".to_string()],
        iterations: 2,
        version_runs: 1,
        first_round: 0,
        progress: &|_| {},
        checkpoint: &|_| {},
        outputs: Some(d.path()),
    };
    execute(&plan).unwrap();
    let primed = std::fs::read_dir(d.path().join("app_x")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("prime")).count();
    assert_eq!(primed, 0);
}

fn tool(app_flows: Option<&str>, skips: &[&str]) -> presto_bench::orchestrate::Tool {
    presto_bench::orchestrate::Tool {
        name: "t".into(),
        runner: presto_bench::measure::Runner::Native,
        test_argv: vec!["t".into(), "test".into()],
        version_argv: vec![],
        env: vec![],
        flows_dir: "/flows".into(),
        suite_dirs: app_flows.map(|d| [("app".to_string(), d.to_string())].into_iter().collect()).unwrap_or_default(),
        flow_ext: "yaml".into(),
        skips: skips.iter().map(|s| s.to_string()).collect(),
        install_files: vec![],
        agent_processes: vec![],
        flow_variant: None,
    }
}

#[test]
fn a_settings_scenario_runs_its_flow_from_the_flows_folder() {
    use presto_bench::orchestrate::invocation;
    let (argv, cwd) = invocation(&tool(Some("/app/flows"), &[]), "navigate").unwrap();
    assert_eq!(argv, ["t", "test", "navigate.yaml"]);
    assert_eq!(cwd, "/flows");
}

#[test]
fn a_bench_app_flow_runs_from_the_app_flows_folder() {
    use presto_bench::orchestrate::invocation;
    let (argv, cwd) = invocation(&tool(Some("/app/flows"), &[]), "app/chat").unwrap();
    assert_eq!(argv, ["t", "test", "chat.yaml"]);
    assert_eq!(cwd, "/app/flows");
}

#[test]
fn a_mobile_benchmark_flow_runs_from_that_suites_folder() {
    use presto_bench::orchestrate::invocation;
    let mut t = tool(Some("/app/flows"), &[]);
    t.suite_dirs.insert("tam".into(), "/tam/flows".into());
    let (argv, cwd) = invocation(&t, "tam/login_form").unwrap();
    assert_eq!(argv, ["t", "test", "login_form.yaml"]);
    assert_eq!(cwd, "/tam/flows");
    // A tool with no tests for a suite is not run on it.
    assert!(invocation(&tool(Some("/app/flows"), &[]), "tam/login_form").is_none());
}

#[test]
fn a_tool_whose_tests_are_not_yaml_names_them_by_its_own_extension() {
    use presto_bench::orchestrate::invocation;
    let mut t = tool(Some("/app/flows"), &[]);
    t.flow_ext = "e2e.ts".into();
    assert_eq!(invocation(&t, "navigate").unwrap().0, ["t", "test", "navigate.e2e.ts"]);
    assert_eq!(invocation(&t, "app/chat").unwrap().0, ["t", "test", "chat.e2e.ts"]);
}

#[test]
fn a_tool_runs_on_the_device_the_benchmark_was_given() {
    let mut t = tool(None, &[]);
    t.test_argv = vec!["t".into(), "--device".into(), "{device}".into(), "test".into()];
    t.env = vec![("DEVICE".into(), "{device}".into()), ("OTHER".into(), "1".into())];
    let t = t.on_device("emulator-5556");
    assert_eq!(t.test_argv, ["t", "--device", "emulator-5556", "test"]);
    assert_eq!(t.env, [("DEVICE".to_string(), "emulator-5556".to_string()), ("OTHER".into(), "1".into())]);
}

#[test]
fn a_tool_is_not_run_on_what_it_has_no_test_for() {
    use presto_bench::orchestrate::invocation;
    assert!(invocation(&tool(Some("/app/flows"), &["invalid"]), "invalid").is_none());
    assert!(invocation(&tool(None, &[]), "app/chat").is_none());
}

#[test]
fn the_reset_waits_for_the_systems_services_before_anything_else() {
    // On the Windows runner's emulator the system server restarted under the runs ("Can't find
    // service: settings", 4 of 11 launches in 46095709019): every tool's next run failed in a
    // few hundred ms. The reset, before any run's timer, waits for the services every tool's
    // launch needs, at most a minute, and then goes on as before.
    use presto_bench::orchestrate::reset_script;
    let script = reset_script(&[]);
    let wait = script.find("service check").expect("the reset checks the services");
    assert!(wait < script.find("pm clear").unwrap(), "the services are waited for first: {script}");
    for s in ["activity", "package", "settings", "window"] {
        assert!(script.contains(&format!("service check {s}")), "{s}: {script}");
    }
    assert!(script.contains("-lt 60"), "the wait is capped: {script}");
}

#[test]
fn the_reset_stops_every_tools_agent_processes_and_apps() {
    use presto_bench::orchestrate::reset_script;
    let mut a = tool(None, &[]);
    a.agent_processes = vec!["presto-agent".into()];
    let mut b = tool(None, &[]);
    b.agent_processes = vec!["io.appium.uiautomator2.server".into(), "dev.mobile.maestro".into()];
    let script = reset_script(&[a, b]);
    assert!(script.contains("pidof presto-agent"), "{script}");
    assert!(script.contains("am force-stop io.appium.uiautomator2.server;"), "{script}");
    assert!(script.contains("am force-stop dev.mobile.maestro;"), "{script}");
    // The bench app starts from no saved state too, like Settings.
    assert!(script.contains("pm clear com.android.settings"), "{script}");
    assert!(script.contains("pm clear dev.speedrun.bench"), "{script}");
    assert!(script.contains("pm clear dev.e2e.benchmark"), "{script}");
    // A stylus-like tap (Argent's) made Gboard open its handwriting tutorial over the app.
    assert!(script.contains("settings put secure stylus_handwriting_enabled 0"), "{script}");
}

#[test]
fn a_run_of_some_tools_still_stops_the_agents_the_others_left_behind() {
    use presto_bench::orchestrate::Plan;
    let mut speedrun = tool(None, &[]);
    speedrun.agent_processes = vec!["speedrun-agent".into()];
    let mut argent = tool(None, &[]);
    argent.agent_processes = vec!["com.argent.androiddevtools".into()];
    let chosen = [speedrun.clone()];
    let known = [speedrun, argent];
    let plan = Plan {
        serial: "emulator-5554",
        platform: presto_bench::tools::Platform::Android,
        web_android_browser: None,
        tools: &chosen,
        known: &known,
        scenarios: &[],
        iterations: 0,
        version_runs: 0,
        first_round: 0,
        progress: &|_| {},
        checkpoint: &|_| {},
        outputs: None,
    };
    // Argent's devtools app, still holding the UiAutomation connection from an earlier run.
    let script = plan.reset_script();
    assert!(script.contains("am force-stop com.argent.androiddevtools;"), "{script}");
    assert!(script.contains("pidof speedrun-agent"), "{script}");
}

#[test]
fn the_bench_app_scenarios_are_its_flow_files_without_the_suite_config_or_subflows() {
    use presto_bench::orchestrate::app_scenarios;
    let d = tempfile::tempdir().unwrap();
    for f in ["chat.yaml", "cart.yaml", "config.yaml", "notes.md"] {
        std::fs::write(d.path().join(f), "").unwrap();
    }
    std::fs::create_dir(d.path().join("_shared")).unwrap();
    std::fs::write(d.path().join("_shared/guest.yaml"), "").unwrap();
    assert_eq!(app_scenarios(d.path(), "app"), ["app/cart", "app/chat"]);
    assert_eq!(app_scenarios(d.path(), "tam"), ["tam/cart", "tam/chat"]);
}

#[test]
fn merging_adds_new_tools_to_the_results_after_the_old_ones() {
    use presto_bench::orchestrate::merge_tools;
    let old = vec!["maestro-runner".to_string(), "speedrun".into(), "presto".into()];
    let new = vec!["speedrun".to_string(), "presto".into(), "maestro".into(), "appium".into()];
    assert_eq!(merge_tools(&old, &new), ["maestro-runner", "speedrun", "presto", "maestro", "appium"]);
}

#[test]
fn the_real_java_is_found_from_its_settings_not_the_path_redirector() {
    use presto_bench::orchestrate::java_home;
    let out = "Property settings:\n    file.encoding = UTF-8\n    java.home = C:\\Program Files\\Java\\jdk-17\n    java.vendor = Oracle\n";
    assert_eq!(java_home(out).as_deref(), Some(r"C:\Program Files\Java\jdk-17"));
    assert_eq!(java_home("no java here"), None);
}

#[test]
fn results_from_separate_jobs_combine_into_one() {
    use std::collections::BTreeMap;
    use presto_bench::metrics::{RunRecord, StaticInfo};
    use presto_bench::orchestrate::{combine_results, Results};
    let run = |tool: &str, scenario: &str| RunRecord { tool: tool.into(), scenario: scenario.into(), passed: true, ..Default::default() };
    let job = |scenario: &str, tools: &[&str]| Results {
        meta: BTreeMap::from([("Device".to_string(), "emulator-5554".to_string()), ("Job".to_string(), scenario.to_string())]),
        tools: tools.iter().map(|t| t.to_string()).collect(),
        statics: tools.iter().map(|t| (t.to_string(), StaticInfo { install_bytes: Some(1.0), version: format!("{t} 1") })).collect(),
        runs: tools.iter().map(|t| run(t, scenario)).collect(),
    };
    let all = combine_results(vec![job("launch", &["presto", "maestro"]), job("tam/login_form", &["presto", "maestro", "argent"])]);
    assert_eq!(all.runs.len(), 5, "every job's runs");
    assert_eq!(all.tools, vec!["presto", "maestro", "argent"]);
    assert_eq!(all.statics.len(), 3);
    assert_eq!(all.meta["Device"], "emulator-5554");
}

#[test]
fn the_ios_reset_stops_and_clears_the_benchmark_apps_settings_included() {
    use presto_bench::orchestrate::ios_reset_script;
    let s = ios_reset_script("UDID-1");
    // simctl found once, not by xcrun on each of the ~10 calls.
    assert!(s.starts_with("S=$(xcrun -f simctl);"), "{s}");
    for app in ["com.apple.Preferences", "dev.speedrun.bench", "dev.e2e.benchmark"] {
        assert!(s.contains(&format!("\"$S\" terminate UDID-1 {app}")), "stops {app}: {s}");
        assert!(s.contains(&format!("\"$S\" get_app_container UDID-1 {app} data")), "clears {app}'s data: {s}");
    }
    // Light mode, as the Android reset leaves the emulator: set only when it is not already.
    assert!(s.contains("\"$S\" ui UDID-1 appearance light"), "{s}");
    assert!(s.contains("[ \"$(\"$S\" ui UDID-1 appearance)\" = light ] ||"), "{s}");
    assert!(!s.contains("SpringBoard"), "a run that passed leaves the home screen alone: {s}");
}

#[test]
fn the_ios_reset_undoes_the_simulator_preferences_a_tool_wrote() {
    // maestro-runner 1.1.29 (pkg/driver/devicelab_ios_legacy/simprefs.go) writes Reduce Motion
    // on and password AutoFill off into the simulator, and leaves them there: every tool run
    // after it in a job inherited them (presto failed app/profile 5 of 5 under Reduce Motion,
    // passed when speedrun ran before it). Each key goes back to the simulator's default, absent.
    use presto_bench::orchestrate::{ios_reset_script, IOS_TOOL_PREFS};
    assert_eq!(IOS_TOOL_PREFS, [("com.apple.Accessibility", "ReduceMotionEnabled"), ("com.apple.WebUI", "AutoFillPasswords")]);
    let s = ios_reset_script("UDID-1");
    for (domain, key) in IOS_TOOL_PREFS {
        assert!(s.contains(&format!("\"$S\" spawn UDID-1 defaults delete {domain} {key} 2>/dev/null")), "{domain} {key}: {s}");
    }
    // Before the apps' clearing is waited for, so the next launch of any app reads the default.
    let delete = s.find("defaults delete").unwrap();
    assert!(delete < s.find("wait;").unwrap(), "{s}");
}

#[test]
fn the_ios_reboot_shuts_the_simulator_down_and_boots_it_again() {
    // A system prompt a failed run left up ("Open in “Speedrun Bench”?") stays over every app
    // launched after it. Restarting SpringBoard alone cleared it but left the simulator unable
    // to rotate or to answer the photos prompt for every tool after: a reboot starts it afresh.
    use presto_bench::orchestrate::ios_reboot_script;
    let s = ios_reboot_script("UDID-1");
    let down = s.find("simctl shutdown UDID-1").expect("shuts it down");
    let up = s.find("simctl boot UDID-1").expect("boots it");
    let ready = s.find("simctl bootstatus UDID-1 -b").expect("waits until it has booted");
    assert!(down < up && up < ready, "{s}");
    assert!(!s.contains("SpringBoard"), "{s}");
}

#[test]
fn each_runs_whole_output_is_kept_when_asked() {
    // A run's record keeps only the last lines of a failure: for where the time went, or why
    // a run failed, every run's output is written to a folder.
    use presto_bench::orchestrate::{execute, Plan};
    let mut t = tool(Some("."), &[]);
    t.name = "echoer".into();
    t.test_argv = if cfg!(windows) { vec!["cmd".into(), "/c".into(), "echo".into(), "step".into()] } else { vec!["echo".into(), "step".into()] };
    t.flows_dir = ".".into();
    let d = tempfile::tempdir().unwrap();
    let plan = Plan {
        serial: "no-such-device",
        platform: presto_bench::tools::Platform::Android,
        web_android_browser: None,
        tools: &[t.clone()],
        known: &[t],
        scenarios: &["app/x".to_string()],
        iterations: 2,
        version_runs: 0,
        first_round: 0,
        progress: &|_| {},
        checkpoint: &|_| {},
        outputs: Some(d.path()),
    };
    let _ = execute(&plan);
    for name in ["echoer-warmup.txt", "echoer-0.txt", "echoer-1.txt"] {
        let f = d.path().join("app_x").join(name);
        let text = std::fs::read_to_string(&f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        assert!(text.contains("step"), "{name}: {text}");
    }
}

#[test]
fn on_ios_each_tool_runs_as_a_block_after_the_other_agents_are_stopped() {
    // An iOS test runner stays up between runs, and an idle one slows the next tool's runs: on
    // iOS each tool's warm-up and runs go together, with every runner stopped before them.
    use presto_bench::orchestrate::{schedule, Step};
    use presto_bench::tools::Platform;
    let steps = schedule(Platform::Ios, &["a", "b"], 2);
    assert_eq!(
        steps,
        vec![
            Step::StopAgents, Step::Warmup(0), Step::Run(0, 0), Step::Run(0, 1),
            Step::StopAgents, Step::Warmup(1), Step::Run(1, 0), Step::Run(1, 1),
        ]
    );
}

#[test]
fn on_android_the_tools_take_turns_each_iteration() {
    // The Android reset stops every agent before every run already: the tools interleave, so a
    // device that slows over the hours affects them alike.
    use presto_bench::orchestrate::{schedule, Step};
    use presto_bench::tools::Platform;
    let steps = schedule(Platform::Android, &["a", "b"], 2);
    assert_eq!(steps, vec![Step::Warmup(0), Step::Warmup(1), Step::Run(0, 0), Step::Run(1, 0), Step::Run(0, 1), Step::Run(1, 1)]);
}

#[test]
fn stopping_the_ios_agents_terminates_every_test_runner_on_the_simulator() {
    use presto_bench::orchestrate::ios_stop_agents_script;
    let s = ios_stop_agents_script("UDID-1");
    // The runners' hosts first, and gone, before the runners: a host relaunches a stopped runner.
    // Appium's host is `xcodebuild build-for-testing test-without-building`: other words between.
    let host = s.find("pkill -f 'xcodebuild.*test-without-building'").expect("stops the runner hosts");
    assert!(s.contains("pgrep -f 'xcodebuild.*test-without-building'"), "waits for them to exit: {s}");
    assert!(host < s.find("simctl terminate").unwrap(), "hosts before runners: {s}");
    assert!(s.contains(".xctrunner"), "test runners by their bundle id: {s}");
    assert!(s.contains("xcrun simctl terminate UDID-1"), "{s}");
}

#[test]
fn on_ios_every_run_after_a_failure_starts_on_a_rebooted_simulator() {
    // After a failed run the simulator is rebooted and the tool warmed up again, unrecorded,
    // before its next run, every time: a tool that fails now and then (argent) also leaves what
    // fails its next run, and one failure on a fresh simulator does not say it always fails.
    // The next tool always starts on a simulator rebooted after a failure.
    use std::cell::RefCell;
    use presto_bench::orchestrate::{execute, Plan};
    let mut failer = tool(Some("."), &[]);
    failer.name = "failer".into();
    failer.test_argv = if cfg!(windows) { vec!["cmd".into(), "/c".into(), "echo step& exit 1".into()] } else { vec!["sh".into(), "-c".into(), "echo step; exit 1".into()] };
    failer.flows_dir = ".".into();
    let mut passer = tool(Some("."), &[]);
    passer.name = "passer".into();
    passer.test_argv = if cfg!(windows) { vec!["cmd".into(), "/c".into(), "echo".into(), "step".into()] } else { vec!["echo".into(), "step".into()] };
    passer.flows_dir = ".".into();
    let d = tempfile::tempdir().unwrap();
    let said = RefCell::new(Vec::<String>::new());
    let tools = [failer, passer];
    let plan = Plan {
        serial: "no-such-simulator",
        platform: presto_bench::tools::Platform::Ios,
        web_android_browser: None,
        tools: &tools,
        known: &tools,
        scenarios: &["app/x".to_string()],
        iterations: 3,
        version_runs: 0,
        first_round: 0,
        progress: &|line| said.borrow_mut().push(line.to_string()),
        checkpoint: &|_| {},
        outputs: Some(d.path()),
    };
    let runs = execute(&plan).unwrap();
    assert_eq!(runs.len(), 6, "only the recorded runs");
    let out = |name: &str| d.path().join("app_x").join(name).exists();
    for name in ["failer-warmup.txt", "failer-0-rewarm.txt", "failer-0.txt", "failer-1-rewarm.txt", "failer-1.txt", "failer-2-rewarm.txt", "failer-2.txt", "passer-warmup.txt", "passer-0.txt"] {
        assert!(out(name), "{name}");
    }
    let reboots = said.borrow().iter().filter(|l| l.contains("rebooted")).count();
    assert_eq!(reboots, 4, "before each of failer's runs, and before passer's warm-up: {:?}", said.borrow());
}

#[test]
fn the_ios_reset_clears_the_apps_at_once_from_remembered_containers() {
    // The three apps are independent: each is stopped and cleared in the background, all
    // waited for. An app's data folder is remembered between resets (a reinstall moves it:
    // a remembered folder that is gone is looked up again). The preferences a tool left go back
    // to their defaults beside them.
    use presto_bench::orchestrate::{ios_reset_script, IOS_TOOL_PREFS};
    let s = ios_reset_script("UDID-1");
    assert_eq!(s.matches(" ) & ").count(), 3 + IOS_TOOL_PREFS.len(), "{s}");
    let wait = s.find("wait;").expect("waits for all three");
    assert!(wait < s.find("appearance light").unwrap(), "{s}");
    assert!(s.contains("presto-bench-container-UDID-1-dev.speedrun.bench"), "{s}");
    assert!(s.contains("[ -d \"$d\" ] ||"), "a remembered folder is checked: {s}");
}

#[test]
fn the_agent_memory_sampler_runs_only_where_it_can_read_anything() {
    // It reads `adb shell ps`: on iOS it would spawn adb twice a second during every measured
    // run and find nothing.
    use presto_bench::orchestrate::samples_agent_memory;
    use presto_bench::tools::Platform;
    let mut t = tool(None, &[]);
    assert!(!samples_agent_memory(Platform::Ios, &t));
    assert!(!samples_agent_memory(Platform::Android, &t), "no processes named");
    t.agent_processes = vec!["presto-agent".into()];
    assert!(samples_agent_memory(Platform::Android, &t));
    assert!(!samples_agent_memory(Platform::Ios, &t));
}

#[test]
fn leftover_ios_test_runners_are_found_from_launchd_not_the_app_list() {
    // `simctl listapps` dumps every installed app's plist; launchd lists what is running.
    use presto_bench::orchestrate::ios_stop_agents_script;
    let s = ios_stop_agents_script("UDID-1");
    assert!(!s.contains("listapps"), "{s}");
    assert!(s.contains("spawn UDID-1 launchctl list"), "{s}");
    assert!(s.contains("xctrunner"), "{s}");
}

/// A process that takes about two seconds, whatever arguments it was meant for.
fn two_seconds() -> std::process::Command {
    let mut c = if cfg!(windows) {
        let mut c = std::process::Command::new("ping");
        c.args(["-n", "3", "127.0.0.1"]);
        c
    } else {
        let mut c = std::process::Command::new("sleep");
        c.arg("2");
        c
    };
    c.stdout(std::process::Stdio::null());
    c
}

#[test]
fn the_android_reset_removes_the_forwards_while_its_shell_runs() {
    // Two adb clients one after the other before every run (about 2,000 a field): the forwards
    // are the host's and the shell stops the device's agents, so neither waits for the other.
    use std::sync::Mutex;
    use presto_bench::orchestrate::reset_device_with;
    let calls = Mutex::new(Vec::<String>::new());
    let started = std::time::Instant::now();
    reset_device_with("emulator-5554", &[tool(None, &[])], &|args: &[&str]| {
        calls.lock().unwrap().push(args.join(" "));
        two_seconds().spawn()
    });
    let took = started.elapsed();
    let calls = calls.into_inner().unwrap();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_eq!(calls[0], "-s emulator-5554 forward --remove-all");
    assert!(calls[1].starts_with("-s emulator-5554 shell "), "{calls:?}");
    assert!(took >= std::time::Duration::from_millis(1900), "both finished first: {took:?}");
    assert!(took < std::time::Duration::from_millis(3300), "one after the other: {took:?}");
}

#[test]
fn the_tools_versions_are_read_at_once() {
    // Each `--version` is a JVM, Node or WSL start (1-3 s): one after another they held every
    // job up before its first run. Each tool's install size is still read after its version.
    use presto_bench::orchestrate::statics_of;
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("bin"), vec![0u8; 100]).unwrap();
    let tools: Vec<_> = ["a", "b", "c"]
        .iter()
        .map(|n| {
            let mut t = tool(None, &[]);
            t.name = n.to_string();
            t.version_argv = if cfg!(windows) {
                vec!["cmd".into(), "/c".into(), format!("ping -n 3 127.0.0.1 >nul & echo {n} 1.0")]
            } else {
                vec!["sh".into(), "-c".into(), format!("sleep 2; echo {n} 1.0")]
            };
            t.flows_dir = ".".into();
            t.install_files = vec![d.path().join("bin").display().to_string()];
            t
        })
        .collect();
    let started = std::time::Instant::now();
    let statics = statics_of(&tools);
    let took = started.elapsed();
    assert_eq!(statics.keys().collect::<Vec<_>>(), ["a", "b", "c"]);
    for (n, s) in &statics {
        assert_eq!(s.version, format!("{n} 1.0"));
        assert_eq!(s.install_bytes, Some(100.0));
    }
    assert!(took < std::time::Duration::from_millis(3300), "one after another: {took:?}");
}

/// A plan of no runs on `platform`, with the browser package of a field on an Android device, if
/// it is one.
fn plan_on<'a>(platform: presto_bench::tools::Platform, web_android_browser: Option<&'a str>) -> presto_bench::orchestrate::Plan<'a> {
    presto_bench::orchestrate::Plan {
        serial: "emulator-5554",
        platform,
        web_android_browser,
        tools: &[],
        known: &[],
        scenarios: &[],
        iterations: 0,
        version_runs: 0,
        first_round: 0,
        progress: &say_nothing,
        checkpoint: &keep_nothing,
        outputs: None,
    }
}

fn say_nothing(_: &str) {}

fn keep_nothing(_: &[presto_bench::metrics::RunRecord]) {}

#[test]
fn on_chrome_on_android_every_run_starts_with_no_flags_file_and_no_debug_app() {
    // Each tool's Chrome reads /data/local/tmp/chrome-command-line while Chrome is the debug app
    // (`am set-debug-app --persistent`), and both stay on the device after the tool that set them:
    // the next tool would start Chrome with the last one's flags, or a crashed run's. Before every
    // run, whichever tool's, the reset takes both away and stops Chrome, so each tool starts the
    // Chrome it sets up itself.
    use presto_bench::tools::Platform;
    // Chrome, or the Chromium build a field installs instead (PRESTO_ANDROID_BROWSER): the
    // package stopped is the field's, the one each tool made the debug app. Both read the same
    // flags file.
    for pkg in ["com.android.chrome", "org.chromium.chrome"] {
        let s = plan_on(Platform::Web, Some(pkg)).web_reset_script().expect("the browser on a device is reset");
        let at = |p: &str| s.find(p).unwrap_or_else(|| panic!("{p} not in the reset: {s}"));
        at("rm -f /data/local/tmp/chrome-command-line");
        assert!(at("am clear-debug-app") < at(&format!("am force-stop {pkg}")), "the debug app cleared before the browser stops: {s}");
        // Each run's step not hanging on the one before failing: every step runs.
        assert!(!s.contains("&&"), "{s}");
    }
    let chromium = plan_on(Platform::Web, Some("org.chromium.chrome")).web_reset_script().unwrap();
    assert!(!chromium.contains("com.android.chrome"), "{chromium}");
}

#[test]
fn the_field_browser_is_chrome_unless_presto_android_browser_names_another() {
    // The same variable, and the same default, as presto and the other tools read.
    use presto_bench::orchestrate::android_browser_package;
    assert_eq!(android_browser_package(None), "com.android.chrome");
    assert_eq!(android_browser_package(Some("  ")), "com.android.chrome");
    assert_eq!(android_browser_package(Some(" org.chromium.chrome ")), "org.chromium.chrome");
}

#[test]
fn a_desktop_browser_or_an_android_app_field_has_no_chrome_reset() {
    use presto_bench::tools::Platform;
    assert_eq!(plan_on(Platform::Web, None).web_reset_script(), None, "a desktop Chrome is each run's own");
    assert_eq!(plan_on(Platform::Android, Some("com.android.chrome")).web_reset_script(), None, "the Android reset is the app field's");
    assert_eq!(plan_on(Platform::Ios, Some("com.android.chrome")).web_reset_script(), None);
}

#[test]
fn the_chrome_reset_is_one_adb_shell_on_the_device_waited_for() {
    use std::sync::Mutex;
    use presto_bench::orchestrate::{chrome_reset_script, reset_chrome_with};
    let calls = Mutex::new(Vec::<String>::new());
    let started = std::time::Instant::now();
    reset_chrome_with("emulator-5554", "org.chromium.chrome", &|args: &[&str]| {
        calls.lock().unwrap().push(args.join(" "));
        two_seconds().spawn()
    });
    assert!(started.elapsed() >= std::time::Duration::from_millis(1900), "the run starts after the reset has ended");
    assert_eq!(calls.into_inner().unwrap(), [format!("-s emulator-5554 shell {}", chrome_reset_script("org.chromium.chrome"))]);
}

#[test]
fn a_chrome_reset_that_cannot_reach_the_device_still_lets_every_run_go_ahead() {
    // The reset is best-effort, as the Android one is: a device adb cannot reach (or no adb at
    // all) fails the tool's run, not the benchmark.
    use presto_bench::orchestrate::execute;
    use presto_bench::tools::Platform;
    let mut t = tool(Some("."), &[]);
    t.name = "echoer".into();
    t.test_argv = if cfg!(windows) { vec!["cmd".into(), "/c".into(), "echo".into(), "step".into()] } else { vec!["echo".into(), "step".into()] };
    t.flows_dir = ".".into();
    let tools = [t];
    let mut plan = plan_on(Platform::Web, Some("com.android.chrome"));
    plan.serial = "no-such-device";
    plan.tools = &tools;
    plan.known = &tools;
    let scenarios = ["app/x".to_string()];
    plan.scenarios = &scenarios;
    plan.iterations = 2;
    let runs = execute(&plan).unwrap();
    assert_eq!(runs.len(), 2);
    assert!(runs.iter().all(|r| r.passed), "{runs:?}");
}

#[test]
fn on_the_web_the_tools_take_turns_each_iteration_as_on_android() {
    // Each run launches a Chrome of its own: nothing kept between runs to slow another tool.
    use presto_bench::orchestrate::{schedule, Step};
    use presto_bench::tools::Platform;
    let steps = schedule(Platform::Web, &["a", "b"], 2);
    assert_eq!(steps, vec![Step::Warmup(0), Step::Warmup(1), Step::Run(0, 0), Step::Run(1, 0), Step::Run(0, 1), Step::Run(1, 1)]);
}

#[test]
fn the_plan_runs_both_builds_in_turn_when_an_ab_base_is_given() {
    // An A/B job (web-bench's ab_base): the PR's presto and the base's take turns run by run
    // on the one runner, and which goes first alternates by round, so neither always runs
    // second (on a runner warmed, or slowed, by the other).
    use presto_bench::orchestrate::{schedule, Step, AB_BASE};
    use presto_bench::tools::Platform;
    let steps = schedule(Platform::Web, &["presto", AB_BASE], 3);
    assert_eq!(steps, vec![Step::Warmup(0), Step::Warmup(1), Step::Run(0, 0), Step::Run(1, 0), Step::Run(1, 1), Step::Run(0, 1), Step::Run(0, 2), Step::Run(1, 2)]);
    // In either order of the tools.
    let steps = schedule(Platform::Web, &[AB_BASE, "presto"], 2);
    assert_eq!(steps, vec![Step::Warmup(0), Step::Warmup(1), Step::Run(0, 0), Step::Run(1, 0), Step::Run(1, 1), Step::Run(0, 1)]);
}

#[test]
fn an_ab_run_a_round_at_a_time_alternates_who_goes_first_by_its_round() {
    // run-web-android.sh runs a round per harness run (the emulator crashes now and then, and a
    // lost round is run again): each is iteration 0 of its own, so the round it is says who goes
    // first, or presto would always run first.
    use presto_bench::orchestrate::{schedule, schedule_from, Step, AB_BASE};
    use presto_bench::tools::Platform;
    let ab = ["presto", AB_BASE];
    assert_eq!(schedule_from(Platform::Web, &ab, 1, 0), vec![Step::Warmup(0), Step::Warmup(1), Step::Run(0, 0), Step::Run(1, 0)]);
    assert_eq!(schedule_from(Platform::Web, &ab, 1, 1), vec![Step::Warmup(0), Step::Warmup(1), Step::Run(1, 0), Step::Run(0, 0)]);
    assert_eq!(schedule_from(Platform::Web, &ab, 2, 3), vec![Step::Warmup(0), Step::Warmup(1), Step::Run(1, 0), Step::Run(0, 0), Step::Run(0, 1), Step::Run(1, 1)]);
    // From round 0 it is the schedule as it was; and a run that is no A/B keeps its order.
    assert_eq!(schedule_from(Platform::Web, &ab, 3, 0), schedule(Platform::Web, &ab, 3));
    assert_eq!(schedule_from(Platform::Web, &["a", "b"], 1, 1), schedule(Platform::Web, &["a", "b"], 1));
}

#[test]
fn the_plan_runs_its_first_iteration_as_the_round_it_is_given() {
    use presto_bench::orchestrate::{execute, AB_BASE};
    use presto_bench::tools::Platform;
    let echoer = |name: &str| {
        let mut t = tool(Some("."), &[]);
        t.name = name.into();
        t.test_argv = if cfg!(windows) { vec!["cmd".into(), "/c".into(), "echo".into(), "step".into()] } else { vec!["echo".into(), "step".into()] };
        t.flows_dir = ".".into();
        t
    };
    let tools = [echoer("presto"), echoer(AB_BASE)];
    let mut plan = plan_on(Platform::Web, None);
    plan.tools = &tools;
    plan.known = &tools;
    let scenarios = ["app/x".to_string()];
    plan.scenarios = &scenarios;
    plan.iterations = 1;
    plan.first_round = 1;
    let order: Vec<String> = execute(&plan).unwrap().into_iter().map(|r| r.tool).collect();
    assert_eq!(order, [AB_BASE, "presto"]);
}

#[test]
fn the_agent_memory_breakdown_is_taken_at_each_new_peak_and_kept_per_run() {
    // PRESTO_BENCH_AGENT_MEMINFO: the sampler takes `dumpsys meminfo` of the agent at its
    // first sample and again each time it grows 1 MB past the last one taken, and the run's
    // last (its peak) is kept beside its outputs.
    use presto_bench::orchestrate::{meminfo_file, worth_a_breakdown};
    assert!(worth_a_breakdown(None, 130_000.0), "the first sample");
    assert!(!worth_a_breakdown(Some(130_000.0), 130_900.0), "under a megabyte more");
    assert!(worth_a_breakdown(Some(130_000.0), 131_100.0), "a megabyte more");
    assert!(!worth_a_breakdown(Some(130_000.0), 120_000.0), "less");
    let f = meminfo_file(std::path::Path::new("outputs"), "app/drag", "presto-3");
    assert_eq!(f, std::path::Path::new("outputs").join("meminfo").join("app_drag-presto-3.txt"));
}

#[test]
fn an_agent_activity_manager_does_not_know_is_broken_down_from_its_own_mappings() {
    // presto's and speedrun's agents are app_process processes the shell starts, not apps:
    // `dumpsys meminfo <name>` answers "No process found" for them (run 46139460683, every dump).
    // The breakdown then falls back to the process's own mappings in /proc, by mapping name.
    use presto_bench::orchestrate::breakdown_command;
    let c = breakdown_command("presto-agent");
    assert!(c.contains("dumpsys meminfo presto-agent"), "{c}");
    assert!(c.contains("No process found"), "{c}");
    assert!(c.contains("pidof presto-agent"), "{c}");
    assert!(c.contains("/proc/$p/smaps_rollup") && c.contains("/proc/$p/smaps"), "{c}");
}

#[test]
fn a_sample_keeps_the_peak_and_breaks_the_memory_down_at_new_peaks_when_asked() {
    use std::sync::{Arc, Mutex};
    use presto_bench::orchestrate::Sample;
    let rss = Arc::new(Mutex::new(130_000u32));
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let (r, a) = (rss.clone(), asked.clone());
    let shell = move |cmd: &str| {
        a.lock().unwrap().push(cmd.to_string());
        Some(if cmd.starts_with("ps") { format!("RSS NAME\n{} presto-agent\n", r.lock().unwrap()) } else { "** MEMINFO **".to_string() })
    };
    let mut s = Sample { names: vec!["presto-agent".into()], breakdown: true, taken: None, peak: Arc::new(Mutex::new(None)), dump: Arc::new(Mutex::new(None)) };
    s.once(&shell);
    assert_eq!(*s.peak.lock().unwrap(), Some(130_000.0));
    assert!(s.dump.lock().unwrap().as_deref().unwrap().starts_with("presto-agent at 130000 KB RSS\n** MEMINFO **"));
    *rss.lock().unwrap() = 130_500;
    s.once(&shell);
    assert_eq!(asked.lock().unwrap().iter().filter(|c| c.contains("dumpsys meminfo")).count(), 1, "under a megabyte more: no new breakdown");
    *rss.lock().unwrap() = 132_000;
    s.once(&shell);
    assert_eq!(asked.lock().unwrap().iter().filter(|c| c.as_str() == presto_bench::orchestrate::breakdown_command("presto-agent")).count(), 2);
    assert!(s.dump.lock().unwrap().as_deref().unwrap().starts_with("presto-agent at 132000 KB"));
    // Without one asked for (field runs): ps only.
    let mut off = Sample { names: vec!["presto-agent".into()], breakdown: false, taken: None, peak: Arc::new(Mutex::new(None)), dump: Arc::new(Mutex::new(None)) };
    let n = asked.lock().unwrap().len();
    off.once(&shell);
    assert_eq!(asked.lock().unwrap()[n..], ["ps -A -o RSS,NAME".to_string()]);
    assert!(off.dump.lock().unwrap().is_none());
    // An agent not running: nothing.
    *rss.lock().unwrap() = 0;
    let mut gone = Sample { names: vec!["speedrun-agent".into()], breakdown: true, taken: None, peak: Arc::new(Mutex::new(None)), dump: Arc::new(Mutex::new(None)) };
    gone.once(&shell);
    assert_eq!(*gone.peak.lock().unwrap(), None);
}

#[test]
fn a_breakdown_the_device_did_not_answer_keeps_the_peak_and_is_asked_for_again() {
    use std::sync::{Arc, Mutex};
    use presto_bench::orchestrate::Sample;
    let asked = Arc::new(Mutex::new(0));
    let a = asked.clone();
    let shell = move |cmd: &str| {
        if cmd.starts_with("ps") {
            return Some("RSS NAME\n130000 presto-agent\n".to_string());
        }
        *a.lock().unwrap() += 1;
        None
    };
    let mut s = Sample { names: vec!["presto-agent".into()], breakdown: true, taken: None, peak: Arc::new(Mutex::new(None)), dump: Arc::new(Mutex::new(None)) };
    s.once(&shell);
    s.once(&shell);
    assert_eq!(*s.peak.lock().unwrap(), Some(130_000.0));
    assert!(s.dump.lock().unwrap().is_none());
    assert_eq!(*asked.lock().unwrap(), 2, "none taken: the next sample asks again");
}

#[test]
fn a_breakdown_is_asked_for_by_a_non_empty_setting() {
    use std::ffi::OsStr;
    use presto_bench::orchestrate::meminfo_wanted;
    assert!(meminfo_wanted(Some(OsStr::new("1"))));
    assert!(!meminfo_wanted(Some(OsStr::new(""))));
    assert!(!meminfo_wanted(None));
}

#[test]
fn a_sampler_with_no_device_to_ask_finishes_with_no_peak_and_no_breakdown() {
    use presto_bench::orchestrate::AgentSampler;
    let s = AgentSampler::start("presto-no-such-device", vec!["presto-agent".into()], true);
    std::thread::sleep(std::time::Duration::from_millis(700));
    assert_eq!(s.finish_with_breakdown(), (None, None));
    let s = AgentSampler::start("presto-no-such-device", vec!["presto-agent".into()], false);
    assert_eq!(s.finish(), None);
}

#[test]
fn a_runs_breakdown_is_written_beside_its_outputs() {
    use presto_bench::orchestrate::keep_breakdown;
    let dir = std::env::temp_dir().join(format!("vb-meminfo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    keep_breakdown(Some(&dir), "app/drag", "presto-0", Some("** MEMINFO **".into()));
    assert_eq!(std::fs::read_to_string(dir.join("meminfo").join("app_drag-presto-0.txt")).unwrap(), "** MEMINFO **");
    keep_breakdown(Some(&dir), "launch", "presto-0", None);
    assert!(!dir.join("meminfo").join("launch-presto-0.txt").exists(), "none taken");
    keep_breakdown(None, "launch", "presto-1", Some("x".into()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// One benchmark run's results for `pool_results`: presto and playwright, `web/login_form`
/// five times each at the given times, in a batch of the run's own.
fn pool_input(batch: &str, presto_ms: f64, playwright_ms: f64, playwright_version: &str) -> Results {
    use std::collections::BTreeMap;
    use presto_bench::metrics::{RunRecord, StaticInfo};
    let version = |t: &str| if t == "playwright" { playwright_version.to_string() } else { "presto 0.1.0 (agent 00aa)".to_string() };
    let runs = [("presto", presto_ms), ("playwright", playwright_ms)]
        .iter()
        .flat_map(|(t, ms)| {
            (0..5).map(move |i| RunRecord {
                tool: t.to_string(),
                scenario: "web/login_form".into(),
                iteration: i,
                wall_ms: *ms,
                passed: true,
                batch: Some(batch.to_string()),
                version: Some(version(t)),
                ..Default::default()
            })
        })
        .collect();
    Results {
        meta: BTreeMap::from([
            ("Iterations".to_string(), "5 recorded runs per tool and scenario, after one warm-up".to_string()),
            ("Started (Unix time)".to_string(), batch.to_string()),
        ]),
        tools: vec!["presto".into(), "playwright".into()],
        statics: ["presto", "playwright"].iter().map(|t| (t.to_string(), StaticInfo { install_bytes: Some(1.0), version: version(t) })).collect(),
        runs,
    }
}

#[test]
fn pooled_runs_are_scored_as_one_batch_for_every_tool() {
    use presto_bench::metrics::compute;
    use presto_bench::orchestrate::pool_results;
    let pooled = pool_results(vec![pool_input("100", 1000.0, 2000.0, "playwright 1.65.1"), pool_input("200", 3000.0, 4000.0, "playwright 1.65.1")]).unwrap();
    assert_eq!(pooled.runs.len(), 20, "every run of both");
    let batches: std::collections::BTreeSet<_> = pooled.runs.iter().map(|r| r.batch.clone()).collect();
    assert_eq!(batches.len(), 1, "one batch: {batches:?}");
    let ms = compute(&pooled.runs, &pooled.statics, &pooled.tools);
    let flow = ms.iter().find(|m| m.key == "web-login_form").unwrap();
    // The median of all ten runs, for each tool alike: not presto's latest batch (3.0 s) and
    // the competition's best (2.0 s).
    assert_eq!(flow.values["presto"], Some(2.0));
    assert_eq!(flow.values["playwright"], Some(3.0));
    assert_eq!(pooled.meta["Iterations"], "10 recorded runs per tool and scenario, pooled from 2 benchmark runs, after one warm-up each");
}

#[test]
fn pooling_runs_of_different_tool_versions_fails() {
    use presto_bench::orchestrate::pool_results;
    let e = pool_results(vec![pool_input("100", 1000.0, 2000.0, "playwright 1.65.1"), pool_input("200", 3000.0, 4000.0, "playwright 1.66.0")]).unwrap_err();
    let msg = format!("{e:#}");
    assert!(msg.contains("playwright") && msg.contains("playwright 1.65.1") && msg.contains("playwright 1.66.0"), "{msg}");
}

#[test]
fn merge_pools_with_pool_and_keeps_each_batch_without() {
    let d = tempfile::tempdir().unwrap();
    let a = d.path().join("a.json");
    let b = d.path().join("b.json");
    std::fs::write(&a, serde_json::to_string(&pool_input("100", 1000.0, 2000.0, "playwright 1.65.1")).unwrap()).unwrap();
    std::fs::write(&b, serde_json::to_string(&pool_input("200", 3000.0, 4000.0, "playwright 1.65.1")).unwrap()).unwrap();
    let merge = |extra: &[&str], out: &std::path::Path| {
        std::process::Command::new(env!("CARGO_BIN_EXE_presto-bench")).arg("merge").args(extra).arg(out).arg(&a).arg(&b).output().unwrap()
    };
    let read = |p: &std::path::Path| -> Results { serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap() };
    let batches = |r: &Results| r.runs.iter().map(|r| r.batch.clone()).collect::<std::collections::BTreeSet<_>>().len();

    let pooled = d.path().join("pooled.json");
    let o = merge(&["--pool"], &pooled);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let r = read(&pooled);
    assert_eq!((r.runs.len(), batches(&r)), (20, 1));
    assert!(r.meta["Iterations"].starts_with("10 recorded runs"), "{}", r.meta["Iterations"]);

    let plain = d.path().join("plain.json");
    let o = merge(&[], &plain);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let r = read(&plain);
    assert_eq!((r.runs.len(), batches(&r)), (20, 2), "without --pool, each job keeps its batch");
    assert_eq!(r.meta["Iterations"], "5 recorded runs per tool and scenario, after one warm-up");

    // Different versions: merge --pool fails and writes nothing.
    std::fs::write(&b, serde_json::to_string(&pool_input("200", 3000.0, 4000.0, "playwright 1.66.0")).unwrap()).unwrap();
    let failed = d.path().join("failed.json");
    let o = merge(&["--pool"], &failed);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("playwright 1.66.0"), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(!failed.exists());
}

/// Results recorded before the project was renamed: its tool records under the old name,
/// beside a competitor's. `old` is the name the project had then.
fn results_named(old: &str) -> String {
    let run = |tool: &str, scenario: &str, ms: f64, version: &str| {
        serde_json::json!({"tool": tool, "scenario": scenario, "iteration": 0, "wall_ms": ms, "peak_rss_kb": ms, "cpu_ms": ms,
            "passed": true, "agent_rss_kb": null, "batch": "100", "version": version})
    };
    let v = format!("{old} 0.1.0 (agent 00aa)");
    let mut runs = Vec::new();
    for (scenario, ours, theirs) in [("launch", 900.0, 1000.0), ("navigate", 1100.0, 1000.0), ("scroll", 800.0, 1200.0)] {
        runs.push(run(old, scenario, ours, &v));
        runs.push(run(&format!("{old}-base"), scenario, ours + 5.0, &v));
        runs.push(run("maestro", scenario, theirs, "maestro 2.11.0"));
    }
    serde_json::json!({
        "meta": {"Where each tool ran": format!("{old} and maestro natively on the runner")},
        "tools": [old, "maestro"],
        "statics": {old: {"install_bytes": 2.0e6, "version": v}, format!("{old}-base"): {"install_bytes": 2.0e6, "version": v},
            "maestro": {"install_bytes": 3.0e8, "version": "maestro 2.11.0"}},
        "runs": runs,
    })
    .to_string()
}

#[test]
fn results_recorded_as_virtuoso_read_as_presto() {
    let r: Results = serde_json::from_str(&results_named("virtuoso")).unwrap();
    assert_eq!(r.tools, ["presto", "maestro"]);
    assert_eq!(r.statics.keys().collect::<Vec<_>>(), ["maestro", "presto", "presto-base"]);
    assert_eq!(r.statics["presto"].version, "presto 0.1.0 (agent 00aa)");
    assert_eq!(r.statics["maestro"].version, "maestro 2.11.0");
    let tools: std::collections::BTreeSet<_> = r.runs.iter().map(|x| x.tool.as_str()).collect();
    assert_eq!(tools.into_iter().collect::<Vec<_>>(), ["maestro", "presto", "presto-base"]);
    assert!(r.runs.iter().filter(|x| x.tool != "maestro").all(|x| x.version.as_deref() == Some("presto 0.1.0 (agent 00aa)")));
    assert_eq!(r.meta["Where each tool ran"], "presto and maestro natively on the runner");
    // The native Windows build and the Linux build run in WSL beside it, under the old name too.
    let r: Results = serde_json::from_str(&results_named("virtuoso").replace("virtuoso-base", "virtuoso-windows")).unwrap();
    assert!(r.runs.iter().any(|x| x.tool == "presto-windows"));
    let r: Results = serde_json::from_str(&results_named("virtuoso").replace("virtuoso-base", "virtuoso-wsl")).unwrap();
    assert!(r.statics.contains_key("presto-wsl"));
}

#[test]
fn results_recorded_as_virtuoso_win_the_medals_presto_would() {
    use presto_bench::fields::{field_metrics, Field};
    use presto_bench::medals::medal_table;
    let table = |json: String| {
        let field = Field::new("Android (Linux runner)", serde_json::from_str(&json).unwrap());
        medal_table(&field_metrics(std::slice::from_ref(&field)), &field.results.tools)
    };
    let old = table(results_named("virtuoso"));
    assert_eq!(old, table(results_named("presto")));
    assert_eq!(old[0].tool, "presto");
}

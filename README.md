# virtuoso

[![CI](https://github.com/marksmayo/virtuoso/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/marksmayo/virtuoso/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-2021-orange.svg?logo=rust)](https://www.rust-lang.org)
[![Platforms](https://img.shields.io/badge/platforms-Android%20%7C%20iOS%20%7C%20Web-lightgrey.svg)](#benchmark)
[![Maestro compatible](https://img.shields.io/badge/flows-Maestro%20compatible-6f42c1.svg)](https://github.com/mobile-dev-inc/maestro)
[![CodSpeed](https://img.shields.io/endpoint?url=https://codspeed.io/badge.json)](https://app.codspeed.io/marksmayo/virtuoso?utm_source=badge)

A 2.2 MB, Maestro-compatible end-to-end test runner for Android, iOS, and Chrome, written in Rust.
One binary with its device agents built in—waiting for the app to settle instead of sleeping on the
clock, and reading the accessibility/DOM tree without screenshots.

### At a glance (Android on Linux CI, median of 5 runs)

| Metric | Maestro (JVM) | maestro-runner (Go) | speedrun | **virtuoso (Rust)** |
|---|---:|---:|---:|---:|
| **Install size** | 361.5 MB | 49.5 MB | 3.7 MB | **2.2 MB** |
| **One-command flow (connect + run)** | 13.54 s | 3.47 s | 1.32 s | **0.47 s** |
| **Core suite (sum of medians)** | 198.01 s | 100.00 s | 43.10 s | **38.80 s** |
| **Peak host memory** | 654.6 MB | 26.9 MB | 5.8 MB | **4.6 MB** |
| **App flows passed** | 60% | 40% | 95% | **100%** |

*(Full methodology, Windows/macOS runners, and 186 individual scenario metrics in [Benchmark](#benchmark).)*

```yaml
appId: com.example.app
---
- launchApp
- tapOn: "Sign in"
- inputText: "user@example.com"
- tapOn: "Continue"
- assertVisible: "Welcome"
```

```sh
virtuoso test flows/                                   # a folder, as `maestro test` takes it
virtuoso test login.yaml -e PASSWORD=secret --format junit --output report.xml
virtuoso --device emulator-5554,emulator-5556 test flows/ --shard-split 2
virtuoso lint flows/                                   # check flows without a device
virtuoso hierarchy                                     # what is on screen now
virtuoso test flows/ --app-file app.apk --video --format allure
virtuoso test flows/ --continuous                      # run again on every change
virtuoso --auto-start-emulator test flows/             # boot an AVD when nothing is connected
virtuoso --platform web test web-flows/                # a headless Chrome (url: in the flow)
virtuoso --platform web --emulate pixel-7 test web-flows/  # the same, as a phone (size, touch, UA)
virtuoso --platform web --device firefox --emulate pixel-7 test web-flows/  # Firefox as the phone
virtuoso --platform web --device android test web-flows/  # Chrome on an Android device, over adb
virtuoso session start --app com.example.app           # drive an app a command at a time:
virtuoso do launchApp 'tapOn: Sign in' && virtuoso look  #   run commands, read the screen
virtuoso session save flows/sign-in.yaml               #   the commands that passed, as a flow
virtuoso doctor | virtuoso latency | virtuoso skills       # toolchain check, agent round trips, AI skill
```

## What it supports

The Maestro flow format: every command a Maestro Android flow uses (taps, text, swipes,
scrolling, assertions, app control, links, keys, clipboard, screenshots and visual assertions,
recordings, location and travel, orientation, permissions, media, airplane and dark mode,
`runFlow` (with maestro-runner's `else`), `repeat`, `retry`, scripts) plus maestro-runner's
`wait`, `runShell`, `dragAndDrop`, `openNotifications`, `acceptAlert` and `dismissAlert`; every
selector (text and id regexes with the full syntax, index, states, relative positions,
hierarchy, size, traits), `${...}` JavaScript expressions on QuickJS with `http` (multipart
forms too), `faker` and `require()`, `config.yaml` with globs, tags and execution order, hooks,
JUnit / HTML / JSON / Allure reports, videos, variable values masked in reports, sharding across
devices, and a restart of the device agent if it dies mid-run. `bench/features.json` lists every feature, against maestro-runner and
speedrun, with the reason behind each partial or missing one.

Android devices and emulators, iOS simulators (`--platform ios`, on a Mac with Xcode; not real
iPhones yet), and web pages in Chrome (`--platform web`, headless unless `--headed`). Runs on Windows (natively), Linux and macOS. On iOS, what a simulator does not
have is not supported, as in Maestro: airplane mode, the Back key, the volume keys; the camera and
notification permissions are the app's to ask for (simctl cannot set them).

On the web a flow names its page with `url:` where a phone flow has `appId:`, and selectors match
as in Maestro's web mode: `id` is the element's `id`, else its `data-testid`; text is the
element's own text (text inside an inline tag is that tag's), a field's value or its placeholder.
`launchApp` opens the page in a fresh tab (`clearState` first forgets the site's cookies and
storage), a swipe is the mouse wheel, `dragAndDrop` a mouse drag (HTML5 drag and drop too), and
the browser's dialogs, the tabs a page opens, frames (from another origin too) and open shadow
roots are on the screen like the rest. `setLocation`, `setPermissions`, dark mode, airplane mode
(offline), `setOrientation` (the viewport turned) and screenshots work; a recording needs ffmpeg
on the PATH. `--device` is `chrome`, a browser's path, or `ws://...` to drive one already
running. What a page has no use for (the volume keys, notifications, media) is not supported.

## How it works

- `agent/android` — a small Java agent (no Gradle: `javac` + `d8`, built by `build.rs` and
  embedded in the binary). It runs as the shell user through `app_process`, reads every
  window's accessibility tree through a hidden `UiAutomation`, injects input straight into the
  input manager, runs device commands without an adb round trip, and tells when the UI has
  settled (accessibility events going quiet, a main-thread idle probe, and a stable-tree
  check for screens that never stop animating). It speaks length-prefixed JSON over one TCP
  connection through `adb forward`, after a per-run token.
- `agent/ios` — the iOS agent: an XCUITest bundle (Swift) that the binary carries as source and
  builds for the simulator on first use. It serves the same protocol as the Android agent on
  the simulator's (shared) network, sends the screen in the same node format, and answers taps,
  drags, keys and text through XCUITest; the host does the rest with `xcrun simctl` (links,
  location, permissions, media, dark mode, video, clipboard, keychain).
- The web has no agent: virtuoso drives Chrome over its DevTools Protocol, on a WebSocket client
  of its own (`websocket`, `chrome`). The screen is one script run in the page (`web_screen.js`);
  a settle waits on a second, installed before each page's own scripts (`web_tracker.js`), that
  knows the last DOM change, the requests in flight, the short timers and the animations running.
- `crates/virtuoso` — the host: flow parser (`flow`), selector matching (`select`), the runner
  (`runner`, against a `Device` trait), the Android device (`android`, `android_device`), the
  iOS simulator (`ios`), the web (`web`),
  JavaScript (`js`), suites (`workspace`), reports (`report`) and the CLI (`main`).
- `crates/virtuoso-bench` — the benchmark harness and the HTML medal report.

## Building

You need Rust, a JDK (17+) and the Android SDK (`ANDROID_HOME`, with a platform and
build-tools). Then:

```sh
cargo build --release          # target/release/virtuoso, agent included
```

Without a JDK or SDK the binary builds with no agent and refuses Android devices.
`VIRTUOSO_AGENT_JAR=<path>` embeds an agent built elsewhere (cross builds).

For iOS, nothing more at build time: on a Mac with Xcode, the first `--platform ios` run
builds the iOS agent for the simulator (about a minute) into `~/Library/Caches/virtuoso` and
keeps it until the agent changes. `VIRTUOSO_IOS_AGENT=<path>` uses one built elsewhere (its
`.xctestrun`). The agent's Xcode project is generated from `agent/ios/project.yml` with
XcodeGen and committed; CI checks the two match.

## Tests

Every feature was built test first (red, then green). Most tests need no device: the runner
runs against a scripted `FakeDevice` (`crates/virtuoso/src/testing.rs`), the parser and
selectors against literals. Tests that need a real device or emulator pass trivially unless
`VIRTUOSO_DEVICE` names one:

```sh
cargo test --workspace                                            # no device needed
VIRTUOSO_DEVICE=emulator-5554 cargo test -p virtuoso -- --test-threads=1   # also on a device
```

The iOS tests need a booted simulator with the fixture app (`agent/ios/Fixture`) installed:
`VIRTUOSO_IOS_DEVICE=<udid> cargo test -p virtuoso --test device_ios --test ios_flows --
--test-threads=1`. GitHub Actions runs them on a macOS runner for every push
(`.github/workflows/ios.yml`): it boots a simulator, builds the fixture app, and lets virtuoso
build its agent as it would on any Mac.

`VIRTUOSO_DEBUG=1` traces every agent call with its time.

The host-side hot paths (flow parsing, screen replies, selectors, `${...}` expansion, PNG
decode/compare) have micro-benchmarks in `crates/virtuoso-benches/benches/core.rs`, tracked on every
push and pull request by [CodSpeed](https://app.codspeed.io/marksmayo/virtuoso)
(`.github/workflows/codspeed.yml`):

```sh
cargo bench -p virtuoso --bench core
```

## Benchmark

`virtuoso-bench` runs the same flows with each tool — virtuoso, maestro-runner, speedrun,
Maestro, Appium, Tester Army's e2e and Software Mansion's Argent — resets the device before
every run, and writes a results file; `virtuoso-bench report` turns it into a self-contained
HTML page with the medal tables. Three sets of flows: `bench/flows` against Android's Settings
app, speedrun's own benchmark app, and Tester Army's mobile benchmark app (`bench/tam-flows`).
See [docs/benchmark.md](docs/benchmark.md) for the metrics and how to run it.

```sh
cargo build --release -p virtuoso -p virtuoso-bench
target/release/virtuoso-bench run --iterations 5 --out bench/results/results.json
target/release/virtuoso-bench report bench/results/results.json --out report/index.html
```

The results below (between the `benchmark` markers) come from GitHub Actions runs, one field per
platform and host, every tool measured together on the same device: `virtuoso-bench readme
--field <name>=<results.json>... --charts docs/bench` writes them and their charts. A metric is
a medal event of its own in each field, so a tool that wins on one platform and loses on another
shows it.

### Latest results

<!-- benchmark:start -->
Each of the 185 performance events and 55 features is a medal event. A performance metric is an event of its own on each platform and host (Android (Linux runner), Android (Windows runner), iOS (macOS runner)), so a tool that wins on one and not another shows it. Written by `virtuoso-bench readme`, from GitHub Actions runs.

**Overall**

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 214 | 8 | 2 | 224 |
| [maestro-runner](https://github.com/devicelab-dev/maestro-runner) | 37 | 31 | 51 | 119 |
| [speedrun](https://github.com/hubastard/speedrun) | 36 | 82 | 8 | 126 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 26 | 5 | 9 | 40 |
| [argent](https://github.com/software-mansion/argent) | 8 | 29 | 38 | 75 |
| [e2e](https://github.com/tester-army/e2e) | 6 | 8 | 42 | 56 |
| [appium](https://github.com/appium/appium) | 4 | 4 | 17 | 25 |

**Performance**

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 169 | 8 | 2 | 179 |
| [speedrun](https://github.com/hubastard/speedrun) | 14 | 81 | 6 | 101 |
| [argent](https://github.com/software-mansion/argent) | 8 | 29 | 38 | 75 |
| [e2e](https://github.com/tester-army/e2e) | 6 | 8 | 42 | 56 |
| [appium](https://github.com/appium/appium) | 4 | 4 | 17 | 25 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 3 | 2 | 5 | 10 |
| [maestro-runner](https://github.com/devicelab-dev/maestro-runner) | 2 | 30 | 48 | 80 |

### Android (Linux runner)

![Android (Linux runner)](docs/bench/android-linux-runner.svg)

emulator-5554: sdk_gphone64_x86_64 Android 16 (API 36), x86_64 emulator, software GPU (SwiftShader); GitHub ubuntu-latest runner (4 vCPU, 16 GB), Android emulator on KVM.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 59 | 1 | 0 | 60 |
| [speedrun](https://github.com/hubastard/speedrun) | 7 | 49 | 1 | 57 |
| [e2e](https://github.com/tester-army/e2e) | 4 | 1 | 23 | 28 |
| [argent](https://github.com/software-mansion/argent) | 3 | 1 | 10 | 14 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 2 | 1 | 0 | 3 |
| [maestro-runner](https://github.com/devicelab-dev/maestro-runner) | 1 | 1 | 17 | 19 |
| [appium](https://github.com/appium/appium) | 1 | 0 | 7 | 8 |

![Android (Linux runner): every scenario](docs/bench/android-linux-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | maestro-runner | speedrun | virtuoso | maestro | appium | e2e | argent |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | 49.5 MB | 3.7 MB | **2.6 MB** | 396.3 MB | 147.7 MB | 42.8 MB | 244.4 MB |
| CLI start (--version) | 6 ms | 2 ms | **1 ms** | 1758 ms | 535 ms | 33 ms | 37 ms |
| Invalid flow reported | 13 ms | 2 ms | **1 ms** | 3437 ms | — | — | 1254 ms |
| One-command flow (connect + run) | 2.83 s | 1.21 s | **0.36 s** | 16.43 s | 12.38 s | 9.07 s | 2.27 s |
| App launch | 6.79 s | 2.42 s | **1.98 s** | 20.14 s | 11.06 s | 13.27 s | 6.51 s |
| Navigation | 19.43 s | 6.39 s | **6.14 s** | 40.80 s | 25.06 s | 27.78 s | 23.09 s |
| Scroll to element | 18.27 s | 4.59 s | **4.18 s** | 31.97 s | 29.29 s | 20.63 s | 16.99 s |
| Text input | 13.85 s | 8.20 s | **6.50 s** | 48.59 s | 35.87 s | 21.33 s | 18.95 s |
| Assertion burst | 8.86 s | 2.81 s | **1.97 s** | 22.38 s | 12.32 s | 13.92 s | 8.10 s |
| Repeated taps | 26.56 s | **9.03 s** | **9.14 s** | 53.31 s | 33.55 s | 36.83 s | 32.20 s |
| Whole suite (sum of medians) | 93.75 s | 33.45 s | **29.89 s** | 217.18 s | 147.15 s | 133.76 s | 105.84 s |
| Peak host memory | 26.7 MB | 5.5 MB | **2.1 MB** | 661.8 MB | 177.8 MB | 155.1 MB | 132.5 MB |
| Host CPU time, whole suite | 2.37 s | 1.23 s | **0.04 s** | 161.14 s | 16.72 s | 25.94 s | 11.06 s |
| Peak device agent memory | 131.7 MB | 148.0 MB | 132.7 MB | 158.6 MB | 284.5 MB | — | **89.1 MB** |
| Runs passed | **100%** | **100%** | **100%** | **100%** | **100%** | **100%** | **100%** |
| Run-to-run variation | 7.2% (SD 1067 ms) | 4.0% (SD 218 ms) | 4.2% (SD 211 ms) | 3.0% (SD 1040 ms) | 3.4% (SD 882 ms) | **2.7%** (SD 544 ms) | 3.5% (SD 573 ms) |
| app/animations | 146.36 s | 68.00 s | **30.04 s** | 756.80 s | 68.93 s | 65.68 s | 177.42 s |
| app/appearance | 40.17 s | 9.37 s | **8.00 s** | 158.79 s | 45.97 s | 30.01 s | 46.74 s |
| app/cart | 64.63 s | 19.84 s | **15.38 s** | — | 60.23 s | 45.70 s | — |
| app/chat | 38.57 s | 21.51 s | **19.31 s** | 206.59 s | 50.37 s | 36.83 s | 62.73 s |
| app/deep_links | 40.01 s | 26.22 s | 23.97 s | 98.44 s | 20.42 s | **17.88 s** | **17.84 s** |
| app/device | — | 34.54 s | **30.70 s** | 320.38 s | 99.80 s | — | — |
| app/drag | — | 20.73 s | **16.57 s** | — | 100.81 s | 67.02 s | 129.23 s |
| app/feed | — | 32.87 s | **19.58 s** | — | 190.74 s | 82.10 s | 248.63 s |
| app/gestures | 27.22 s | 8.71 s | **7.51 s** | 105.32 s | 28.05 s | 23.02 s | 35.95 s |
| app/inputs | — | — | **25.60 s** | — | — | — | — |
| app/native | — | **15.69 s** | **15.44 s** | — | — | — | — |
| app/onboarding | — | 8.80 s | **7.17 s** | — | 37.46 s | 44.07 s | 75.64 s |
| app/popups | — | 32.34 s | **29.85 s** | 177.99 s | 76.59 s | 57.61 s | 65.35 s |
| app/profile | 95.07 s | 34.59 s | **32.34 s** | 401.98 s | 138.39 s | 67.56 s | 151.82 s |
| app/remember_me | — | 14.01 s | **13.19 s** | 175.62 s | 77.40 s | 33.09 s | 71.73 s |
| app/scripting | — | 13.86 s | **12.18 s** | 147.00 s | 30.00 s | 22.20 s | 35.93 s |
| app/selectors | — | 23.48 s | **16.31 s** | 177.57 s | 45.35 s | 31.90 s | 49.11 s |
| app/shop_checkout | — | 66.03 s | **61.92 s** | — | 166.91 s | — | — |
| app/sign_in | 47.65 s | 12.34 s | **11.02 s** | 245.50 s | 63.81 s | 35.59 s | 81.89 s |
| app/timing | 42.43 s | 14.99 s | **13.76 s** | 175.00 s | 48.96 s | 33.91 s | 64.29 s |
| app/Whole app suite (sum) | — | — | **409.82 s** | — | — | — | — |
| app/App flows passed | 44% | 95% | **100%** | 64% | 83% | 82% | 74% |
| tam/async_states | 25.80 s | 17.47 s | **16.33 s** | 38.77 s | 20.87 s | 21.65 s | 17.75 s |
| tam/bottom_tabs | 8.84 s | 3.19 s | **2.74 s** | 23.88 s | 13.77 s | 12.45 s | 9.10 s |
| tam/broken_accessibility | 9.82 s | 3.55 s | **3.21 s** | 25.50 s | 14.22 s | 12.52 s | 12.72 s |
| tam/choice_controls | 16.97 s | 4.69 s | **4.14 s** | 34.67 s | 17.05 s | 15.78 s | 13.26 s |
| tam/control_inventory | 19.20 s | 12.99 s | **11.63 s** | 64.93 s | — | 21.78 s | 26.89 s |
| tam/debounced_search | 9.81 s | **4.44 s** | **4.49 s** | 27.06 s | 13.80 s | 11.73 s | 12.94 s |
| tam/error_recovery | 15.26 s | 6.19 s | **5.48 s** | 29.00 s | 16.47 s | 16.03 s | 13.50 s |
| tam/flattened_login | 10.69 s | 5.50 s | **5.27 s** | 33.49 s | 16.86 s | 12.99 s | 17.17 s |
| tam/flattened_registration_form | 16.88 s | 8.57 s | **8.39 s** | 45.05 s | 21.27 s | 15.87 s | 23.69 s |
| tam/gestures | 11.19 s | 5.39 s | **4.51 s** | 31.14 s | 15.81 s | 16.03 s | — |
| tam/huge_virtualized_list | — | 17.49 s | **11.63 s** | 191.40 s | 153.85 s | 74.81 s | 135.24 s |
| tam/infinite_scroll_list | — | 9.79 s | **8.14 s** | 66.85 s | 49.70 s | 29.85 s | 40.51 s |
| tam/login_form | 10.76 s | **5.05 s** | **5.09 s** | 34.47 s | 16.85 s | 12.24 s | 16.75 s |
| tam/modal_flow | 12.37 s | 4.76 s | **4.29 s** | 30.72 s | 15.83 s | 17.04 s | — |
| tam/permission_prompt | 14.63 s | **9.51 s** | **9.61 s** | 25.51 s | 11.76 s | 11.43 s | — |
| tam/photo_picker | 11.77 s | 5.13 s | **4.81 s** | 25.67 s | 15.60 s | 15.59 s | 12.29 s |
| tam/product_catalog | 11.81 s | 3.94 s | **3.40 s** | 32.27 s | 15.94 s | 16.00 s | 11.20 s |
| tam/sequential_onboarding | 23.00 s | 10.16 s | **8.52 s** | 57.73 s | 33.77 s | 17.60 s | 28.00 s |
| tam/sticky_chrome_target | 18.45 s | 4.62 s | **3.42 s** | 35.58 s | 19.95 s | 17.87 s | 14.76 s |
| tam/text_input_variations | 16.74 s | 8.03 s | **7.39 s** | 44.79 s | 20.11 s | 15.09 s | 21.36 s |
| tam/vision_only | 10.57 s | 3.55 s | **3.17 s** | 25.96 s | 13.90 s | 14.03 s | 9.01 s |
| tam/webview_accessibility | 17.99 s | 5.97 s | **5.63 s** | 32.72 s | 19.33 s | 14.39 s | 14.78 s |
| tam/Whole app suite (sum) | — | 159.99 s | **141.29 s** | 957.18 s | — | 412.77 s | — |
| tam/App flows passed | 92% | **100%** | **100%** | **98%** | 93% | **100%** | 86% |

</details>

### Android (Windows runner)

![Android (Windows runner)](docs/bench/android-windows-runner.svg)

emulator-5554: sdk_gphone64_x86_64 Android 16 (API 36), x86_64 emulator, software GPU (SwiftShader); GitHub windows-latest runner (4 vCPU, 16 GB), Android emulator on WHPX.

Not measured: speedrun, which runs on Linux and macOS only, so here in WSL: under WSL 1 it finds no flows, and WSL 2 cannot reach the emulator's adb-forwarded ports on GitHub's Windows runners (mirrored networking is unsupported there).

virtuoso here is its native Windows build, as every other tool here runs natively; its Linux build, run in WSL, is not scored.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 59 | 2 | 1 | 62 |
| [argent](https://github.com/software-mansion/argent) | 3 | 24 | 15 | 42 |
| [maestro-runner](https://github.com/devicelab-dev/maestro-runner) | 1 | 24 | 17 | 42 |
| [e2e](https://github.com/tester-army/e2e) | 1 | 5 | 9 | 15 |
| [appium](https://github.com/appium/appium) | 1 | 4 | 6 | 11 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 1 | 1 | 3 | 5 |

![Android (Windows runner): every scenario](docs/bench/android-windows-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | maestro-runner | virtuoso | maestro | appium | e2e | argent |
|---|---:|---:|---:|---:|---:|---:|
| Install size | 59.0 MB | **2.6 MB** | 396.3 MB | 129.8 MB | 41.5 MB | 239.3 MB |
| CLI start (--version) | 13 ms | **5 ms** | 1892 ms | 681 ms | 50 ms | 55 ms |
| Invalid flow reported | 45 ms | **7 ms** | 2363 ms | — | — | 256 ms |
| One-command flow (connect + run) | 5.19 s | **0.98 s** | 18.97 s | 20.48 s | 15.96 s | 3.18 s |
| App launch | 13.86 s | **3.88 s** | 28.65 s | 20.26 s | 23.00 s | 12.35 s |
| Navigation | 44.90 s | **19.44 s** | 66.53 s | 50.47 s | 57.72 s | 40.68 s |
| Scroll to element | 34.20 s | **11.30 s** | 47.57 s | 45.97 s | 41.97 s | 26.28 s |
| Text input | 28.88 s | **15.23 s** | 80.22 s | 62.19 s | 50.19 s | 30.68 s |
| Assertion burst | 17.00 s | **5.40 s** | 30.65 s | 21.57 s | 30.26 s | 15.24 s |
| Repeated taps | 53.01 s | **27.85 s** | 81.14 s | 62.15 s | 74.12 s | 52.20 s |
| Whole suite (sum of medians) | 191.86 s | **83.11 s** | 334.76 s | 262.62 s | 277.27 s | 177.44 s |
| Peak host memory | 30.1 MB | **6.0 MB** | 606.1 MB | 145.8 MB | 35.6 MB | 71.2 MB |
| Host CPU time, whole suite | 11.27 s | **0.06 s** | 158.45 s | 26.80 s | 67.73 s | 2.09 s |
| Peak device agent memory | 132.5 MB | 134.3 MB | 163.4 MB | 301.1 MB | — | **94.6 MB** |
| Runs passed | **100%** | **100%** | **100%** | **100%** | 97% | **100%** |
| Run-to-run variation | 5.2% (SD 1637 ms) | 7.1% (SD 1018 ms) | 7.4% (SD 5947 ms) | 7.4% (SD 3998 ms) | **3.2%** (SD 1504 ms) | 9.2% (SD 2680 ms) |
| app/animations | 234.20 s | **60.70 s** | — | 163.12 s | 200.73 s | 219.84 s |
| app/appearance | 88.70 s | **38.51 s** | 375.01 s | 135.61 s | 99.72 s | — |
| app/cart | — | **44.95 s** | — | — | — | — |
| app/chat | 66.30 s | **32.33 s** | 329.07 s | 93.86 s | — | 71.07 s |
| app/deep_links | 53.85 s | 29.20 s | 164.60 s | 47.85 s | 50.79 s | **28.08 s** |
| app/device | — | **64.71 s** | 670.26 s | 187.30 s | — | — |
| app/drag | — | **64.39 s** | — | 266.09 s | 217.30 s | 259.35 s |
| app/feed | — | **33.64 s** | — | — | 190.08 s | 278.79 s |
| app/gestures | 51.42 s | **14.34 s** | 228.73 s | 73.10 s | 63.96 s | — |
| app/inputs | — | **120.61 s** | — | — | — | — |
| app/native | — | **36.22 s** | — | — | — | — |
| app/onboarding | — | **15.91 s** | — | 74.02 s | — | 88.80 s |
| app/popups | — | **35.76 s** | 265.36 s | 102.62 s | 91.32 s | 68.54 s |
| app/profile | 127.42 s | **46.91 s** | 459.46 s | 201.45 s | 127.12 s | 149.67 s |
| app/remember_me | — | **41.26 s** | 443.03 s | — | 104.36 s | 127.63 s |
| app/scripting | — | **18.42 s** | 248.45 s | 69.16 s | 57.68 s | 45.23 s |
| app/selectors | — | **31.69 s** | 354.53 s | — | 113.23 s | 79.08 s |
| app/shop_checkout | — | **135.85 s** | — | — | — | — |
| app/sign_in | 106.59 s | **29.20 s** | 402.26 s | 148.72 s | — | 118.05 s |
| app/timing | 67.81 s | **23.83 s** | 294.23 s | 92.59 s | — | 75.78 s |
| app/Whole app suite (sum) | — | **918.43 s** | — | — | — | — |
| app/App flows passed | 39% | **98%** | 58% | 67% | 53% | 61% |
| tam/async_states | 33.39 s | **20.25 s** | 53.77 s | 34.87 s | — | 24.59 s |
| tam/bottom_tabs | 26.24 s | **9.70 s** | 50.73 s | 32.48 s | 40.02 s | 19.58 s |
| tam/broken_accessibility | 29.32 s | **12.29 s** | 57.91 s | 35.68 s | 40.28 s | 29.89 s |
| tam/choice_controls | 32.98 s | **12.25 s** | 63.28 s | 38.20 s | 47.78 s | 25.49 s |
| tam/control_inventory | 29.34 s | **16.77 s** | 79.61 s | 35.47 s | 42.80 s | 31.85 s |
| tam/debounced_search | 32.73 s | **15.74 s** | 70.54 s | — | 45.00 s | 33.35 s |
| tam/error_recovery | 29.93 s | **13.89 s** | 56.16 s | 36.93 s | 43.26 s | 25.00 s |
| tam/flattened_login | 19.45 s | **10.58 s** | 49.87 s | 29.45 s | 27.23 s | 24.46 s |
| tam/flattened_registration_form | 22.45 s | **13.95 s** | 57.11 s | 32.22 s | 30.65 s | 34.05 s |
| tam/gestures | 20.88 s | **8.49 s** | 43.41 s | 28.23 s | 35.03 s | — |
| tam/huge_virtualized_list | — | **23.34 s** | 217.17 s | 277.69 s | — | 148.54 s |
| tam/infinite_scroll_list | — | **13.49 s** | 76.57 s | 79.05 s | — | 45.37 s |
| tam/login_form | 20.45 s | **11.30 s** | 54.26 s | 31.84 s | 28.61 s | 26.95 s |
| tam/modal_flow | 27.27 s | **10.82 s** | 54.30 s | 33.33 s | 40.09 s | — |
| tam/permission_prompt | 33.97 s | **16.71 s** | 63.33 s | 39.78 s | 47.01 s | — |
| tam/photo_picker | 35.65 s | **17.18 s** | 59.73 s | 41.06 s | 45.20 s | 27.89 s |
| tam/product_catalog | 30.30 s | **10.69 s** | 57.24 s | 35.98 s | 44.05 s | 23.14 s |
| tam/sequential_onboarding | 47.76 s | **26.94 s** | 103.78 s | — | 60.54 s | 49.32 s |
| tam/sticky_chrome_target | 24.52 s | **9.00 s** | — | 35.41 s | — | 21.17 s |
| tam/text_input_variations | 37.14 s | **21.33 s** | 87.31 s | 47.25 s | 50.19 s | 44.28 s |
| tam/vision_only | 25.69 s | **10.61 s** | 51.29 s | 32.65 s | 39.81 s | 19.41 s |
| tam/webview_accessibility | 49.18 s | **20.76 s** | 72.50 s | 47.53 s | 51.03 s | 34.73 s |
| tam/Whole app suite (sum) | — | **326.08 s** | — | — | — | — |
| tam/App flows passed | 89% | **100%** | 96% | 90% | 78% | 85% |

</details>

### iOS (macOS runner)

![iOS (macOS runner)](docs/bench/ios-macos-runner.svg)

bench (iOS 26.2 simulator); GitHub macos-26 runner (Apple Silicon, 3 vCPU, 7 GB).

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 51 | 5 | 1 | 57 |
| [speedrun](https://github.com/hubastard/speedrun) | 7 | 32 | 5 | 44 |
| [argent](https://github.com/software-mansion/argent) | 2 | 4 | 13 | 19 |
| [appium](https://github.com/appium/appium) | 2 | 0 | 4 | 6 |
| [e2e](https://github.com/tester-army/e2e) | 1 | 2 | 10 | 13 |
| [maestro-runner](https://github.com/devicelab-dev/maestro-runner) | 0 | 5 | 14 | 19 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 0 | 0 | 2 | 2 |

![iOS (macOS runner): every scenario](docs/bench/ios-macos-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | maestro-runner | speedrun | virtuoso | maestro | appium | e2e | argent |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | 48.7 MB | 4.9 MB | **2.5 MB** | 396.3 MB | 122.1 MB | 41.7 MB | 239.6 MB |
| CLI start (--version) | 32 ms | **7 ms** | 9 ms | 4429 ms | 527 ms | 47 ms | 43 ms |
| Invalid flow reported | 44 ms | 7 ms | **5 ms** | 3438 ms | — | — | 258 ms |
| One-command flow (connect + run) | 9.16 s | 1.82 s | **1.07 s** | 48.99 s | 268.33 s | 16.08 s | 1.44 s |
| App launch | 16.56 s | 7.89 s | **6.21 s** | 47.49 s | 338.43 s | 31.47 s | 11.05 s |
| Navigation | 26.70 s | **17.03 s** | 20.51 s | 90.97 s | 328.86 s | 44.93 s | — |
| Scroll to element | 26.02 s | **17.38 s** | **17.67 s** | 102.10 s | 277.36 s | 30.92 s | 23.55 s |
| Text input | 25.06 s | — | **17.33 s** | — | 315.86 s | 48.59 s | 37.85 s |
| Assertion burst | 17.33 s | 8.20 s | **5.48 s** | 66.66 s | 285.97 s | 30.21 s | 10.19 s |
| Repeated taps | 34.02 s | **22.87 s** | 28.13 s | 104.30 s | 315.72 s | 47.77 s | 48.50 s |
| Whole suite (sum of medians) | 145.69 s | — | **95.33 s** | — | 1862.20 s | 233.90 s | — |
| Peak host memory | 30.0 MB | **20.9 MB** | **20.9 MB** | 223.5 MB | 195.9 MB | 138.2 MB | 87.4 MB |
| Host CPU time, whole suite | 23.40 s | 5.39 s | **1.47 s** | 151.92 s | 78.69 s | 15.83 s | 2.61 s |
| Runs passed | 97% | 83% | **100%** | 83% | **100%** | **100%** | 77% |
| Run-to-run variation | 16.4% (SD 4111 ms) | 18.4% (SD 3737 ms) | 7.1% (SD 902 ms) | 17.8% (SD 13251 ms) | **5.8%** (SD 17653 ms) | 15.5% (SD 5677 ms) | 14.5% (SD 3657 ms) |
| app/animations | — | 68.43 s | **48.43 s** | 508.76 s | 383.21 s | 141.16 s | 113.93 s |
| app/appearance | — | 19.83 s | **17.14 s** | 174.92 s | 365.06 s | 147.12 s | — |
| app/cart | — | 30.84 s | **28.28 s** | — | 378.43 s | 61.34 s | 34.33 s |
| app/chat | — | 31.81 s | **26.45 s** | — | 390.66 s | 70.69 s | — |
| app/deep_links | 47.39 s | 30.80 s | 31.44 s | 138.11 s | 285.21 s | 27.25 s | **15.03 s** |
| app/device | — | 57.60 s | **42.48 s** | 209.99 s | — | — | — |
| app/drag | — | 55.20 s | **42.40 s** | — | 430.64 s | — | — |
| app/feed | — | 98.27 s | **80.31 s** | — | 308.40 s | — | — |
| app/gestures | 32.73 s | 16.73 s | **14.30 s** | 106.85 s | 271.79 s | 36.55 s | — |
| app/inputs | — | — | **67.09 s** | — | — | — | — |
| app/native | — | 33.95 s | **30.84 s** | — | 402.81 s | — | — |
| app/onboarding | — | 20.91 s | **16.85 s** | — | — | 72.79 s | 44.92 s |
| app/popups | — | 37.63 s | **33.76 s** | 124.85 s | 350.56 s | 63.13 s | — |
| app/profile | — | **45.17 s** | 48.89 s | — | — | 115.14 s | — |
| app/remember_me | 60.23 s | 44.91 s | **34.11 s** | 188.47 s | — | — | — |
| app/scripting | 37.45 s | 24.83 s | **18.75 s** | 114.13 s | 389.27 s | 39.45 s | — |
| app/selectors | — | 40.18 s | **32.05 s** | — | — | — | — |
| app/shop_checkout | — | 92.52 s | **83.15 s** | — | — | 193.93 s | — |
| app/sign_in | 40.59 s | 28.08 s | **24.17 s** | 156.06 s | 430.50 s | — | — |
| app/timing | 38.62 s | 23.64 s | **19.88 s** | — | 356.73 s | 65.81 s | — |
| app/Whole app suite (sum) | — | — | **740.76 s** | — | — | — | — |
| app/App flows passed | 31% | 94% | **100%** | 44% | 59% | 57% | 28% |
| tam/async_states | 34.75 s | 19.21 s | 20.62 s | 78.46 s | — | 25.11 s | **16.37 s** |
| tam/bottom_tabs | 20.50 s | 6.83 s | **6.31 s** | 56.96 s | 244.62 s | 28.59 s | 11.26 s |
| tam/broken_accessibility | — | — | — | — | — | — | — |
| tam/choice_controls | 35.67 s | 12.65 s | **11.53 s** | 98.38 s | 314.82 s | 24.11 s | 12.34 s |
| tam/control_inventory | — | — | **18.99 s** | — | — | — | — |
| tam/debounced_search | 32.81 s | — | **13.18 s** | 102.27 s | — | 23.16 s | — |
| tam/error_recovery | 27.34 s | 12.54 s | **11.55 s** | 74.79 s | 276.43 s | 22.19 s | 13.59 s |
| tam/flattened_login | — | — | **11.07 s** | — | — | — | — |
| tam/flattened_registration_form | — | — | **21.04 s** | — | — | — | — |
| tam/gestures | — | 10.71 s | **10.11 s** | — | 309.69 s | 45.87 s | — |
| tam/huge_virtualized_list | 173.70 s | 64.11 s | **49.18 s** | 308.04 s | 527.05 s | 183.93 s | 102.87 s |
| tam/infinite_scroll_list | 54.20 s | 17.46 s | **16.09 s** | 150.11 s | 318.91 s | 51.84 s | 27.89 s |
| tam/login_form | 43.19 s | — | **12.92 s** | — | — | — | — |
| tam/modal_flow | 23.61 s | **8.89 s** | **8.78 s** | 53.81 s | 276.26 s | 25.90 s | — |
| tam/permission_prompt | — | 14.70 s | **13.81 s** | 68.61 s | — | — | — |
| tam/photo_picker | 30.51 s | 20.95 s | **13.12 s** | 93.68 s | — | 33.99 s | — |
| tam/product_catalog | 22.51 s | 9.42 s | **6.68 s** | 40.38 s | 248.22 s | 23.67 s | 9.04 s |
| tam/sequential_onboarding | 39.76 s | 25.12 s | **20.20 s** | — | — | 69.30 s | — |
| tam/sticky_chrome_target | 31.02 s | 10.96 s | **9.83 s** | 102.12 s | 368.57 s | 34.16 s | 15.38 s |
| tam/text_input_variations | 33.41 s | — | **13.01 s** | — | 385.18 s | 58.13 s | — |
| tam/vision_only | — | — | **27.46 s** | — | — | — | — |
| tam/webview_accessibility | — | — | — | — | — | — | — |
| tam/Whole app suite (sum) | — | — | — | — | — | — | — |
| tam/App flows passed | 64% | 60% | **91%** | 52% | 45% | 62% | 38% |

</details>
<!-- benchmark:end -->

## Web benchmark

virtuoso also drives web pages (`--platform web`: Chrome, headless), and has a benchmark of its
own there: Tester Army's web benchmark app (`tester-army/e2e`, `apps/web-benchmark`, served from
the same pinned commit as the mobile one), 34 flows in `bench/web-flows` in Maestro's syntax
(eight of its scenarios left out, each with its reason in `bench/web-flows/README.md`: a canvas,
hover, a file download and the like have no Maestro command). The field is virtuoso and Maestro,
which run the flows as written, against Playwright, Puppeteer, Selenium, Cypress and Tester
Army's e2e, each running its own port of every flow (`bench/web/<tool>`), written the way a user
of that tool writes it. Every tool drives the same Chrome for Testing build, headless, in a
1280 × 800 window, natively on each GitHub runner (`.github/workflows/web-bench.yml`); five runs
per tool and flow, the tools taking turns.

The code tools pass everything but Cypress's deferred dialog (its double click reaches the page as
one task, so the page opens two confirms). Maestro's web support has no iframes, browser dialogs,
second tabs, Tab key, or focus and enabled checks, and fails the flows that need them (and a few
whose scrolls never find their element, or whose list rebuilds under its tap). Its own Chrome is
not the pinned one.

<!-- benchmark-web:start -->
Each of the 126 performance events is a medal event. A performance metric is an event of its own on each platform and host (Chrome (Linux runner), Chrome (Windows runner), Chrome (macOS runner)), so a tool that wins on one and not another shows it. Written by `virtuoso-bench readme`, from GitHub Actions runs.

**Performance**

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 123 | 0 | 0 | 123 |
| [playwright](https://github.com/microsoft/playwright) | 8 | 23 | 45 | 76 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 7 | 34 | 42 | 83 |
| [e2e](https://github.com/tester-army/e2e) | 7 | 3 | 2 | 12 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 6 | 78 | 23 | 107 |
| [cypress](https://github.com/cypress-io/cypress) | 2 | 4 | 7 | 13 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 2 | 1 | 0 | 3 |

### Chrome (Linux runner)

![Chrome (Linux runner)](docs/bench/chrome-linux-runner.svg)

Chrome for Testing 159.0.8154.59, headless, 1280 x 800; GitHub Linux runner.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 41 | 0 | 0 | 41 |
| [playwright](https://github.com/microsoft/playwright) | 3 | 3 | 22 | 28 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 2 | 35 | 1 | 38 |
| [cypress](https://github.com/cypress-io/cypress) | 2 | 2 | 1 | 5 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 2 | 1 | 23 | 26 |
| [e2e](https://github.com/tester-army/e2e) | 2 | 0 | 1 | 3 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 1 | 0 | 0 | 1 |

![Chrome (Linux runner): every scenario](docs/bench/chrome-linux-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | maestro | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | **3.0 MB** | 396.3 MB | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 73.6 MB |
| CLI start (--version) | **2 ms** | 1147 ms | 255 ms | 105 ms | 73 ms | 23 ms | 24 ms |
| Peak host memory | **227.3 MB** | 298.9 MB | **227.9 MB** | 240.3 MB | 233.8 MB | 468.7 MB | 258.9 MB |
| Host CPU time, whole suite | **21.12 s** | 567.81 s | 36.66 s | 30.55 s | 45.91 s | 373.07 s | 129.64 s |
| Runs passed | **100%** | 59% | **100%** | **100%** | **100%** | **98%** | **100%** |
| Run-to-run variation | 3.8% (SD 15 ms) | **1.1%** (SD 142 ms) | 3.1% (SD 32 ms) | 3.7% (SD 32 ms) | 3.8% (SD 38 ms) | 2.0% (SD 92 ms) | 18.0% (SD 542 ms) |
| aria_hidden_flow | **0.32 s** | 9.26 s | 0.75 s | 0.63 s | 0.73 s | 3.70 s | 2.01 s |
| async_states | **2.32 s** | — | 3.15 s | 2.69 s | 2.91 s | 6.52 s | 4.33 s |
| cart_totals | **0.36 s** | 10.82 s | 0.88 s | 0.79 s | 0.88 s | 4.24 s | 3.72 s |
| checkout_review | **0.39 s** | 9.88 s | 1.02 s | 0.82 s | 0.93 s | 5.18 s | 2.90 s |
| context_menu_trap | **0.38 s** | 17.23 s | 0.95 s | 0.86 s | 1.01 s | 4.71 s | 2.54 s |
| control_inventory | **0.97 s** | — | 1.94 s | 1.63 s | 2.17 s | 5.95 s | 3.21 s |
| date_picker | **0.35 s** | 18.05 s | 0.92 s | 0.76 s | 0.91 s | 4.18 s | 2.34 s |
| debounced_search | **1.56 s** | 11.84 s | 2.09 s | 1.91 s | 2.04 s | 5.54 s | 3.63 s |
| deferred_dialog | **1.25 s** | — | 2.03 s | 1.55 s | 1.84 s | — | 3.16 s |
| div_soup | **0.41 s** | 20.25 s | 1.22 s | 1.11 s | 1.22 s | 5.60 s | 3.00 s |
| filter_deep_link | **0.36 s** | 8.53 s | 0.81 s | 0.72 s | 0.80 s | 4.40 s | 2.35 s |
| gift_card_purchase | **0.39 s** | — | 0.90 s | 0.86 s | 0.96 s | 4.68 s | 2.32 s |
| iframe_form | **0.36 s** | — | 0.82 s | 0.75 s | 0.87 s | 3.96 s | 2.32 s |
| infinite_scroll | **2.39 s** | — | 3.15 s | 3.03 s | 3.16 s | 7.11 s | 6.43 s |
| kanban_board | **0.69 s** | 10.74 s | 1.01 s | 0.88 s | 1.63 s | 4.68 s | 2.45 s |
| login_form | **0.46 s** | 19.01 s | 1.07 s | 0.96 s | 1.14 s | 5.55 s | 2.88 s |
| lying_labels | **0.36 s** | 12.23 s | 0.86 s | 0.72 s | 0.90 s | 4.46 s | 2.40 s |
| native_dialogs | **0.37 s** | — | 0.89 s | 0.82 s | 0.84 s | 4.49 s | 3.75 s |
| new_tab_flow | **0.35 s** | — | 0.80 s | 0.68 s | 0.85 s | 3.79 s | 2.00 s |
| newsletter_signup | **0.36 s** | 14.00 s | 0.83 s | 0.77 s | 0.88 s | 4.47 s | 2.33 s |
| onboarding_wizard | **0.84 s** | — | 2.02 s | 1.61 s | 2.33 s | 7.81 s | 4.04 s |
| order_history | **0.39 s** | 13.05 s | 1.08 s | 0.87 s | 1.00 s | 5.32 s | 2.88 s |
| otp_auto_advance | **0.69 s** | — | 1.66 s | 1.14 s | 1.21 s | 4.75 s | 2.74 s |
| overlay_trap | **0.82 s** | 11.83 s | 1.70 s | 1.24 s | 1.45 s | 5.09 s | 2.78 s |
| playbook_cleanup | **0.37 s** | 16.61 s | 0.83 s | 0.75 s | 0.87 s | 4.03 s | 2.24 s |
| price_sorting | **0.31 s** | 7.54 s | 0.80 s | 0.69 s | 0.77 s | 4.31 s | 2.21 s |
| product_reviews | **0.33 s** | 7.44 s | 0.79 s | 0.71 s | 0.79 s | 4.25 s | 2.11 s |
| promo_storefront | **1.57 s** | 17.72 s | 2.41 s | 1.96 s | 2.14 s | 6.46 s | 3.82 s |
| saved_addresses | **0.35 s** | 10.49 s | 0.89 s | 0.80 s | 0.87 s | 4.48 s | 2.42 s |
| shadow_dom_form | **0.39 s** | — | 1.03 s | 0.82 s | 1.02 s | 4.70 s | 2.43 s |
| stale_dom | **0.32 s** | — | 0.80 s | 0.68 s | 0.81 s | 3.96 s | 2.19 s |
| sticky_chrome | **0.34 s** | — | 0.82 s | 0.69 s | 0.76 s | 4.33 s | 3.75 s |
| virtualized_table | **1.04 s** | — | 7.55 s | 14.17 s | 14.27 s | 52.27 s | 25.05 s |
| wishlist | **0.41 s** | 16.41 s | 1.14 s | 0.94 s | 1.14 s | 5.46 s | 2.88 s |
| Whole app suite (sum) | **22.57 s** | — | 49.60 s | 50.01 s | 56.08 s | — | 121.61 s |
| App flows passed | **100%** | 59% | **100%** | **100%** | **100%** | **98%** | **100%** |

</details>

### Chrome (Windows runner)

![Chrome (Windows runner)](docs/bench/chrome-windows-runner.svg)

Chrome for Testing 159.0.8154.59, headless, 1280 x 800; GitHub Windows runner.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 41 | 0 | 0 | 41 |
| [e2e](https://github.com/tester-army/e2e) | 3 | 1 | 1 | 5 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 2 | 20 | 11 | 33 |
| [playwright](https://github.com/microsoft/playwright) | 2 | 17 | 16 | 35 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 2 | 14 | 8 | 24 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 2 | 2 | 4 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 0 | 1 | 0 | 1 |

![Chrome (Windows runner): every scenario](docs/bench/chrome-windows-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | maestro | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | **2.6 MB** | 396.3 MB | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 78.4 MB |
| CLI start (--version) | **6 ms** | 1289 ms | 287 ms | 152 ms | 113 ms | 36 ms | 36 ms |
| Peak host memory | **6.5 MB** | 265.7 MB | 97.3 MB | 58.8 MB | 51.3 MB | 36.5 MB | 38.3 MB |
| Host CPU time, whole suite | **54.19 s** | 872.00 s | 115.95 s | 88.41 s | 99.45 s | 743.97 s | 233.31 s |
| Runs passed | **100%** | 59% | **100%** | **100%** | **100%** | 97% | **100%** |
| Run-to-run variation | 18.8% (SD 217 ms) | 3.1% (SD 619 ms) | 20.8% (SD 640 ms) | 12.1% (SD 265 ms) | 12.5% (SD 430 ms) | 5.0% (SD 515 ms) | **3.1%** (SD 109 ms) |
| aria_hidden_flow | **0.79 s** | 15.46 s | 2.05 s | 2.05 s | 1.96 s | 10.11 s | 3.72 s |
| async_states | **2.75 s** | — | 4.04 s | 3.66 s | 4.25 s | 12.01 s | 5.61 s |
| cart_totals | **0.58 s** | 13.61 s | 1.61 s | 1.73 s | 1.70 s | 6.85 s | 2.38 s |
| checkout_review | **0.76 s** | 14.06 s | 1.99 s | 2.04 s | 1.98 s | 10.24 s | 3.91 s |
| context_menu_trap | **0.78 s** | 24.04 s | 1.90 s | 1.87 s | 1.95 s | 9.63 s | 3.40 s |
| control_inventory | **1.45 s** | — | 2.72 s | 2.41 s | 3.40 s | 11.60 s | 4.61 s |
| date_picker | **0.82 s** | 27.64 s | 2.00 s | 2.24 s | 2.25 s | 10.26 s | 4.00 s |
| debounced_search | **1.99 s** | 16.52 s | 2.85 s | 2.61 s | 3.30 s | 11.45 s | 4.77 s |
| deferred_dialog | **1.43 s** | — | 2.37 s | 1.99 s | 2.65 s | — | 3.25 s |
| div_soup | **0.78 s** | 28.24 s | 2.04 s | 1.95 s | 2.20 s | 10.36 s | 4.08 s |
| filter_deep_link | **0.71 s** | 12.68 s | 1.88 s | 1.87 s | 1.78 s | 9.36 s | 3.15 s |
| gift_card_purchase | **0.80 s** | — | 1.99 s | 1.97 s | 2.02 s | 10.30 s | 3.63 s |
| iframe_form | **0.81 s** | — | 2.08 s | 2.31 s | 2.19 s | 10.12 s | 3.97 s |
| infinite_scroll | **2.83 s** | — | 3.92 s | 3.81 s | 4.36 s | 12.83 s | 6.38 s |
| kanban_board | **0.93 s** | 14.03 s | 1.65 s | 1.77 s | 2.52 s | 7.22 s | 2.69 s |
| login_form | **0.81 s** | 25.48 s | 2.00 s | 2.01 s | 2.04 s | 10.27 s | 3.86 s |
| lying_labels | **0.73 s** | 19.35 s | 1.87 s | 1.86 s | 1.86 s | 9.48 s | 3.41 s |
| native_dialogs | **0.74 s** | — | 1.91 s | 1.91 s | 1.80 s | 10.05 s | 3.45 s |
| new_tab_flow | **0.81 s** | — | 2.08 s | 2.03 s | 2.20 s | 10.33 s | 3.89 s |
| newsletter_signup | **0.82 s** | 20.42 s | 2.10 s | 1.98 s | 2.01 s | 9.85 s | 3.51 s |
| onboarding_wizard | **1.11 s** | — | 2.40 s | 1.91 s | 3.11 s | 10.41 s | 4.19 s |
| order_history | **0.76 s** | 18.83 s | 2.02 s | 2.03 s | 1.97 s | 10.17 s | 3.89 s |
| otp_auto_advance | **1.02 s** | — | 2.36 s | 2.08 s | 2.24 s | 9.74 s | 3.61 s |
| overlay_trap | **1.19 s** | 17.22 s | 2.41 s | 1.92 s | 2.36 s | 10.42 s | 3.92 s |
| playbook_cleanup | **0.83 s** | 24.97 s | 2.10 s | 2.14 s | 2.17 s | 10.29 s | 3.88 s |
| price_sorting | **0.69 s** | 12.29 s | 1.96 s | 2.05 s | 1.89 s | 9.76 s | 3.40 s |
| product_reviews | **0.58 s** | 9.36 s | 1.56 s | 1.79 s | 1.56 s | 6.45 s | 2.26 s |
| promo_storefront | **1.91 s** | 23.73 s | 2.97 s | 2.67 s | 3.08 s | 11.09 s | 4.78 s |
| saved_addresses | **0.72 s** | 15.84 s | 1.80 s | 1.89 s | 1.81 s | 9.45 s | 3.36 s |
| shadow_dom_form | **0.78 s** | — | 1.86 s | 1.91 s | 1.92 s | 10.11 s | 3.46 s |
| stale_dom | **0.80 s** | — | 1.97 s | 2.05 s | 2.11 s | 10.17 s | 3.80 s |
| sticky_chrome | **0.75 s** | — | 1.94 s | 1.90 s | 1.88 s | 9.90 s | 3.52 s |
| virtualized_table | **3.65 s** | — | 7.72 s | 14.54 s | 15.22 s | 54.02 s | 23.95 s |
| wishlist | **0.78 s** | 22.22 s | 2.02 s | 1.91 s | 2.04 s | 10.19 s | 3.94 s |
| Whole app suite (sum) | **37.70 s** | — | 80.11 s | 84.82 s | 91.77 s | — | 149.66 s |
| App flows passed | **100%** | 59% | **100%** | **100%** | **100%** | 97% | **100%** |

</details>

### Chrome (macOS runner)

![Chrome (macOS runner)](docs/bench/chrome-macos-runner.svg)

Chrome for Testing 159.0.8154.59, headless, 1280 x 800; GitHub macOS runner.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 41 | 0 | 0 | 41 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 3 | 19 | 11 | 33 |
| [playwright](https://github.com/microsoft/playwright) | 3 | 3 | 7 | 13 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 2 | 23 | 11 | 36 |
| [e2e](https://github.com/tester-army/e2e) | 2 | 2 | 0 | 4 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 1 | 0 | 0 | 1 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 0 | 4 | 4 |

![Chrome (macOS runner): every scenario](docs/bench/chrome-macos-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | maestro | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | **2.5 MB** | 396.3 MB | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 66.6 MB |
| CLI start (--version) | **3 ms** | 1328 ms | 298 ms | 137 ms | 95 ms | 37 ms | 35 ms |
| Peak host memory | **180.2 MB** | 259.8 MB | **181.5 MB** | 188.8 MB | **182.4 MB** | 452.3 MB | 209.6 MB |
| Host CPU time, whole suite | **53.51 s** | 618.80 s | 105.51 s | 101.27 s | 55.63 s | 302.04 s | 180.47 s |
| Runs passed | **100%** | 59% | **100%** | **100%** | **100%** | 97% | **100%** |
| Run-to-run variation | 18.5% (SD 224 ms) | **10.1%** (SD 3340 ms) | 21.3% (SD 583 ms) | 23.2% (SD 487 ms) | 18.7% (SD 374 ms) | 16.4% (SD 1446 ms) | 15.3% (SD 681 ms) |
| aria_hidden_flow | **1.24 s** | 22.78 s | 2.45 s | 1.65 s | 1.70 s | 9.16 s | 4.81 s |
| async_states | **3.18 s** | — | 5.84 s | 3.96 s | 4.27 s | 14.16 s | 6.62 s |
| cart_totals | **1.17 s** | 22.81 s | 2.95 s | 1.87 s | 1.70 s | 8.69 s | 4.41 s |
| checkout_review | **1.20 s** | 19.24 s | 2.88 s | 1.85 s | 1.59 s | 9.82 s | 4.24 s |
| context_menu_trap | **1.35 s** | 46.92 s | 2.73 s | 1.81 s | 1.79 s | 9.94 s | 4.35 s |
| control_inventory | **2.13 s** | — | 5.74 s | 3.27 s | 3.72 s | 12.60 s | 6.43 s |
| date_picker | **1.01 s** | 47.03 s | 4.34 s | 2.41 s | 2.23 s | 9.40 s | 4.34 s |
| debounced_search | **2.31 s** | 22.24 s | 3.56 s | 2.82 s | 3.20 s | 8.06 s | 5.84 s |
| deferred_dialog | **1.71 s** | — | 3.37 s | 2.35 s | 2.69 s | — | 4.91 s |
| div_soup | **1.10 s** | 46.21 s | 3.02 s | 2.94 s | 1.95 s | 8.72 s | 5.05 s |
| filter_deep_link | **1.09 s** | 16.61 s | 2.21 s | 1.63 s | 1.67 s | 9.68 s | 4.18 s |
| gift_card_purchase | **0.92 s** | — | 2.29 s | 2.36 s | 2.08 s | 9.65 s | 5.04 s |
| iframe_form | **1.13 s** | — | 2.22 s | 2.17 s | 2.56 s | 10.06 s | 4.80 s |
| infinite_scroll | **3.74 s** | — | 5.77 s | 5.99 s | 5.34 s | 10.46 s | 8.81 s |
| kanban_board | **1.83 s** | 22.03 s | 3.04 s | 2.36 s | 3.18 s | 8.52 s | 4.99 s |
| login_form | **1.20 s** | 45.38 s | 2.28 s | 1.81 s | 2.05 s | 10.60 s | 4.93 s |
| lying_labels | **1.00 s** | 22.99 s | 2.16 s | 1.71 s | 1.87 s | 7.74 s | 4.58 s |
| native_dialogs | **1.37 s** | — | 2.80 s | 2.07 s | 2.42 s | 10.94 s | 5.01 s |
| new_tab_flow | **1.07 s** | — | 2.12 s | 1.66 s | 1.95 s | 8.22 s | 4.58 s |
| newsletter_signup | **0.85 s** | 45.54 s | 1.79 s | 1.54 s | 1.53 s | 7.21 s | 4.53 s |
| onboarding_wizard | **2.15 s** | — | 5.40 s | 5.40 s | 4.02 s | 14.34 s | 9.75 s |
| order_history | **0.89 s** | 22.37 s | 2.07 s | 1.85 s | 1.72 s | 7.71 s | 3.59 s |
| otp_auto_advance | **1.52 s** | — | 2.61 s | 2.04 s | 2.06 s | 8.56 s | 4.12 s |
| overlay_trap | **1.47 s** | 21.28 s | 2.86 s | 2.39 s | 2.31 s | 8.03 s | 4.78 s |
| playbook_cleanup | **1.18 s** | 52.34 s | 2.35 s | 2.10 s | 2.05 s | 8.39 s | 5.05 s |
| price_sorting | **0.96 s** | 14.37 s | 1.70 s | 1.55 s | 1.85 s | 7.14 s | 3.64 s |
| product_reviews | **0.89 s** | 15.93 s | 2.25 s | 1.70 s | 1.72 s | 7.23 s | 3.41 s |
| promo_storefront | **2.00 s** | 43.18 s | 3.23 s | 2.71 s | 2.83 s | 8.65 s | 4.67 s |
| saved_addresses | **0.86 s** | 20.41 s | 2.02 s | 1.66 s | 1.60 s | 7.30 s | 3.88 s |
| shadow_dom_form | **1.08 s** | — | 2.58 s | 2.41 s | 2.97 s | 12.66 s | 5.69 s |
| stale_dom | **1.02 s** | — | 2.41 s | 1.78 s | 1.80 s | 7.80 s | 4.82 s |
| sticky_chrome | **1.08 s** | — | 1.88 s | 1.64 s | 1.97 s | 7.24 s | 3.61 s |
| virtualized_table | **3.81 s** | — | 35.27 s | 44.17 s | 45.22 s | 43.46 s | 77.69 s |
| wishlist | **0.95 s** | 44.96 s | 1.81 s | 1.70 s | 1.61 s | 5.75 s | 3.12 s |
| Whole app suite (sum) | **50.46 s** | — | 131.98 s | 121.36 s | 123.23 s | — | 240.29 s |
| App flows passed | **100%** | 59% | **100%** | **100%** | **100%** | 97% | **100%** |

</details>
<!-- benchmark-web:end -->

### Web benchmark on phones

Two more fields run the same flows on a phone's screen. **Pixel 7 (emulated)**: desktop Chrome
emulating a Pixel 7 (412 × 839, touch, a phone's user agent), each tool its own way: virtuoso
`--emulate pixel-7`, Playwright's and Puppeteer's device emulation, chromedriver's mobile
emulation for Selenium, Cypress and e2e a viewport and user agent (neither emulates touch),
Maestro's web mode a window of that size (all it has). **Chrome on Android**: the latest stable
Chrome milestone on a Pixel 7 emulator (API 36, no on-screen keyboard as in the other fields) on
GitHub's Linux runners (`.github/workflows/web-android-bench.yml`): Chromium's own x86_64 build
of it (159.0.8154.0, from Chromium's snapshots; the image's Chrome is 133, and Google publishes
no x86_64 Chrome), every tool driving it: virtuoso `--device android`, Playwright's Android
support, Puppeteer over adb, Selenium and Appium through chromedriver's Android mode. Cypress
drives no device, and e2e's engine needs browser contexts Chrome on Android cannot make.
**Maestro is not measured there**: it reads a page on Android through the accessibility tree
(through Chrome the app; its web mode drives a desktop Chrome only), and from Chrome 158 an
ordinary tab builds that tree only while an accessibility service runs, while Maestro's driver
(its UiAutomation) suppresses every accessibility service for as long as it is connected. It
sees no page, with or without a service enabled (Maestro 2.12.1, the latest; checked on the
emulator). Until Chrome 157 it ran there, through Chrome the app. The emulator crashes every few minutes on those runners, whatever its image or renderer,
so each flow runs a round at a time (every tool once, in turn) and a round the emulator did not
live through is run again, whole, on the emulator started afresh (up to five times; a round it
never lived through is left out). Android's "isn't responding" dialogs are off: on the slow
emulator they covered the page for Maestro, which reads the screen. A flow whose swipes go
between screen points has a phone copy (`bench/web-flows/pixel-7/`), and the Android field has
copies of its own (`bench/web-flows/android/`), each saying what it changes: Chrome on Android
shows a tool that reads its accessibility tree (Maestro) no `data-testid`, splits a text like
"$54.00" in two, names a glyph button only by its `aria-label`, and its prompt's field takes
typing once tapped; there an element is found by its text, its name or its row instead.

On Chrome 133, what Maestro missed through Chrome the app was its own result, each for a reason
the page or Chrome gave it: content hidden from the accessibility tree (`aria_hidden_flow`), labels in
place of what a cell shows (`control_inventory`), accessible names made wrong on purpose
(`gift_card_purchase`, `lying_labels`), fields with no name or label at all (`otp_auto_advance`,
`onboarding_wizard`, which a phone fills with no Tab key; `date_picker`'s read-only field), a
menu that answers a mouse and not a touch (`playbook_cleanup`), swipe points that are device
pixels there (`kanban_board`), the page leaving Chrome's tree once a field is typed into or
tapped (`new_tab_flow`, `saved_addresses`), a toast gone before it reads it (`async_states`), a
list rebuilt faster than it taps (`stale_dom`), and elements in a scroll box that Chrome gives no
height, never wholly visible (`infinite_scroll`, `virtualized_table`, `sticky_chrome`). On a
phone virtuoso taps as a finger when a typed field has the focus (a mouse press there shifted the
page and its click fell beside the target), as the Puppeteer port does. Playwright's misses there
are its own too: on the emulator each of its wheel steps takes some 450 ms (its Android
connection), so `virtualized_table`'s 140 s take it two thirds down the table, and its checks
before a click (the button stable, in view) outlast `stale_dom`'s button, rebuilt every second.

<!-- benchmark-web-phone:start -->
Each of the 168 performance events is a medal event. A performance metric is an event of its own on each platform and host (Chrome as a Pixel 7 (Linux runner), Chrome as a Pixel 7 (Windows runner), Chrome as a Pixel 7 (macOS runner), Chrome on a Pixel 7 emulator (Linux runner)), so a tool that wins on one and not another shows it. Written by `virtuoso-bench readme`, from GitHub Actions runs.

**Performance**

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 165 | 0 | 1 | 166 |
| [playwright](https://github.com/microsoft/playwright) | 9 | 74 | 51 | 134 |
| [e2e](https://github.com/tester-army/e2e) | 6 | 4 | 3 | 13 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 4 | 82 | 26 | 112 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 3 | 0 | 0 | 3 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 16 | 64 | 80 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 5 | 4 | 9 |
| [appium](https://github.com/appium/appium) | 0 | 0 | 5 | 5 |

### Chrome as a Pixel 7 (Linux runner)

![Chrome as a Pixel 7 (Linux runner)](docs/bench/chrome-as-a-pixel-7-linux-runner.svg)

Chrome for Testing 159.0.8154.59, headless, emulating a pixel-7; GitHub Linux runner.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 41 | 0 | 0 | 41 |
| [playwright](https://github.com/microsoft/playwright) | 3 | 3 | 26 | 32 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 2 | 35 | 1 | 38 |
| [e2e](https://github.com/tester-army/e2e) | 2 | 1 | 0 | 3 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 1 | 0 | 0 | 1 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 2 | 12 | 14 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 2 | 1 | 3 |

![Chrome as a Pixel 7 (Linux runner): every scenario](docs/bench/chrome-as-a-pixel-7-linux-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | maestro | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | **3.0 MB** | 396.3 MB | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 73.6 MB |
| CLI start (--version) | **1 ms** | 1059 ms | 242 ms | 102 ms | 72 ms | 22 ms | 23 ms |
| Peak host memory | **223.8 MB** | 304.4 MB | **227.2 MB** | 240.8 MB | 234.8 MB | 468.8 MB | 258.9 MB |
| Host CPU time, whole suite | **24.57 s** | 607.16 s | 38.49 s | 32.75 s | 48.55 s | 405.33 s | 140.82 s |
| Runs passed | **100%** | 56% | **100%** | **100%** | 96% | 97% | **100%** |
| Run-to-run variation | 3.4% (SD 14 ms) | **1.0%** (SD 125 ms) | 2.5% (SD 24 ms) | 4.2% (SD 39 ms) | 2.7% (SD 32 ms) | 1.5% (SD 71 ms) | 21.0% (SD 594 ms) |
| aria_hidden_flow | **0.30 s** | 9.20 s | 0.71 s | 0.63 s | 0.82 s | 3.68 s | 2.08 s |
| async_states | **2.40 s** | — | 3.36 s | 2.88 s | 3.24 s | 7.70 s | 4.85 s |
| cart_totals | **0.44 s** | 12.39 s | 1.26 s | 1.04 s | 1.23 s | 5.64 s | 2.85 s |
| checkout_review | **0.33 s** | 8.57 s | 0.82 s | 0.71 s | 0.84 s | 4.25 s | 2.26 s |
| context_menu_trap | **0.42 s** | 17.50 s | 0.95 s | 0.89 s | 1.17 s | 4.61 s | 2.47 s |
| control_inventory | **0.95 s** | — | 1.92 s | 1.60 s | — | 5.80 s | 3.36 s |
| date_picker | **0.33 s** | 17.83 s | 0.88 s | 0.74 s | 1.25 s | 3.95 s | 2.22 s |
| debounced_search | **1.64 s** | 13.48 s | 2.29 s | 2.09 s | 2.29 s | 6.78 s | 4.12 s |
| deferred_dialog | **1.31 s** | — | 2.29 s | 1.74 s | 2.04 s | — | 5.21 s |
| div_soup | **0.36 s** | 18.58 s | 1.01 s | 1.00 s | 1.40 s | 4.75 s | 2.53 s |
| filter_deep_link | **0.35 s** | 8.14 s | 0.70 s | 0.68 s | 0.73 s | 3.97 s | 2.12 s |
| gift_card_purchase | **0.36 s** | — | 0.85 s | 0.82 s | 1.02 s | 4.40 s | 2.35 s |
| iframe_form | **0.33 s** | — | 0.79 s | 0.71 s | 1.09 s | 3.84 s | 2.16 s |
| infinite_scroll | **2.50 s** | — | 3.34 s | 3.19 s | 3.16 s | 8.44 s | 5.58 s |
| kanban_board | **0.69 s** | — | 1.26 s | 1.09 s | 2.49 s | 6.03 s | 2.97 s |
| login_form | **0.38 s** | 17.16 s | 0.86 s | 0.80 s | 1.08 s | 4.61 s | 2.39 s |
| lying_labels | **0.32 s** | 11.48 s | 0.71 s | 0.67 s | 0.88 s | 3.81 s | 2.02 s |
| native_dialogs | **0.35 s** | — | 0.80 s | 0.69 s | 0.80 s | 4.25 s | 2.25 s |
| new_tab_flow | **0.35 s** | — | 0.82 s | 0.72 s | 0.96 s | 3.89 s | 2.11 s |
| newsletter_signup | **0.44 s** | 15.31 s | 1.03 s | 0.96 s | 1.10 s | 5.57 s | 2.84 s |
| onboarding_wizard | **1.04 s** | — | 2.29 s | 1.88 s | 5.46 s | 9.67 s | 4.79 s |
| order_history | **0.34 s** | 11.89 s | 0.92 s | 0.77 s | 1.03 s | 4.51 s | 2.44 s |
| otp_auto_advance | **0.65 s** | — | 1.54 s | 1.00 s | 1.21 s | 4.29 s | 2.43 s |
| overlay_trap | **0.81 s** | 11.51 s | 1.61 s | 1.18 s | 1.34 s | 4.76 s | 2.76 s |
| playbook_cleanup | **0.36 s** | 16.52 s | 0.82 s | 0.78 s | 1.05 s | 4.13 s | 2.14 s |
| price_sorting | **0.38 s** | 8.74 s | 1.00 s | 0.84 s | 0.95 s | 5.44 s | 2.69 s |
| product_reviews | **0.40 s** | 9.26 s | 1.06 s | 0.92 s | 0.99 s | 5.81 s | 2.89 s |
| promo_storefront | **1.52 s** | 16.48 s | 2.21 s | 1.89 s | 2.00 s | 5.68 s | 3.43 s |
| saved_addresses | **0.34 s** | 10.04 s | 0.79 s | 0.77 s | 0.89 s | 3.94 s | 3.67 s |
| shadow_dom_form | **0.36 s** | — | 0.83 s | 0.74 s | 1.14 s | 4.36 s | 2.30 s |
| stale_dom | **0.35 s** | — | 0.80 s | 0.70 s | 0.97 s | 3.88 s | 2.14 s |
| sticky_chrome | **0.42 s** | — | 1.01 s | 0.89 s | 1.01 s | 5.56 s | 2.85 s |
| virtualized_table | **1.65 s** | — | 11.19 s | 11.02 s | 4.56 s | 65.20 s | 24.47 s |
| wishlist | **0.34 s** | 14.71 s | 0.96 s | 0.81 s | 1.17 s | 4.55 s | 2.43 s |
| Whole app suite (sum) | **23.50 s** | — | 53.67 s | 47.86 s | — | — | 120.16 s |
| App flows passed | **100%** | 56% | **100%** | **100%** | 96% | 97% | **100%** |

</details>

### Chrome as a Pixel 7 (Windows runner)

![Chrome as a Pixel 7 (Windows runner)](docs/bench/chrome-as-a-pixel-7-windows-runner.svg)

Chrome for Testing 159.0.8154.59, headless, emulating a pixel-7; GitHub Windows runner.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 41 | 0 | 1 | 42 |
| [playwright](https://github.com/microsoft/playwright) | 2 | 26 | 10 | 38 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 2 | 18 | 13 | 33 |
| [e2e](https://github.com/tester-army/e2e) | 2 | 2 | 1 | 5 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 1 | 0 | 0 | 1 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 6 | 7 | 13 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 2 | 1 | 3 |

![Chrome as a Pixel 7 (Windows runner): every scenario](docs/bench/chrome-as-a-pixel-7-windows-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | maestro | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | **2.6 MB** | 396.3 MB | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 78.4 MB |
| CLI start (--version) | **6 ms** | 1334 ms | 301 ms | 157 ms | 114 ms | 37 ms | 36 ms |
| Peak host memory | **6.5 MB** | 268.8 MB | 97.3 MB | 58.7 MB | 51.5 MB | 36.5 MB | 38.2 MB |
| Host CPU time, whole suite | **52.64 s** | 859.08 s | 115.45 s | 90.91 s | 103.92 s | 810.25 s | 241.36 s |
| Runs passed | **100%** | 59% | **100%** | **100%** | 97% | 97% | **100%** |
| Run-to-run variation | 6.2% (SD 46 ms) | **2.5%** (SD 533 ms) | 11.6% (SD 333 ms) | 10.8% (SD 363 ms) | 13.2% (SD 491 ms) | 7.8% (SD 870 ms) | 5.3% (SD 207 ms) |
| aria_hidden_flow | **0.82 s** | 16.04 s | 2.11 s | 2.37 s | 2.44 s | 10.54 s | 3.63 s |
| async_states | **2.65 s** | — | 3.73 s | 3.62 s | 4.34 s | 10.33 s | 4.87 s |
| cart_totals | **0.72 s** | 16.62 s | 2.03 s | 2.05 s | 2.09 s | 9.87 s | 3.70 s |
| checkout_review | **0.74 s** | 14.09 s | 1.88 s | 1.95 s | 1.93 s | 10.28 s | 3.54 s |
| context_menu_trap | **0.60 s** | 21.41 s | 1.50 s | 1.65 s | 2.00 s | 6.94 s | 2.55 s |
| control_inventory | **1.33 s** | — | 2.78 s | 2.38 s | — | 11.63 s | 4.54 s |
| date_picker | **0.82 s** | 28.06 s | 2.18 s | 2.33 s | 2.84 s | 10.53 s | 3.92 s |
| debounced_search | **1.89 s** | 14.85 s | 2.55 s | 2.58 s | 3.29 s | 9.62 s | 4.07 s |
| deferred_dialog | **1.58 s** | — | 2.84 s | 2.34 s | 2.96 s | — | 4.53 s |
| div_soup | **0.75 s** | 28.55 s | 2.02 s | 2.00 s | 2.65 s | 10.57 s | 3.93 s |
| filter_deep_link | **0.57 s** | 10.29 s | 1.54 s | 1.60 s | 1.55 s | 6.63 s | 2.45 s |
| gift_card_purchase | **0.76 s** | — | 1.93 s | 1.93 s | 2.18 s | 10.12 s | 3.52 s |
| iframe_form | **0.82 s** | — | 2.21 s | 2.14 s | 2.58 s | 10.44 s | 3.89 s |
| infinite_scroll | **2.75 s** | — | 3.54 s | 3.80 s | 4.11 s | 11.28 s | 5.63 s |
| kanban_board | **1.06 s** | 16.54 s | 2.00 s | 2.01 s | 3.48 s | 10.38 s | 3.85 s |
| login_form | **0.81 s** | 25.94 s | 1.90 s | 2.01 s | 2.17 s | 10.54 s | 3.75 s |
| lying_labels | **0.60 s** | 15.73 s | 1.53 s | 1.67 s | 1.68 s | 6.72 s | 2.47 s |
| native_dialogs | **0.73 s** | — | 1.90 s | 1.99 s | 1.87 s | 10.03 s | 3.42 s |
| new_tab_flow | **0.86 s** | — | 2.15 s | 2.17 s | 2.41 s | 10.57 s | 3.74 s |
| newsletter_signup | **0.76 s** | 18.41 s | 1.93 s | 2.17 s | 2.12 s | 8.42 s | 2.91 s |
| onboarding_wizard | **1.28 s** | — | 2.89 s | 2.40 s | 6.43 s | 13.78 s | 5.66 s |
| order_history | **0.78 s** | 19.58 s | 1.93 s | 1.95 s | 2.16 s | 10.35 s | 3.76 s |
| otp_auto_advance | **0.84 s** | — | 1.72 s | 1.61 s | 2.05 s | 7.04 s | 2.84 s |
| overlay_trap | **1.21 s** | 16.89 s | 2.44 s | 1.94 s | 2.47 s | 10.42 s | 3.91 s |
| playbook_cleanup | **0.84 s** | 25.10 s | 2.09 s | 2.27 s | 2.53 s | 10.49 s | 3.73 s |
| price_sorting | **0.63 s** | 10.90 s | 1.89 s | 2.04 s | 1.90 s | 8.05 s | 2.73 s |
| product_reviews | **0.71 s** | 12.04 s | 1.89 s | 2.00 s | 1.78 s | 9.91 s | 3.57 s |
| promo_storefront | **1.93 s** | 24.37 s | 2.98 s | 2.64 s | 3.09 s | 11.40 s | 4.71 s |
| saved_addresses | **0.57 s** | 13.73 s | 1.57 s | 1.69 s | 1.71 s | 7.33 s | 2.71 s |
| shadow_dom_form | **0.76 s** | — | 1.89 s | 1.96 s | 2.24 s | 9.98 s | 3.46 s |
| stale_dom | **0.88 s** | — | 2.09 s | 2.24 s | 2.36 s | 10.41 s | 3.70 s |
| sticky_chrome | **0.67 s** | — | 1.86 s | 2.07 s | 1.97 s | 8.09 s | 2.78 s |
| virtualized_table | **3.82 s** | — | 11.67 s | 11.55 s | 6.11 s | 76.65 s | 25.30 s |
| wishlist | **0.79 s** | 22.49 s | 1.95 s | 1.97 s | 2.34 s | 10.44 s | 3.82 s |
| Whole app suite (sum) | **37.34 s** | — | 83.15 s | 83.11 s | — | — | 147.61 s |
| App flows passed | **100%** | 59% | **100%** | **100%** | 97% | 97% | **100%** |

</details>

### Chrome as a Pixel 7 (macOS runner)

![Chrome as a Pixel 7 (macOS runner)](docs/bench/chrome-as-a-pixel-7-macos-runner.svg)

Chrome for Testing 159.0.8154.59, headless, emulating a pixel-7; GitHub macOS runner.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 41 | 0 | 0 | 41 |
| [playwright](https://github.com/microsoft/playwright) | 2 | 8 | 15 | 25 |
| [e2e](https://github.com/tester-army/e2e) | 2 | 1 | 2 | 5 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 1 | 0 | 0 | 1 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 0 | 29 | 4 | 33 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 4 | 18 | 22 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 1 | 2 | 3 |

![Chrome as a Pixel 7 (macOS runner): every scenario](docs/bench/chrome-as-a-pixel-7-macos-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | maestro | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | **2.5 MB** | 396.3 MB | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 66.6 MB |
| CLI start (--version) | **4 ms** | 1141 ms | 302 ms | 139 ms | 91 ms | 35 ms | 38 ms |
| Peak host memory | **177.0 MB** | 262.9 MB | 181.8 MB | 189.5 MB | 183.8 MB | 452.1 MB | 209.8 MB |
| Host CPU time, whole suite | **66.54 s** | 701.43 s | 119.40 s | 120.52 s | 164.77 s | 362.87 s | 206.04 s |
| Runs passed | **100%** | 56% | **100%** | 96% | 97% | 97% | **100%** |
| Run-to-run variation | 21.8% (SD 321 ms) | **8.0%** (SD 2529 ms) | 16.5% (SD 536 ms) | 20.4% (SD 515 ms) | 16.0% (SD 443 ms) | 14.0% (SD 1431 ms) | 12.6% (SD 646 ms) |
| aria_hidden_flow | **1.27 s** | 22.29 s | 2.56 s | 2.68 s | 2.65 s | 11.28 s | 5.01 s |
| async_states | **3.62 s** | — | 5.39 s | 4.60 s | 5.30 s | 15.44 s | 7.82 s |
| cart_totals | **1.23 s** | 23.56 s | 3.05 s | 2.71 s | 2.92 s | 11.37 s | 4.62 s |
| checkout_review | **1.74 s** | 22.87 s | 3.16 s | 2.01 s | 2.51 s | 13.54 s | 6.02 s |
| context_menu_trap | **1.72 s** | 53.92 s | 3.64 s | 2.54 s | 3.05 s | 13.88 s | 5.44 s |
| control_inventory | **2.27 s** | — | 6.26 s | — | 7.02 s | 15.23 s | 7.97 s |
| date_picker | **1.31 s** | 47.90 s | 4.36 s | 2.69 s | 3.80 s | 12.95 s | 6.13 s |
| debounced_search | **2.78 s** | 24.64 s | 4.31 s | 3.74 s | 3.95 s | 11.46 s | 6.91 s |
| deferred_dialog | **2.35 s** | — | 3.73 s | 2.87 s | 3.76 s | — | 5.61 s |
| div_soup | **1.46 s** | 57.55 s | 3.72 s | 3.46 s | 3.91 s | 11.95 s | 5.99 s |
| filter_deep_link | **1.32 s** | 19.66 s | 2.91 s | 2.51 s | 2.64 s | 11.23 s | 5.12 s |
| gift_card_purchase | **1.03 s** | — | 2.48 s | 2.29 s | 2.89 s | 10.17 s | 5.31 s |
| iframe_form | **1.24 s** | — | 2.47 s | 2.38 s | 2.75 s | 10.04 s | 5.92 s |
| infinite_scroll | **3.57 s** | — | 6.15 s | 5.83 s | 4.98 s | 13.11 s | 9.74 s |
| kanban_board | **1.28 s** | — | 2.96 s | 2.26 s | 5.80 s | 7.97 s | 4.29 s |
| login_form | **1.13 s** | 47.83 s | 3.15 s | 2.25 s | 2.58 s | 8.89 s | 4.05 s |
| lying_labels | **1.36 s** | 29.04 s | 2.58 s | 2.06 s | 3.09 s | 9.51 s | 5.21 s |
| native_dialogs | **1.31 s** | — | 2.69 s | 2.05 s | 2.11 s | 9.89 s | 5.33 s |
| new_tab_flow | **1.24 s** | — | 2.68 s | 2.41 s | 2.79 s | 9.72 s | 5.03 s |
| newsletter_signup | **1.20 s** | 45.42 s | 2.25 s | 1.91 s | 2.40 s | 9.00 s | 5.21 s |
| onboarding_wizard | **2.06 s** | — | 5.70 s | 5.20 s | 11.78 s | 13.82 s | 9.39 s |
| order_history | **1.35 s** | 24.99 s | 2.42 s | 1.77 s | 2.86 s | 8.01 s | 5.52 s |
| otp_auto_advance | **1.54 s** | — | 3.24 s | 2.77 s | 2.48 s | 9.81 s | 5.14 s |
| overlay_trap | **1.86 s** | 23.56 s | 3.07 s | 2.59 s | 3.07 s | 10.79 s | 5.69 s |
| playbook_cleanup | **1.12 s** | 44.04 s | 2.53 s | 2.00 s | 2.36 s | 8.78 s | 4.48 s |
| price_sorting | **1.09 s** | 17.44 s | 2.16 s | 2.32 s | 2.04 s | 8.66 s | 4.99 s |
| product_reviews | **0.80 s** | 15.20 s | 1.80 s | 1.49 s | 1.53 s | 6.81 s | 3.38 s |
| promo_storefront | **2.42 s** | 51.09 s | 3.64 s | 3.08 s | 3.20 s | 9.39 s | 5.44 s |
| saved_addresses | **0.98 s** | 21.19 s | 1.98 s | 1.55 s | 1.91 s | 6.99 s | 3.56 s |
| shadow_dom_form | **1.30 s** | — | 3.06 s | 3.03 s | 3.41 s | 11.48 s | 5.29 s |
| stale_dom | **0.90 s** | — | 2.37 s | 1.73 s | 2.28 s | 7.20 s | 4.04 s |
| sticky_chrome | **1.52 s** | — | 2.76 s | 2.24 s | 3.43 s | 12.39 s | 6.19 s |
| virtualized_table | **6.38 s** | — | 40.27 s | 41.18 s | — | 49.75 s | 77.73 s |
| wishlist | **1.11 s** | 44.69 s | 2.45 s | 2.07 s | 2.62 s | 8.73 s | 4.47 s |
| Whole app suite (sum) | **58.84 s** | — | 147.94 s | — | — | — | 262.08 s |
| App flows passed | **100%** | 56% | **100%** | 96% | 97% | 97% | **100%** |

</details>

### Chrome on a Pixel 7 emulator (Linux runner)

![Chrome on a Pixel 7 emulator (Linux runner)](docs/bench/chrome-on-a-pixel-7-emulator-linux-runner.svg)

Chromium on a Pixel 7 emulator (API 36, Google APIs): Chromium 159.0.8154.0 (org.chromium.chrome); GitHub ubuntu-latest runner (4 vCPU, 16 GB), Android emulator on KVM.

Not measured: maestro, which reads the page through Android's accessibility tree: from Chrome 158 an ordinary tab builds that tree only while an accessibility service runs, and Maestro's driver (its UiAutomation) suppresses every accessibility service while it is connected, so it sees no page.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 42 | 0 | 0 | 42 |
| [playwright](https://github.com/microsoft/playwright) | 2 | 37 | 0 | 39 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 4 | 27 | 31 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 0 | 0 | 8 | 8 |
| [appium](https://github.com/appium/appium) | 0 | 0 | 5 | 5 |

![Chrome on a Pixel 7 emulator (Linux runner): every scenario](docs/bench/chrome-on-a-pixel-7-emulator-linux-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | playwright | puppeteer | selenium | appium |
|---|---:|---:|---:|---:|---:|
| Install size | **3.0 MB** | 14.0 MB | 27.2 MB | 25.7 MB | 147.7 MB |
| CLI start (--version) | **2 ms** | 249 ms | 102 ms | 70 ms | 72 ms |
| Peak host memory | **4.5 MB** | 140.2 MB | 84.1 MB | 71.0 MB | 211.8 MB |
| Host CPU time, whole suite | **1.12 s** | 35.23 s | 22.02 s | 21.37 s | 124.19 s |
| Runs passed | **100%** | **100%** | 93% | 68% | 71% |
| Run-to-run variation | **4.3%** (SD 261 ms) | 4.5% (SD 381 ms) | 6.7% (SD 1285 ms) | 4.5% (SD 528 ms) | 4.7% (SD 763 ms) |
| aria_hidden_flow | **6.12 s** | 8.09 s | 16.36 s | 11.31 s | — |
| async_states | **8.95 s** | 10.81 s | 23.82 s | 13.62 s | 19.12 s |
| cart_totals | **5.35 s** | 7.43 s | 16.21 s | 9.71 s | 14.10 s |
| checkout_review | **6.07 s** | 8.55 s | 15.86 s | 11.02 s | 15.84 s |
| context_menu_trap | **5.15 s** | 7.21 s | 19.18 s | 9.66 s | 13.78 s |
| control_inventory | **8.61 s** | 11.33 s | 31.03 s | — | 22.81 s |
| date_picker | **6.79 s** | 9.45 s | 25.75 s | 14.72 s | 20.28 s |
| debounced_search | **7.18 s** | 8.82 s | 18.76 s | 12.15 s | 15.53 s |
| deferred_dialog | **5.03 s** | 7.12 s | 10.83 s | — | — |
| div_soup | **6.55 s** | 9.38 s | 28.08 s | 15.53 s | — |
| filter_deep_link | **6.54 s** | 8.94 s | 15.58 s | 10.85 s | 15.87 s |
| gift_card_purchase | **5.55 s** | 6.92 s | 18.84 s | 9.66 s | 13.64 s |
| iframe_form | **5.20 s** | 8.14 s | 20.57 s | 10.61 s | 15.61 s |
| infinite_scroll | **7.81 s** | 9.54 s | 22.08 s | 13.09 s | 16.05 s |
| kanban_board | **6.13 s** | 7.68 s | 23.69 s | — | — |
| login_form | **7.01 s** | 8.76 s | 27.28 s | 13.32 s | — |
| lying_labels | **6.62 s** | 9.08 s | 20.55 s | — | 19.41 s |
| native_dialogs | **6.85 s** | 8.85 s | 14.53 s | — | 17.09 s |
| new_tab_flow | **7.61 s** | 9.92 s | 26.48 s | — | 20.45 s |
| newsletter_signup | **5.64 s** | 7.40 s | 20.24 s | 9.29 s | 13.72 s |
| onboarding_wizard | **11.73 s** | 13.58 s | 100.83 s | 37.95 s | 45.74 s |
| order_history | **4.81 s** | 6.96 s | 14.09 s | 8.40 s | — |
| otp_auto_advance | **6.38 s** | 9.06 s | 17.80 s | 11.47 s | 16.80 s |
| overlay_trap | **6.37 s** | 8.97 s | 17.78 s | 12.23 s | 17.21 s |
| playbook_cleanup | **5.53 s** | 7.67 s | 23.41 s | 11.72 s | 14.41 s |
| price_sorting | **3.97 s** | 5.81 s | 11.54 s | 7.03 s | 11.10 s |
| product_reviews | **5.78 s** | 8.00 s | 15.67 s | 10.34 s | 16.04 s |
| promo_storefront | **7.05 s** | 9.61 s | 22.61 s | — | — |
| saved_addresses | **4.80 s** | 6.84 s | 15.51 s | — | 12.68 s |
| shadow_dom_form | **5.11 s** | 7.35 s | 15.14 s | 9.97 s | 14.83 s |
| stale_dom | **4.64 s** | 6.31 s | — | 9.21 s | 13.15 s |
| sticky_chrome | **5.86 s** | 7.45 s | 14.68 s | 9.21 s | — |
| virtualized_table | **42.90 s** | 61.29 s | — | 116.15 s | 124.53 s |
| wishlist | **6.36 s** | 9.50 s | 24.75 s | 13.86 s | — |
| Whole app suite (sum) | **252.05 s** | 341.81 s | — | — | — |
| App flows passed | **100%** | **100%** | 93% | 68% | 71% |

</details>
<!-- benchmark-web-phone:end -->

<!-- benchmark-firefox:start -->
Each of the 126 performance events is a medal event. A performance metric is an event of its own on each platform and host (Firefox (Linux runner), Firefox (Windows runner), Firefox (macOS runner)), so a tool that wins on one and not another shows it. Written by `virtuoso-bench readme`, from GitHub Actions runs.

**Performance**

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 120 | 2 | 1 | 123 |
| [e2e](https://github.com/tester-army/e2e) | 9 | 8 | 10 | 27 |
| [playwright](https://github.com/microsoft/playwright) | 5 | 96 | 13 | 114 |
| [cypress](https://github.com/cypress-io/cypress) | 3 | 6 | 11 | 20 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 0 | 12 | 67 | 79 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 8 | 58 | 66 |

### Firefox (Linux runner)

![Firefox (Linux runner)](docs/bench/firefox-linux-runner.svg)

Firefox 161.0 (Playwright and e2e on Playwright's own Firefox build), headless, 1280 x 800; GitHub Linux runner.

Not measured: maestro: its web mode drives Chrome only (chromedriver and the Chrome DevTools Protocol).

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 40 | 0 | 1 | 41 |
| [e2e](https://github.com/tester-army/e2e) | 3 | 2 | 3 | 8 |
| [playwright](https://github.com/microsoft/playwright) | 1 | 30 | 7 | 38 |
| [cypress](https://github.com/cypress-io/cypress) | 1 | 2 | 3 | 6 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 0 | 11 | 17 | 28 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 8 | 16 | 24 |

![Firefox (Linux runner): every scenario](docs/bench/firefox-linux-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|
| Install size | **3.0 MB** | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 73.6 MB |
| CLI start (--version) | **1 ms** | 249 ms | 102 ms | 71 ms | 22 ms | 23 ms |
| Peak host memory | 440.6 MB | **371.8 MB** | 493.2 MB | 507.3 MB | 516.2 MB | **375.3 MB** |
| Host CPU time, whole suite | **101.94 s** | 107.29 s | 255.16 s | 338.21 s | 379.96 s | 171.51 s |
| Runs passed | **100%** | 97% | 97% | 97% | 97% | **100%** |
| Run-to-run variation | 4.6% (SD 67 ms) | 2.8% (SD 76 ms) | 4.1% (SD 119 ms) | 5.3% (SD 155 ms) | **1.5%** (SD 97 ms) | 1.8% (SD 76 ms) |
| aria_hidden_flow | **1.27 s** | 2.74 s | 2.79 s | 2.74 s | 6.98 s | 4.48 s |
| async_states | **3.23 s** | 4.34 s | 4.66 s | 4.79 s | 8.48 s | 5.71 s |
| cart_totals | **1.10 s** | 2.46 s | 2.96 s | 3.10 s | 5.71 s | 3.95 s |
| checkout_review | **0.90 s** | 1.79 s | 1.99 s | 2.16 s | 4.62 s | 2.89 s |
| context_menu_trap | **1.39 s** | 2.81 s | 3.29 s | 3.08 s | 7.19 s | 4.45 s |
| control_inventory | **2.10 s** | 4.04 s | 4.09 s | 4.70 s | 8.73 s | 5.60 s |
| date_picker | **1.34 s** | 2.93 s | 2.87 s | 3.40 s | 7.19 s | 4.72 s |
| debounced_search | **2.56 s** | 3.72 s | 4.04 s | 4.00 s | 7.56 s | 5.00 s |
| deferred_dialog | **2.04 s** | 4.07 s | 3.79 s | 3.46 s | — | 5.05 s |
| div_soup | **1.02 s** | 2.03 s | 2.53 s | 2.52 s | 4.96 s | 3.12 s |
| filter_deep_link | **1.43 s** | 2.34 s | 2.83 s | 2.74 s | 6.99 s | 4.20 s |
| gift_card_purchase | **1.40 s** | 2.85 s | 3.08 s | 2.93 s | 7.32 s | 4.61 s |
| iframe_form | **1.28 s** | 2.80 s | 2.81 s | 2.69 s | 6.96 s | 4.89 s |
| infinite_scroll | **3.31 s** | 4.67 s | 4.88 s | 4.93 s | 8.75 s | 6.74 s |
| kanban_board | **1.95 s** | 2.59 s | 2.61 s | 3.42 s | 6.14 s | 4.23 s |
| login_form | **1.12 s** | 1.88 s | 2.35 s | 2.26 s | 4.90 s | 2.98 s |
| lying_labels | **1.38 s** | 2.73 s | 3.18 s | 2.86 s | 7.12 s | 4.39 s |
| native_dialogs | **1.51 s** | 2.70 s | 3.01 s | 2.97 s | 7.15 s | 4.56 s |
| new_tab_flow | **1.39 s** | 2.84 s | 2.85 s | 2.83 s | 7.06 s | 4.58 s |
| newsletter_signup | **1.50 s** | 2.53 s | 3.04 s | 2.94 s | 6.45 s | 3.95 s |
| onboarding_wizard | **2.13 s** | 4.14 s | 4.03 s | 5.02 s | 9.27 s | 6.22 s |
| order_history | **0.94 s** | 1.87 s | 2.04 s | 2.36 s | 4.67 s | 2.98 s |
| otp_auto_advance | **1.84 s** | 3.50 s | 3.46 s | 3.56 s | 7.34 s | 4.62 s |
| overlay_trap | **1.87 s** | 2.96 s | 3.68 s | 3.65 s | 7.63 s | 4.54 s |
| playbook_cleanup | **1.38 s** | 2.80 s | 2.90 s | 2.86 s | 7.11 s | 4.58 s |
| price_sorting | **1.20 s** | 2.29 s | 2.93 s | 2.91 s | 6.26 s | 3.86 s |
| product_reviews | **1.02 s** | 2.39 s | 2.39 s | 2.42 s | 5.60 s | 3.82 s |
| promo_storefront | **2.09 s** | 3.16 s | 3.08 s | 3.24 s | 5.85 s | 3.84 s |
| saved_addresses | **1.41 s** | 2.72 s | 2.96 s | 3.11 s | 6.98 s | 4.32 s |
| shadow_dom_form | **1.37 s** | 2.80 s | 2.85 s | 2.81 s | 7.16 s | 4.47 s |
| stale_dom | **1.29 s** | 2.77 s | 2.83 s | 2.86 s | 6.98 s | 4.54 s |
| sticky_chrome | **1.36 s** | 2.55 s | 2.75 s | 2.65 s | 6.32 s | 3.95 s |
| virtualized_table | **4.25 s** | — | — | — | 18.73 s | 26.13 s |
| wishlist | **0.98 s** | 1.97 s | 2.36 s | 2.52 s | 4.79 s | 3.06 s |
| Whole app suite (sum) | **56.35 s** | — | — | — | — | 171.03 s |
| App flows passed | **100%** | 97% | 97% | 97% | 97% | **100%** |

</details>

### Firefox (Windows runner)

![Firefox (Windows runner)](docs/bench/firefox-windows-runner.svg)

Firefox 161.0 (Playwright and e2e on Playwright's own Firefox build), headless, 1280 x 800; GitHub Windows runner.

Not measured: maestro: its web mode drives Chrome only (chromedriver and the Chrome DevTools Protocol).

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 41 | 1 | 0 | 42 |
| [e2e](https://github.com/tester-army/e2e) | 2 | 3 | 7 | 12 |
| [cypress](https://github.com/cypress-io/cypress) | 1 | 3 | 3 | 7 |
| [playwright](https://github.com/microsoft/playwright) | 0 | 34 | 3 | 37 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 0 | 1 | 25 | 26 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 0 | 24 | 24 |

![Firefox (Windows runner): every scenario](docs/bench/firefox-windows-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|
| Install size | **2.5 MB** | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 78.4 MB |
| CLI start (--version) | **5 ms** | 295 ms | 155 ms | 114 ms | 37 ms | 36 ms |
| Peak host memory | **7.0 MB** | 96.1 MB | 67.7 MB | 51.4 MB | 36.5 MB | 36.6 MB |
| Host CPU time, whole suite | **121.30 s** | 182.89 s | 360.03 s | 349.31 s | 555.28 s | 272.61 s |
| Runs passed | **100%** | 97% | 97% | 97% | 97% | **100%** |
| Run-to-run variation | 4.9% (SD 77 ms) | 11.9% (SD 709 ms) | 13.6% (SD 1184 ms) | 8.1% (SD 662 ms) | **4.5%** (SD 492 ms) | 6.9% (SD 516 ms) |
| aria_hidden_flow | **1.58 s** | 3.53 s | 4.87 s | 5.07 s | 11.29 s | 5.46 s |
| async_states | **3.08 s** | 4.85 s | 5.80 s | 5.97 s | 10.22 s | 6.32 s |
| cart_totals | **1.13 s** | 3.46 s | 3.94 s | 3.92 s | 8.32 s | 4.69 s |
| checkout_review | **1.73 s** | 4.57 s | 6.78 s | 6.22 s | 14.15 s | 6.81 s |
| context_menu_trap | **1.41 s** | 3.91 s | 5.43 s | 4.43 s | 9.14 s | 5.17 s |
| control_inventory | **1.98 s** | 4.85 s | 5.34 s | 6.01 s | 10.68 s | 5.86 s |
| date_picker | **1.66 s** | 3.95 s | 5.02 s | 5.12 s | 11.53 s | 5.79 s |
| debounced_search | **2.37 s** | 4.42 s | 5.20 s | 5.14 s | 9.75 s | 6.02 s |
| deferred_dialog | **1.99 s** | 3.90 s | 4.95 s | 4.97 s | — | 5.54 s |
| div_soup | **1.76 s** | 4.85 s | 6.63 s | 6.54 s | 14.24 s | 7.11 s |
| filter_deep_link | **1.13 s** | 3.04 s | 4.24 s | 4.24 s | 8.68 s | 4.74 s |
| gift_card_purchase | **1.34 s** | 3.86 s | 4.68 s | 4.46 s | 9.66 s | 5.34 s |
| iframe_form | **1.60 s** | 3.69 s | 4.96 s | 4.86 s | 11.26 s | 5.79 s |
| infinite_scroll | **3.26 s** | 5.24 s | 6.19 s | 6.21 s | 11.01 s | 7.62 s |
| kanban_board | **1.87 s** | 3.36 s | 3.99 s | 4.89 s | 8.65 s | 4.72 s |
| login_form | **1.85 s** | 5.00 s | 6.82 s | 6.76 s | 14.54 s | 6.95 s |
| lying_labels | **1.13 s** | 3.67 s | 4.27 s | 4.46 s | 9.16 s | 4.99 s |
| native_dialogs | **1.48 s** | 3.51 s | 4.55 s | 4.69 s | 9.83 s | 5.27 s |
| new_tab_flow | **1.69 s** | 3.66 s | 4.99 s | 4.99 s | 11.76 s | 5.50 s |
| newsletter_signup | **1.38 s** | 3.56 s | 4.08 s | 4.03 s | 8.99 s | 5.11 s |
| onboarding_wizard | **1.72 s** | 5.15 s | 4.86 s | 6.34 s | 11.59 s | 7.12 s |
| order_history | **1.83 s** | 4.87 s | 6.94 s | 6.42 s | 14.32 s | 6.97 s |
| otp_auto_advance | **1.37 s** | 3.61 s | 4.79 s | 4.68 s | 9.04 s | 5.09 s |
| overlay_trap | **1.84 s** | 3.76 s | 4.90 s | 5.26 s | 9.91 s | 5.24 s |
| playbook_cleanup | **1.75 s** | 3.87 s | 5.95 s | 6.12 s | 11.53 s | 5.83 s |
| price_sorting | **1.15 s** | 3.26 s | 3.97 s | 3.88 s | 8.36 s | 4.60 s |
| product_reviews | **1.09 s** | 3.08 s | 4.06 s | 3.98 s | 8.40 s | 4.55 s |
| promo_storefront | **2.97 s** | 6.63 s | 8.88 s | 8.47 s | 15.50 s | 7.68 s |
| saved_addresses | **1.10 s** | 3.59 s | 4.39 s | 4.45 s | 8.86 s | 4.96 s |
| shadow_dom_form | **1.26 s** | 3.57 s | 4.28 s | 4.32 s | 9.06 s | 5.10 s |
| stale_dom | **1.59 s** | 3.61 s | 4.92 s | 4.85 s | 11.17 s | 5.49 s |
| sticky_chrome | **1.09 s** | 3.28 s | 3.94 s | 3.96 s | 8.49 s | 5.00 s |
| virtualized_table | **4.76 s** | — | — | — | 18.98 s | 27.51 s |
| wishlist | **1.75 s** | 4.88 s | 7.21 s | 7.11 s | 14.79 s | 7.19 s |
| Whole app suite (sum) | **60.70 s** | — | — | — | — | 217.10 s |
| App flows passed | **100%** | 97% | 97% | 97% | 97% | **100%** |

</details>

### Firefox (macOS runner)

![Firefox (macOS runner)](docs/bench/firefox-macos-runner.svg)

Firefox 161.0 (Playwright and e2e on Playwright's own Firefox build), headless, 1280 x 800; GitHub macOS runner.

Not measured: maestro: its web mode drives Chrome only (chromedriver and the Chrome DevTools Protocol).

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 39 | 1 | 0 | 40 |
| [playwright](https://github.com/microsoft/playwright) | 4 | 32 | 3 | 39 |
| [e2e](https://github.com/tester-army/e2e) | 4 | 3 | 0 | 7 |
| [cypress](https://github.com/cypress-io/cypress) | 1 | 1 | 5 | 7 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 0 | 0 | 25 | 25 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 0 | 18 | 18 |

![Firefox (macOS runner): every scenario](docs/bench/firefox-macos-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|
| Install size | **2.4 MB** | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 66.6 MB |
| CLI start (--version) | **4 ms** | 271 ms | 123 ms | 82 ms | 34 ms | 35 ms |
| Peak host memory | 583.4 MB | **464.4 MB** | 653.4 MB | 640.9 MB | 510.4 MB | **467.8 MB** |
| Host CPU time, whole suite | **159.98 s** | 213.23 s | 458.79 s | 295.19 s | 552.60 s | 320.77 s |
| Runs passed | **100%** | 97% | 96% | 97% | 97% | **100%** |
| Run-to-run variation | 14.7% (SD 578 ms) | 11.6% (SD 524 ms) | 13.1% (SD 773 ms) | 13.0% (SD 736 ms) | **11.0%** (SD 1585 ms) | **10.9%** (SD 857 ms) |
| aria_hidden_flow | **5.84 s** | 6.58 s | 8.86 s | 8.84 s | 23.08 s | 11.14 s |
| async_states | **5.30 s** | 5.93 s | 6.24 s | 7.25 s | 17.66 s | 8.79 s |
| cart_totals | **4.17 s** | 4.52 s | 5.86 s | 5.98 s | 15.53 s | 7.81 s |
| checkout_review | **2.95 s** | 4.03 s | 4.61 s | 5.28 s | 12.67 s | 7.41 s |
| context_menu_trap | **2.56 s** | 3.23 s | 3.96 s | 4.10 s | 8.89 s | 5.53 s |
| control_inventory | **2.99 s** | 4.20 s | 4.80 s | 5.39 s | 10.27 s | 5.76 s |
| date_picker | **5.79 s** | 7.08 s | 8.96 s | 9.46 s | 21.84 s | 11.03 s |
| debounced_search | **4.72 s** | 5.16 s | 5.67 s | 5.97 s | 13.88 s | 8.25 s |
| deferred_dialog | **4.15 s** | 5.47 s | 6.00 s | 6.30 s | — | 8.93 s |
| div_soup | **3.21 s** | 4.47 s | 6.11 s | 5.71 s | 13.73 s | 6.70 s |
| filter_deep_link | **3.48 s** | 3.60 s | 4.41 s | 5.31 s | 13.40 s | 7.96 s |
| gift_card_purchase | **2.23 s** | 2.86 s | 3.82 s | 3.71 s | 8.38 s | 4.87 s |
| iframe_form | **5.25 s** | 6.84 s | 9.38 s | 9.17 s | 25.10 s | 11.59 s |
| infinite_scroll | **5.64 s** | 6.39 s | 6.87 s | 6.85 s | 16.71 s | 10.22 s |
| kanban_board | 4.42 s | **3.81 s** | 4.83 s | 4.79 s | 12.06 s | 6.32 s |
| login_form | **3.64 s** | 4.01 s | 4.72 s | 4.15 s | 12.71 s | 6.60 s |
| lying_labels | **3.27 s** | 4.51 s | 5.21 s | 5.01 s | 12.66 s | 6.63 s |
| native_dialogs | **2.34 s** | 2.83 s | 3.45 s | 3.77 s | 8.20 s | 4.62 s |
| new_tab_flow | **5.83 s** | 7.16 s | 8.85 s | 8.84 s | 23.50 s | 11.76 s |
| newsletter_signup | **2.69 s** | 3.18 s | 3.85 s | 3.70 s | 9.47 s | 5.53 s |
| onboarding_wizard | **5.42 s** | 6.79 s | 7.86 s | 8.37 s | 18.59 s | 10.01 s |
| order_history | **3.63 s** | 4.44 s | 4.83 s | 5.03 s | 14.62 s | 6.91 s |
| otp_auto_advance | **4.04 s** | 4.57 s | 5.45 s | 5.84 s | 16.77 s | 7.93 s |
| overlay_trap | **2.35 s** | 2.97 s | 3.66 s | 3.94 s | 9.07 s | 4.83 s |
| playbook_cleanup | **5.70 s** | **5.66 s** | 6.87 s | 6.23 s | 19.22 s | 10.64 s |
| price_sorting | **2.80 s** | 3.76 s | 4.32 s | 4.52 s | 11.04 s | 5.71 s |
| product_reviews | **2.20 s** | 2.72 s | 3.67 s | 4.32 s | 11.07 s | 5.34 s |
| promo_storefront | **4.93 s** | 5.48 s | 5.84 s | 6.47 s | 16.71 s | 7.77 s |
| saved_addresses | **3.76 s** | 5.31 s | 7.74 s | 6.58 s | 17.04 s | 8.16 s |
| shadow_dom_form | **2.02 s** | 2.48 s | 3.38 s | 3.41 s | 8.02 s | 4.53 s |
| stale_dom | **6.13 s** | **6.11 s** | 8.59 s | 8.03 s | 22.47 s | 10.68 s |
| sticky_chrome | **2.63 s** | 3.70 s | 4.13 s | 4.31 s | 10.35 s | 5.77 s |
| virtualized_table | **6.13 s** | — | — | — | 30.76 s | 29.82 s |
| wishlist | **4.22 s** | 4.62 s | 6.70 s | 6.06 s | 15.31 s | 8.24 s |
| Whole app suite (sum) | **136.45 s** | — | — | — | — | 283.79 s |
| App flows passed | **100%** | 97% | 96% | 97% | 97% | **100%** |

</details>
<!-- benchmark-firefox:end -->

<!-- benchmark-firefox-phone:start -->
Each of the 126 performance events is a medal event. A performance metric is an event of its own on each platform and host (Firefox as a Pixel 7 (Linux runner), Firefox as a Pixel 7 (Windows runner), Firefox as a Pixel 7 (macOS runner)), so a tool that wins on one and not another shows it. Written by `virtuoso-bench readme`, from GitHub Actions runs.

**Performance**

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 122 | 0 | 1 | 123 |
| [e2e](https://github.com/tester-army/e2e) | 9 | 6 | 17 | 32 |
| [playwright](https://github.com/microsoft/playwright) | 4 | 98 | 2 | 104 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 3 | 6 | 54 | 63 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 2 | 9 | 60 | 71 |
| [cypress](https://github.com/cypress-io/cypress) | 2 | 8 | 10 | 20 |

### Firefox as a Pixel 7 (Linux runner)

![Firefox as a Pixel 7 (Linux runner)](docs/bench/firefox-as-a-pixel-7-linux-runner.svg)

Firefox 161.0 (Playwright and e2e on Playwright's own Firefox build), headless, emulating a pixel-7; GitHub Linux runner.

Not measured: maestro: its web mode drives Chrome only (chromedriver and the Chrome DevTools Protocol).

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 40 | 0 | 1 | 41 |
| [e2e](https://github.com/tester-army/e2e) | 4 | 1 | 2 | 7 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 2 | 4 | 21 | 27 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 2 | 3 | 22 | 27 |
| [cypress](https://github.com/cypress-io/cypress) | 2 | 1 | 3 | 6 |
| [playwright](https://github.com/microsoft/playwright) | 1 | 32 | 2 | 35 |

![Firefox as a Pixel 7 (Linux runner): every scenario](docs/bench/firefox-as-a-pixel-7-linux-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|
| Install size | **3.0 MB** | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 73.6 MB |
| CLI start (--version) | **2 ms** | 255 ms | 112 ms | 81 ms | 25 ms | 24 ms |
| Peak host memory | 446.7 MB | **368.0 MB** | 527.6 MB | 500.8 MB | 516.2 MB | **371.0 MB** |
| Host CPU time, whole suite | **110.04 s** | 113.23 s | 271.83 s | 193.79 s | 404.55 s | 181.82 s |
| Runs passed | **100%** | 91% | **97%** | **99%** | **97%** | **100%** |
| Run-to-run variation | 5.8% (SD 84 ms) | 3.0% (SD 84 ms) | 4.4% (SD 132 ms) | 3.6% (SD 106 ms) | 1.8% (SD 119 ms) | **1.7%** (SD 72 ms) |
| aria_hidden_flow | **1.14 s** | 1.99 s | 2.21 s | 2.36 s | 5.05 s | 3.23 s |
| async_states | **3.30 s** | 4.46 s | 4.77 s | 4.98 s | 9.12 s | 6.18 s |
| cart_totals | **1.51 s** | 2.83 s | 3.29 s | 3.23 s | 7.07 s | 4.46 s |
| checkout_review | **1.50 s** | 2.74 s | 2.93 s | 3.03 s | 7.15 s | 4.41 s |
| context_menu_trap | **1.16 s** | 2.28 s | 2.43 s | 2.68 s | 5.80 s | 3.70 s |
| control_inventory | **2.14 s** | — | 4.34 s | 4.75 s | 8.92 s | 5.66 s |
| date_picker | **1.16 s** | 2.19 s | 2.70 s | 2.65 s | 5.37 s | 3.56 s |
| debounced_search | **2.66 s** | 3.85 s | 4.12 s | 4.07 s | 8.18 s | 5.44 s |
| deferred_dialog | **2.37 s** | 3.61 s | 3.99 s | 4.06 s | — | 5.45 s |
| div_soup | **1.46 s** | 2.98 s | 3.83 s | 3.47 s | 7.67 s | 4.83 s |
| filter_deep_link | **1.08 s** | 1.92 s | 2.29 s | 2.35 s | 5.57 s | 3.51 s |
| gift_card_purchase | **1.51 s** | 2.83 s | 3.52 s | 3.31 s | 7.38 s | 4.61 s |
| iframe_form | **1.05 s** | 2.03 s | 2.29 s | 2.26 s | 5.12 s | 3.37 s |
| infinite_scroll | **3.44 s** | 4.90 s | 5.17 s | 4.98 s | 9.34 s | 7.31 s |
| kanban_board | **2.26 s** | — | 3.07 s | 3.87 s | 7.67 s | 4.59 s |
| login_form | **1.59 s** | 2.80 s | 3.48 s | 3.34 s | 7.46 s | 4.60 s |
| lying_labels | **1.14 s** | 2.18 s | 2.31 s | 2.63 s | 5.69 s | 3.54 s |
| native_dialogs | **1.54 s** | 2.94 s | 3.41 s | 3.44 s | 7.18 s | 4.61 s |
| new_tab_flow | **1.16 s** | 2.11 s | 2.21 s | 2.50 s | 5.09 s | 3.26 s |
| newsletter_signup | **1.66 s** | 2.72 s | 3.25 s | 2.91 s | 7.02 s | 4.51 s |
| onboarding_wizard | **2.53 s** | 4.67 s | 4.71 s | 5.56 s | 10.80 s | 6.90 s |
| order_history | **1.37 s** | 2.78 s | 3.32 s | 3.31 s | 7.35 s | 4.60 s |
| otp_auto_advance | **1.43 s** | 2.98 s | 2.96 s | 2.80 s | 5.97 s | 3.81 s |
| overlay_trap | **1.90 s** | 3.00 s | 3.69 s | 3.56 s | 7.73 s | 4.59 s |
| playbook_cleanup | **1.07 s** | 1.94 s | 2.62 s | 2.45 s | 5.18 s | 3.25 s |
| price_sorting | **1.26 s** | 2.52 s | 2.80 s | 2.75 s | 6.85 s | 4.33 s |
| product_reviews | **1.51 s** | 2.57 s | 3.00 s | 2.91 s | 7.27 s | 4.37 s |
| promo_storefront | **2.53 s** | 3.69 s | 4.08 s | 4.14 s | 8.39 s | 5.25 s |
| saved_addresses | **1.09 s** | 2.21 s | 2.41 s | 2.41 s | 5.58 s | 3.57 s |
| shadow_dom_form | **1.36 s** | 2.70 s | 3.27 s | 3.28 s | 7.27 s | 4.38 s |
| stale_dom | **1.05 s** | 2.01 s | 2.17 s | 2.39 s | 4.99 s | 3.18 s |
| sticky_chrome | **1.33 s** | 2.68 s | 2.82 s | 2.90 s | 6.89 s | 4.51 s |
| virtualized_table | **4.73 s** | — | — | 4.85 s | 21.17 s | 32.25 s |
| wishlist | **1.50 s** | 2.90 s | 3.44 s | 3.42 s | 7.43 s | 4.68 s |
| Whole app suite (sum) | **59.48 s** | — | — | 113.60 s | — | 180.51 s |
| App flows passed | **100%** | 91% | **97%** | **99%** | **97%** | **100%** |

</details>

### Firefox as a Pixel 7 (Windows runner)

![Firefox as a Pixel 7 (Windows runner)](docs/bench/firefox-as-a-pixel-7-windows-runner.svg)

Firefox 161.0 (Playwright and e2e on Playwright's own Firefox build), headless, emulating a pixel-7; GitHub Windows runner.

Not measured: maestro: its web mode drives Chrome only (chromedriver and the Chrome DevTools Protocol).

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 42 | 0 | 0 | 42 |
| [e2e](https://github.com/tester-army/e2e) | 2 | 3 | 12 | 17 |
| [playwright](https://github.com/microsoft/playwright) | 0 | 34 | 0 | 34 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 4 | 3 | 7 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 0 | 2 | 20 | 22 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 0 | 12 | 12 |

![Firefox as a Pixel 7 (Windows runner): every scenario](docs/bench/firefox-as-a-pixel-7-windows-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|
| Install size | **2.5 MB** | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 78.4 MB |
| CLI start (--version) | **4 ms** | 302 ms | 159 ms | 107 ms | 36 ms | 35 ms |
| Peak host memory | **7.0 MB** | 95.2 MB | 67.3 MB | 51.2 MB | 36.4 MB | 36.5 MB |
| Host CPU time, whole suite | **118.42 s** | 172.19 s | 358.92 s | 360.42 s | 545.91 s | 263.34 s |
| Runs passed | **100%** | 91% | 97% | 97% | 97% | **100%** |
| Run-to-run variation | **6.1%** (SD 92 ms) | 10.3% (SD 463 ms) | 15.2% (SD 1026 ms) | 13.0% (SD 894 ms) | 10.2% (SD 1556 ms) | 10.8% (SD 978 ms) |
| aria_hidden_flow | **1.37 s** | 3.55 s | 6.11 s | 5.44 s | 11.07 s | 5.14 s |
| async_states | **3.31 s** | 4.82 s | 6.37 s | 6.41 s | 12.19 s | 6.75 s |
| cart_totals | **1.16 s** | 3.54 s | 4.27 s | 4.46 s | 9.37 s | 5.01 s |
| checkout_review | **1.32 s** | 3.99 s | 6.56 s | 6.61 s | 12.58 s | 5.80 s |
| context_menu_trap | **1.67 s** | 3.95 s | 6.21 s | 6.34 s | 11.42 s | 5.93 s |
| control_inventory | **1.75 s** | — | 5.06 s | 5.42 s | 9.78 s | 5.68 s |
| date_picker | **1.49 s** | 3.62 s | 5.23 s | 5.00 s | 10.69 s | 5.27 s |
| debounced_search | **2.46 s** | 4.27 s | 5.38 s | 5.45 s | 10.62 s | 5.68 s |
| deferred_dialog | **2.17 s** | 4.01 s | 5.10 s | 5.28 s | — | 5.78 s |
| div_soup | **1.30 s** | 4.71 s | 6.76 s | 7.10 s | 14.39 s | 6.30 s |
| filter_deep_link | **1.36 s** | 3.00 s | 4.95 s | 5.20 s | 11.16 s | 5.22 s |
| gift_card_purchase | **1.13 s** | 3.50 s | 4.17 s | 4.28 s | 8.52 s | 4.86 s |
| iframe_form | **1.36 s** | 4.12 s | 5.42 s | 5.48 s | 11.72 s | 5.94 s |
| infinite_scroll | **3.41 s** | 5.28 s | 6.53 s | 6.26 s | 11.95 s | 7.55 s |
| kanban_board | **2.16 s** | — | 4.60 s | 5.30 s | 9.72 s | 5.18 s |
| login_form | **1.53 s** | 6.06 s | 8.08 s | 7.54 s | 13.33 s | 6.95 s |
| lying_labels | **1.38 s** | 3.69 s | 5.03 s | 5.11 s | 11.10 s | 5.36 s |
| native_dialogs | **1.18 s** | 3.33 s | 4.25 s | 4.83 s | 8.09 s | 4.73 s |
| new_tab_flow | **1.53 s** | 3.97 s | 5.55 s | 5.40 s | 11.42 s | 5.89 s |
| newsletter_signup | **1.29 s** | 3.37 s | 4.29 s | 4.53 s | 9.82 s | 4.96 s |
| onboarding_wizard | **2.20 s** | 5.32 s | 5.94 s | 6.48 s | 12.36 s | 7.57 s |
| order_history | **1.38 s** | 5.32 s | 7.09 s | 7.36 s | 13.25 s | 6.28 s |
| otp_auto_advance | **1.67 s** | 3.81 s | 5.31 s | 5.77 s | 11.43 s | 5.56 s |
| overlay_trap | **1.54 s** | 3.35 s | 4.59 s | 4.61 s | 8.62 s | 4.76 s |
| playbook_cleanup | **1.53 s** | 3.66 s | 5.98 s | 7.04 s | 11.15 s | 5.52 s |
| price_sorting | **1.20 s** | 2.78 s | 4.29 s | 4.51 s | 9.45 s | 4.76 s |
| product_reviews | **1.09 s** | 2.90 s | 4.01 s | 4.39 s | 8.34 s | 4.66 s |
| promo_storefront | **2.70 s** | 6.15 s | 8.95 s | 9.27 s | 14.14 s | 6.88 s |
| saved_addresses | **1.40 s** | 3.61 s | 5.22 s | 5.33 s | 11.21 s | 5.35 s |
| shadow_dom_form | **1.03 s** | 3.36 s | 4.37 s | 4.26 s | 8.21 s | 4.70 s |
| stale_dom | **1.45 s** | 4.10 s | 5.75 s | 6.65 s | 11.70 s | 6.36 s |
| sticky_chrome | **1.26 s** | 3.02 s | 4.30 s | 4.45 s | 9.64 s | 4.92 s |
| virtualized_table | **4.92 s** | — | — | — | 21.16 s | 28.11 s |
| wishlist | **1.47 s** | 4.54 s | 7.28 s | 6.48 s | 12.87 s | 6.05 s |
| Whole app suite (sum) | **59.18 s** | — | — | — | — | 215.44 s |
| App flows passed | **100%** | 91% | 97% | 97% | 97% | **100%** |

</details>

### Firefox as a Pixel 7 (macOS runner)

![Firefox as a Pixel 7 (macOS runner)](docs/bench/firefox-as-a-pixel-7-macos-runner.svg)

Firefox 161.0 (Playwright and e2e on Playwright's own Firefox build), headless, emulating a pixel-7; GitHub macOS runner.

Not measured: maestro: its web mode drives Chrome only (chromedriver and the Chrome DevTools Protocol).

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 40 | 0 | 0 | 40 |
| [playwright](https://github.com/microsoft/playwright) | 3 | 32 | 0 | 35 |
| [e2e](https://github.com/tester-army/e2e) | 3 | 2 | 3 | 8 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 1 | 2 | 21 | 24 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 0 | 4 | 18 | 22 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 3 | 4 | 7 |

![Firefox as a Pixel 7 (macOS runner): every scenario](docs/bench/firefox-as-a-pixel-7-macos-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|
| Install size | **2.4 MB** | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 66.6 MB |
| CLI start (--version) | **3 ms** | 229 ms | 100 ms | 75 ms | 29 ms | 31 ms |
| Peak host memory | 581.2 MB | **461.1 MB** | 651.0 MB | 598.7 MB | 511.2 MB | **464.3 MB** |
| Host CPU time, whole suite | **148.27 s** | 207.08 s | 444.88 s | 410.96 s | 498.20 s | 310.57 s |
| Runs passed | **100%** | 92% | 97% | 98% | 96% | **100%** |
| Run-to-run variation | 15.2% (SD 575 ms) | 13.0% (SD 576 ms) | 13.2% (SD 716 ms) | **11.5%** (SD 618 ms) | 13.1% (SD 1855 ms) | 12.7% (SD 954 ms) |
| aria_hidden_flow | **3.89 s** | 5.24 s | 6.14 s | 6.31 s | 15.34 s | 7.94 s |
| async_states | **5.23 s** | **5.28 s** | 6.56 s | 6.37 s | 17.92 s | 8.97 s |
| cart_totals | **3.54 s** | 4.55 s | 6.19 s | 6.01 s | 15.89 s | 7.96 s |
| checkout_review | **4.16 s** | 5.08 s | 6.27 s | 6.15 s | 14.79 s | 8.53 s |
| context_menu_trap | **1.58 s** | 2.20 s | 2.68 s | 2.86 s | 5.95 s | 3.40 s |
| control_inventory | **4.78 s** | — | 7.59 s | 7.51 s | 19.41 s | 9.72 s |
| date_picker | **3.84 s** | 5.00 s | 5.55 s | 5.84 s | 13.19 s | 7.77 s |
| debounced_search | **4.49 s** | 5.37 s | 6.51 s | 6.15 s | 16.31 s | 7.67 s |
| deferred_dialog | **5.05 s** | 5.38 s | 6.96 s | 7.23 s | — | 8.30 s |
| div_soup | **4.68 s** | 5.29 s | 6.58 s | 6.53 s | 17.59 s | 8.17 s |
| filter_deep_link | **1.36 s** | 1.98 s | 2.24 s | 2.28 s | 6.19 s | 3.37 s |
| gift_card_purchase | **4.03 s** | 4.31 s | 5.85 s | 5.99 s | 16.87 s | 7.99 s |
| iframe_form | **3.30 s** | 3.93 s | 4.32 s | 4.21 s | 11.05 s | 6.11 s |
| infinite_scroll | **5.68 s** | 6.95 s | 7.53 s | 7.45 s | 18.91 s | 10.26 s |
| kanban_board | **3.82 s** | — | 4.61 s | 5.20 s | 11.62 s | 5.80 s |
| login_form | **4.24 s** | 5.02 s | 6.83 s | 6.33 s | 17.22 s | 8.46 s |
| lying_labels | **1.48 s** | 2.10 s | 2.41 s | 2.60 s | 5.98 s | 3.44 s |
| native_dialogs | **4.84 s** | 5.26 s | 7.43 s | 6.22 s | 15.36 s | 8.96 s |
| new_tab_flow | **3.45 s** | 3.72 s | 5.13 s | 4.62 s | 12.57 s | 6.21 s |
| newsletter_signup | **3.80 s** | 4.11 s | 5.89 s | 5.70 s | 11.46 s | 6.17 s |
| onboarding_wizard | **3.56 s** | 5.23 s | 5.59 s | 6.24 s | 13.97 s | 7.85 s |
| order_history | **4.57 s** | 5.23 s | 7.05 s | 6.67 s | 20.59 s | 8.37 s |
| otp_auto_advance | **1.65 s** | 2.90 s | 2.90 s | 2.89 s | 5.77 s | 3.58 s |
| overlay_trap | **3.62 s** | 3.83 s | 5.32 s | 5.05 s | 11.71 s | 6.04 s |
| playbook_cleanup | **3.21 s** | 3.98 s | 5.07 s | 5.19 s | 11.17 s | 5.95 s |
| price_sorting | **2.86 s** | 4.03 s | 4.93 s | 4.47 s | 11.09 s | 5.71 s |
| product_reviews | **2.05 s** | 2.91 s | 3.70 s | 3.32 s | 8.82 s | 4.76 s |
| promo_storefront | **4.73 s** | 6.10 s | 7.55 s | 6.91 s | 15.42 s | 9.36 s |
| saved_addresses | **1.20 s** | 2.08 s | 2.31 s | 2.50 s | 5.32 s | 3.37 s |
| shadow_dom_form | **2.80 s** | **2.83 s** | 3.37 s | 3.48 s | 7.68 s | 5.32 s |
| stale_dom | **3.91 s** | 4.12 s | 5.16 s | 5.50 s | 12.33 s | 6.92 s |
| sticky_chrome | **3.28 s** | 3.72 s | 4.60 s | 4.26 s | 11.57 s | 6.38 s |
| virtualized_table | **6.95 s** | — | — | — | 35.48 s | 38.45 s |
| wishlist | **3.54 s** | 4.44 s | 5.40 s | 5.56 s | 12.71 s | 7.53 s |
| Whole app suite (sum) | **125.17 s** | — | — | — | — | 264.77 s |
| App flows passed | **100%** | 92% | 97% | 98% | 96% | **100%** |

</details>
<!-- benchmark-firefox-phone:end -->



## License

MIT, see [LICENSE](LICENSE). The faker word lists in `crates/virtuoso/src/datafaker` come from
Datafaker and keep its Apache 2.0 license.

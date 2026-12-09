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
| [virtuoso](https://github.com/marksmayo/virtuoso) | 205 | 13 | 1 | 219 |
| [speedrun](https://github.com/hubastard/speedrun) | 42 | 77 | 9 | 128 |
| [maestro-runner](https://github.com/devicelab-dev/maestro-runner) | 36 | 27 | 55 | 118 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 27 | 5 | 9 | 41 |
| [argent](https://github.com/software-mansion/argent) | 8 | 29 | 37 | 74 |
| [e2e](https://github.com/tester-army/e2e) | 3 | 9 | 44 | 56 |
| [appium](https://github.com/appium/appium) | 2 | 4 | 19 | 25 |

**Performance**

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 160 | 13 | 1 | 174 |
| [speedrun](https://github.com/hubastard/speedrun) | 20 | 76 | 7 | 103 |
| [argent](https://github.com/software-mansion/argent) | 8 | 29 | 37 | 74 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 4 | 2 | 5 | 11 |
| [e2e](https://github.com/tester-army/e2e) | 3 | 9 | 44 | 56 |
| [appium](https://github.com/appium/appium) | 2 | 4 | 19 | 25 |
| [maestro-runner](https://github.com/devicelab-dev/maestro-runner) | 1 | 26 | 52 | 79 |

### Android (Linux runner)

![Android (Linux runner)](docs/bench/android-linux-runner.svg)

emulator-5554: sdk_gphone64_x86_64 Android 16 (API 36), x86_64 emulator, software GPU (SwiftShader); GitHub ubuntu-latest runner (4 vCPU, 16 GB), Android emulator on KVM.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 59 | 1 | 0 | 60 |
| [speedrun](https://github.com/hubastard/speedrun) | 5 | 51 | 1 | 57 |
| [argent](https://github.com/software-mansion/argent) | 3 | 1 | 5 | 9 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 3 | 0 | 0 | 3 |
| [e2e](https://github.com/tester-army/e2e) | 2 | 2 | 24 | 28 |
| [maestro-runner](https://github.com/devicelab-dev/maestro-runner) | 1 | 1 | 24 | 26 |
| [appium](https://github.com/appium/appium) | 1 | 0 | 5 | 6 |

![Android (Linux runner): every scenario](docs/bench/android-linux-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | maestro-runner | speedrun | virtuoso | maestro | appium | e2e | argent |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | 49.5 MB | 3.7 MB | **2.4 MB** | 396.3 MB | 147.7 MB | 42.8 MB | 243.9 MB |
| CLI start (--version) | 13 ms | 3 ms | **3 ms** | 2953 ms | 736 ms | 43 ms | 49 ms |
| Invalid flow reported | 13 ms | 2 ms | **1 ms** | 3292 ms | — | — | 1270 ms |
| One-command flow (connect + run) | 2.61 s | 1.18 s | **0.35 s** | 16.44 s | 12.43 s | 9.06 s | 2.20 s |
| App launch | 7.64 s | 2.32 s | **1.93 s** | 19.16 s | 11.45 s | 13.12 s | 6.39 s |
| Navigation | 19.38 s | 6.41 s | **6.17 s** | 39.57 s | 26.68 s | 27.38 s | 23.05 s |
| Scroll to element | 18.88 s | 4.75 s | **4.00 s** | 30.03 s | 28.80 s | 20.28 s | 17.00 s |
| Text input | 15.77 s | 8.20 s | **6.21 s** | 47.67 s | 35.88 s | 21.07 s | 18.06 s |
| Assertion burst | 7.40 s | 2.78 s | **1.89 s** | 21.62 s | 12.46 s | 13.85 s | 7.92 s |
| Repeated taps | 26.65 s | 9.04 s | **8.76 s** | 51.57 s | 33.58 s | 35.64 s | 32.13 s |
| Whole suite (sum of medians) | 95.71 s | 33.51 s | **28.97 s** | 209.62 s | 148.85 s | 131.34 s | 104.56 s |
| Peak host memory | 26.6 MB | 5.4 MB | **2.1 MB** | 660.4 MB | 179.1 MB | 154.6 MB | 131.9 MB |
| Host CPU time, whole suite | 2.35 s | 1.18 s | **0.04 s** | 156.42 s | 16.44 s | 25.62 s | 10.69 s |
| Peak device agent memory | 131.4 MB | 147.9 MB | 133.3 MB | 158.5 MB | 284.8 MB | — | **89.7 MB** |
| Runs passed | **100%** | **100%** | **100%** | **100%** | **100%** | **100%** | **100%** |
| Run-to-run variation | 6.7% (SD 972 ms) | 4.3% (SD 265 ms) | 4.8% (SD 188 ms) | **1.9%** (SD 621 ms) | 3.8% (SD 929 ms) | 2.4% (SD 595 ms) | 4.1% (SD 670 ms) |
| app/animations | 134.16 s | 62.40 s | **31.35 s** | 787.96 s | 67.97 s | 68.64 s | 180.82 s |
| app/appearance | 28.64 s | 8.70 s | **7.15 s** | 151.94 s | 40.52 s | 26.44 s | 41.84 s |
| app/cart | 61.16 s | 21.76 s | **16.26 s** | — | 64.76 s | 48.62 s | — |
| app/chat | 34.66 s | 20.31 s | **17.70 s** | 172.02 s | 45.75 s | 33.53 s | 54.14 s |
| app/deep_links | 41.53 s | 27.39 s | 26.95 s | 112.33 s | 24.81 s | 22.25 s | **20.78 s** |
| app/device | — | 31.45 s | **27.85 s** | 277.59 s | 76.64 s | — | — |
| app/drag | — | 19.08 s | **15.48 s** | — | 93.57 s | 65.71 s | 126.90 s |
| app/feed | — | 33.78 s | **21.44 s** | — | 254.79 s | 100.43 s | 357.58 s |
| app/gestures | 25.02 s | 9.62 s | **7.86 s** | 149.41 s | 36.77 s | 25.00 s | 45.34 s |
| app/inputs | — | — | **36.92 s** | — | — | — | — |
| app/native | — | 18.11 s | **17.67 s** | — | — | 46.96 s | — |
| app/onboarding | — | 8.08 s | **6.67 s** | — | 34.17 s | 40.77 s | 71.71 s |
| app/popups | — | 32.06 s | **29.79 s** | 187.34 s | 72.30 s | 56.68 s | 63.71 s |
| app/profile | — | 28.57 s | **27.19 s** | 363.81 s | 114.85 s | 57.20 s | 126.76 s |
| app/remember_me | — | 18.39 s | **16.83 s** | 270.48 s | 119.53 s | 43.23 s | 105.88 s |
| app/scripting | — | 14.43 s | **12.67 s** | 139.48 s | 33.33 s | 24.87 s | 39.45 s |
| app/selectors | — | 24.64 s | **16.53 s** | 197.46 s | 49.11 s | 35.17 s | 53.37 s |
| app/shop_checkout | — | 73.21 s | **67.37 s** | — | — | — | — |
| app/sign_in | 35.68 s | 11.19 s | **10.30 s** | 201.46 s | 50.45 s | 29.93 s | 60.55 s |
| app/timing | 49.06 s | 17.22 s | **15.96 s** | 209.61 s | 60.88 s | 39.59 s | 73.85 s |
| app/Whole app suite (sum) | — | — | **429.96 s** | — | — | — | — |
| app/App flows passed | 40% | 94% | **99%** | 65% | 83% | 86% | 74% |
| tam/async_states | 19.92 s | 16.84 s | **15.69 s** | 34.91 s | 19.47 s | 18.33 s | 16.19 s |
| tam/bottom_tabs | 9.18 s | 3.57 s | **3.03 s** | 27.70 s | 14.30 s | 14.66 s | 9.59 s |
| tam/broken_accessibility | 9.34 s | 4.16 s | **3.67 s** | 28.76 s | 15.50 s | 14.57 s | 13.47 s |
| tam/choice_controls | 10.46 s | 3.50 s | **3.26 s** | 29.41 s | 14.22 s | 12.95 s | 11.81 s |
| tam/control_inventory | 18.98 s | 9.84 s | **8.37 s** | 52.86 s | — | 16.55 s | 22.44 s |
| tam/debounced_search | 8.71 s | **4.74 s** | **4.71 s** | 28.00 s | 15.47 s | 12.78 s | 14.05 s |
| tam/error_recovery | 12.85 s | 6.60 s | **5.76 s** | 32.58 s | 17.81 s | 18.15 s | 14.11 s |
| tam/flattened_login | 10.40 s | 7.18 s | **6.27 s** | 36.66 s | 18.66 s | 15.21 s | 18.07 s |
| tam/flattened_registration_form | 10.92 s | **7.52 s** | **7.51 s** | 39.99 s | 19.65 s | 13.35 s | 21.82 s |
| tam/gestures | 8.18 s | 4.85 s | **4.03 s** | 27.20 s | 14.30 s | 13.75 s | — |
| tam/huge_virtualized_list | — | 16.91 s | **10.57 s** | 184.53 s | 146.03 s | 68.78 s | 133.89 s |
| tam/infinite_scroll_list | 43.34 s | 7.65 s | **6.51 s** | 56.65 s | 39.44 s | 22.29 s | 36.43 s |
| tam/login_form | 10.06 s | 6.09 s | **5.07 s** | 37.22 s | 18.11 s | 12.83 s | 17.00 s |
| tam/modal_flow | 9.87 s | 4.21 s | **3.75 s** | 26.98 s | 14.66 s | 14.51 s | — |
| tam/permission_prompt | 13.60 s | 10.03 s | **9.73 s** | 26.74 s | 13.22 s | 12.67 s | — |
| tam/photo_picker | 11.76 s | 5.71 s | **5.10 s** | 29.75 s | 17.46 s | 17.41 s | 13.41 s |
| tam/product_catalog | 8.36 s | 3.61 s | **2.88 s** | 27.92 s | 14.11 s | 13.75 s | 10.81 s |
| tam/sequential_onboarding | 15.27 s | 9.00 s | **7.33 s** | 51.67 s | 30.08 s | 14.33 s | 25.38 s |
| tam/sticky_chrome_target | 12.96 s | 4.19 s | **3.08 s** | 31.09 s | 18.11 s | 14.83 s | 14.03 s |
| tam/text_input_variations | 10.87 s | **6.79 s** | **6.85 s** | 38.82 s | 17.71 s | 12.83 s | 18.50 s |
| tam/vision_only | 8.85 s | 3.01 s | **2.55 s** | 21.42 s | 11.98 s | 11.45 s | 7.80 s |
| tam/webview_accessibility | 17.68 s | 7.41 s | **6.37 s** | 36.02 s | 19.92 s | 16.39 s | 16.14 s |
| tam/Whole app suite (sum) | — | 153.42 s | **132.10 s** | 906.91 s | — | 382.38 s | — |
| tam/App flows passed | 95% | **100%** | **100%** | **99%** | 95% | **100%** | 84% |

</details>

### Android (Windows runner)

![Android (Windows runner)](docs/bench/android-windows-runner.svg)

emulator-5554: sdk_gphone64_x86_64 Android 16 (API 36), x86_64 emulator, software GPU (SwiftShader); GitHub windows-latest runner (4 vCPU, 16 GB), Android emulator on WHPX.

Not measured: speedrun, which runs on Linux and macOS only, so here in WSL: under WSL 1 it finds no flows, and WSL 2 cannot reach the emulator's adb-forwarded ports on GitHub's Windows runners (mirrored networking is unsupported there).

virtuoso here is its native Windows build, as every other tool here runs natively; its Linux build, run in WSL, is not scored.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 59 | 1 | 1 | 61 |
| [argent](https://github.com/software-mansion/argent) | 3 | 25 | 17 | 45 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 1 | 1 | 3 | 5 |
| [maestro-runner](https://github.com/devicelab-dev/maestro-runner) | 0 | 21 | 16 | 37 |
| [e2e](https://github.com/tester-army/e2e) | 0 | 5 | 9 | 14 |
| [appium](https://github.com/appium/appium) | 0 | 4 | 11 | 15 |

![Android (Windows runner): every scenario](docs/bench/android-windows-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | maestro-runner | virtuoso | maestro | appium | e2e | argent |
|---|---:|---:|---:|---:|---:|---:|
| Install size | 59.0 MB | **2.4 MB** | 396.3 MB | 129.8 MB | 41.4 MB | 238.8 MB |
| CLI start (--version) | 24 ms | **9 ms** | 3562 ms | 1395 ms | 98 ms | 97 ms |
| Invalid flow reported | 79 ms | **10 ms** | 4972 ms | — | — | 559 ms |
| One-command flow (connect + run) | 11.24 s | **1.94 s** | 34.64 s | 32.56 s | 24.60 s | 5.80 s |
| App launch | 25.17 s | **7.71 s** | 43.21 s | 26.07 s | 31.96 s | 15.77 s |
| Navigation | 57.43 s | **26.20 s** | 83.09 s | 63.31 s | 75.18 s | 49.42 s |
| Scroll to element | 46.60 s | **15.27 s** | 63.39 s | 59.57 s | 55.91 s | 34.54 s |
| Text input | 38.99 s | **20.48 s** | 104.27 s | 77.77 s | — | 40.89 s |
| Assertion burst | 28.14 s | **7.76 s** | 45.98 s | 30.91 s | 41.60 s | 21.86 s |
| Repeated taps | — | **38.96 s** | 113.37 s | 86.75 s | — | 67.36 s |
| Whole suite (sum of medians) | — | **116.39 s** | 453.31 s | 344.38 s | — | 229.83 s |
| Peak host memory | 30.1 MB | **5.9 MB** | 598.2 MB | 145.8 MB | 35.5 MB | 71.8 MB |
| Host CPU time, whole suite | 17.73 s | **0.17 s** | 219.36 s | 38.20 s | 87.02 s | 2.91 s |
| Peak device agent memory | 122.5 MB | 133.8 MB | 157.8 MB | 288.6 MB | — | **87.9 MB** |
| Runs passed | 87% | **100%** | 97% | 97% | 77% | **100%** |
| Run-to-run variation | 8.5% (SD 3069 ms) | 14.2% (SD 2432 ms) | **6.1%** (SD 3003 ms) | 8.1% (SD 2928 ms) | 6.3% (SD 2554 ms) | 9.2% (SD 2825 ms) |
| app/animations | 242.73 s | **60.64 s** | — | 170.24 s | — | 222.84 s |
| app/appearance | 67.42 s | **24.51 s** | 285.72 s | 104.47 s | 81.30 s | 72.94 s |
| app/cart | — | **29.24 s** | — | — | — | — |
| app/chat | 66.93 s | **32.06 s** | 308.33 s | 84.92 s | 77.35 s | 73.76 s |
| app/deep_links | 50.98 s | 30.59 s | 150.95 s | 44.92 s | 44.81 s | **25.68 s** |
| app/device | — | **54.30 s** | 591.51 s | 166.56 s | — | — |
| app/drag | — | **74.96 s** | — | 281.68 s | — | 269.41 s |
| app/feed | — | **39.22 s** | — | — | — | 364.91 s |
| app/gestures | 54.89 s | **16.73 s** | 235.60 s | 83.08 s | 65.78 s | 56.28 s |
| app/inputs | — | **56.14 s** | — | — | — | — |
| app/native | — | **40.21 s** | — | — | — | — |
| app/onboarding | — | **15.31 s** | — | 76.70 s | 99.86 s | 88.97 s |
| app/popups | — | **41.75 s** | 367.02 s | 127.65 s | 112.48 s | 84.98 s |
| app/profile | — | **79.74 s** | — | 338.29 s | 184.78 s | — |
| app/remember_me | — | **31.63 s** | 410.65 s | 190.42 s | 88.19 s | 107.47 s |
| app/scripting | — | **19.25 s** | 251.04 s | 73.65 s | 59.74 s | 49.93 s |
| app/selectors | — | **31.87 s** | 383.01 s | — | 106.11 s | 77.51 s |
| app/shop_checkout | — | **140.67 s** | — | — | — | — |
| app/sign_in | 61.72 s | **18.71 s** | 320.72 s | 95.80 s | 68.70 s | 77.80 s |
| app/timing | 74.57 s | **26.20 s** | 312.35 s | 102.86 s | 85.77 s | 82.09 s |
| app/Whole app suite (sum) | — | **863.73 s** | — | — | — | — |
| app/App flows passed | 35% | **98%** | 54% | 66% | 62% | 66% |
| tam/async_states | 38.74 s | **22.24 s** | 63.08 s | 40.54 s | 44.68 s | 27.17 s |
| tam/bottom_tabs | 28.18 s | **10.75 s** | 54.16 s | 34.03 s | 42.03 s | 22.90 s |
| tam/broken_accessibility | 17.19 s | **6.82 s** | 35.82 s | 24.53 s | 24.60 s | 19.77 s |
| tam/choice_controls | 31.36 s | **12.84 s** | 62.98 s | 35.46 s | 42.29 s | 23.71 s |
| tam/control_inventory | 46.03 s | **25.15 s** | 109.64 s | 50.68 s | 67.06 s | 43.24 s |
| tam/debounced_search | 27.70 s | **14.08 s** | 64.80 s | 38.84 s | 39.60 s | 29.73 s |
| tam/error_recovery | 26.37 s | **11.73 s** | 50.10 s | 33.24 s | 36.16 s | 22.96 s |
| tam/flattened_login | 32.44 s | **17.55 s** | 73.52 s | 43.06 s | 44.20 s | 37.34 s |
| tam/flattened_registration_form | 37.64 s | **22.31 s** | 88.46 s | 50.55 s | 52.87 s | 48.95 s |
| tam/gestures | 23.15 s | **9.63 s** | 50.58 s | 32.71 s | 39.52 s | — |
| tam/huge_virtualized_list | — | **45.39 s** | 265.24 s | 361.30 s | — | 172.34 s |
| tam/infinite_scroll_list | — | **24.79 s** | 104.82 s | 110.90 s | 80.53 s | 56.23 s |
| tam/login_form | 32.58 s | **18.84 s** | 79.55 s | 46.23 s | 47.94 s | 38.47 s |
| tam/modal_flow | 14.47 s | **5.94 s** | 34.53 s | 20.40 s | 23.90 s | — |
| tam/permission_prompt | 28.28 s | **15.85 s** | 51.61 s | 32.87 s | 37.76 s | — |
| tam/photo_picker | 28.81 s | **14.21 s** | 50.41 s | 35.62 s | 39.75 s | 24.88 s |
| tam/product_catalog | 17.40 s | **5.77 s** | 39.11 s | 23.19 s | 27.50 s | 15.55 s |
| tam/sequential_onboarding | 47.12 s | **26.17 s** | 99.25 s | — | 57.23 s | 48.70 s |
| tam/sticky_chrome_target | 32.25 s | **11.27 s** | — | 43.74 s | 46.47 s | 25.01 s |
| tam/text_input_variations | 20.61 s | **12.40 s** | 55.51 s | 30.75 s | 28.46 s | 28.18 s |
| tam/vision_only | 27.06 s | **9.91 s** | 53.56 s | 34.43 s | 40.85 s | — |
| tam/webview_accessibility | 31.39 s | **17.99 s** | 61.48 s | — | 39.18 s | 29.80 s |
| tam/Whole app suite (sum) | — | **361.64 s** | — | — | — | — |
| tam/App flows passed | 90% | **100%** | 95% | 83% | 95% | 83% |

</details>

### iOS (macOS runner)

![iOS (macOS runner)](docs/bench/ios-macos-runner.svg)

bench (iOS 26.2 simulator); GitHub macos-26 runner (Apple Silicon, 3 vCPU, 7 GB).

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 42 | 11 | 0 | 53 |
| [speedrun](https://github.com/hubastard/speedrun) | 15 | 25 | 6 | 46 |
| [argent](https://github.com/software-mansion/argent) | 2 | 3 | 15 | 20 |
| [e2e](https://github.com/tester-army/e2e) | 1 | 2 | 11 | 14 |
| [appium](https://github.com/appium/appium) | 1 | 0 | 3 | 4 |
| [maestro-runner](https://github.com/devicelab-dev/maestro-runner) | 0 | 4 | 12 | 16 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 0 | 1 | 2 | 3 |

![iOS (macOS runner): every scenario](docs/bench/ios-macos-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | maestro-runner | speedrun | virtuoso | maestro | appium | e2e | argent |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | 48.7 MB | 4.9 MB | **2.4 MB** | 396.3 MB | 122.1 MB | 41.6 MB | 239.5 MB |
| CLI start (--version) | 20 ms | 7 ms | **6 ms** | 3309 ms | 875 ms | 101 ms | 110 ms |
| Invalid flow reported | 20 ms | **4 ms** | 6 ms | 2920 ms | — | — | 349 ms |
| One-command flow (connect + run) | 10.48 s | 1.84 s | **1.04 s** | 38.91 s | 311.31 s | 14.96 s | 1.46 s |
| App launch | 14.67 s | 8.82 s | **5.61 s** | 70.02 s | 215.68 s | 22.09 s | 10.01 s |
| Navigation | 30.61 s | **18.05 s** | 19.46 s | 93.96 s | 339.13 s | 44.20 s | — |
| Scroll to element | 35.99 s | 16.98 s | **14.80 s** | 78.91 s | 304.85 s | 39.08 s | 21.65 s |
| Text input | 32.86 s | — | **16.05 s** | — | 287.90 s | 52.28 s | 40.35 s |
| Assertion burst | 26.30 s | 9.95 s | **7.04 s** | 102.56 s | 393.90 s | 35.10 s | 12.62 s |
| Repeated taps | 34.15 s | **16.32 s** | 28.21 s | 74.95 s | 308.28 s | 55.78 s | — |
| Whole suite (sum of medians) | 174.59 s | — | **91.16 s** | — | 1849.74 s | 248.53 s | — |
| Peak host memory | 29.8 MB | **20.9 MB** | **20.9 MB** | 221.9 MB | 193.1 MB | 138.2 MB | 87.4 MB |
| Host CPU time, whole suite | 25.56 s | 5.42 s | **1.43 s** | 151.98 s | 72.01 s | 16.28 s | 2.68 s |
| Runs passed | 97% | 83% | **100%** | 83% | **100%** | **100%** | 70% |
| Run-to-run variation | 16.3% (SD 4141 ms) | **6.1%** (SD 698 ms) | 12.6% (SD 1086 ms) | 11.3% (SD 9835 ms) | 13.3% (SD 38977 ms) | 16.6% (SD 5636 ms) | 11.6% (SD 2261 ms) |
| app/animations | — | 72.32 s | **54.52 s** | 614.82 s | 405.63 s | 137.92 s | — |
| app/appearance | — | **17.11 s** | **16.83 s** | 124.83 s | 255.92 s | 116.66 s | — |
| app/cart | — | 32.30 s | **29.87 s** | — | 427.72 s | 71.67 s | 37.46 s |
| app/chat | — | **23.54 s** | 26.44 s | — | 361.02 s | 85.74 s | — |
| app/deep_links | 44.99 s | **31.54 s** | 33.03 s | 127.38 s | 376.00 s | 39.12 s | — |
| app/device | — | 68.13 s | **45.04 s** | 220.33 s | — | — | — |
| app/drag | — | 54.35 s | **43.01 s** | — | 383.96 s | — | — |
| app/feed | — | 79.73 s | **73.28 s** | — | 438.39 s | — | 94.85 s |
| app/gestures | 34.00 s | **17.35 s** | 17.72 s | 120.19 s | 369.93 s | 30.65 s | — |
| app/inputs | — | — | **82.91 s** | — | — | — | — |
| app/native | — | **29.02 s** | **28.91 s** | — | 295.81 s | — | — |
| app/onboarding | — | 21.48 s | **18.63 s** | — | — | — | 53.07 s |
| app/popups | — | 37.34 s | 35.60 s | 121.87 s | 348.58 s | 63.89 s | **31.36 s** |
| app/profile | — | **43.30 s** | 47.35 s | — | — | 121.63 s | — |
| app/remember_me | 94.99 s | 58.24 s | **43.12 s** | 173.12 s | 531.28 s | — | — |
| app/scripting | 32.89 s | **18.56 s** | 20.87 s | 117.63 s | 377.07 s | 30.80 s | — |
| app/selectors | — | 38.13 s | **29.32 s** | — | — | — | — |
| app/shop_checkout | — | 89.22 s | **87.02 s** | — | — | 181.60 s | — |
| app/sign_in | 36.86 s | 30.70 s | **24.13 s** | 119.46 s | 364.79 s | — | — |
| app/timing | 36.67 s | **18.96 s** | 22.96 s | — | 330.36 s | 48.78 s | — |
| app/Whole app suite (sum) | — | — | **780.56 s** | — | — | — | — |
| app/App flows passed | 32% | 95% | **100%** | 42% | 61% | 50% | 29% |
| tam/async_states | 33.51 s | 21.02 s | 20.28 s | 77.59 s | — | 25.91 s | **15.71 s** |
| tam/bottom_tabs | 25.46 s | 10.14 s | **8.30 s** | 68.37 s | 312.82 s | 20.91 s | 8.96 s |
| tam/broken_accessibility | — | — | — | — | — | — | — |
| tam/choice_controls | 23.06 s | 10.14 s | **9.47 s** | 74.21 s | 297.26 s | 20.42 s | 11.55 s |
| tam/control_inventory | — | — | — | — | — | — | — |
| tam/debounced_search | 22.01 s | — | **12.32 s** | 69.54 s | — | 20.34 s | — |
| tam/error_recovery | 29.24 s | 12.85 s | **11.71 s** | 90.97 s | 324.31 s | 23.95 s | 15.47 s |
| tam/flattened_login | — | — | — | — | — | — | — |
| tam/flattened_registration_form | — | — | — | — | — | — | — |
| tam/gestures | — | 12.91 s | **11.34 s** | — | 304.90 s | — | 16.83 s |
| tam/huge_virtualized_list | 176.88 s | 65.48 s | **50.01 s** | 301.71 s | 538.28 s | 205.78 s | 112.55 s |
| tam/infinite_scroll_list | 57.20 s | 18.93 s | **15.63 s** | 100.64 s | 341.57 s | 44.50 s | 26.59 s |
| tam/login_form | 33.89 s | — | **14.00 s** | — | — | — | — |
| tam/modal_flow | 25.26 s | 11.43 s | **9.89 s** | 70.26 s | 280.88 s | 21.72 s | — |
| tam/permission_prompt | — | **15.25 s** | **15.00 s** | 62.85 s | 300.00 s | — | — |
| tam/photo_picker | 32.39 s | 18.49 s | **14.86 s** | 117.03 s | — | 38.35 s | — |
| tam/product_catalog | 23.01 s | **8.76 s** | **8.78 s** | 90.94 s | 255.61 s | 24.77 s | 10.98 s |
| tam/sequential_onboarding | 39.29 s | 25.46 s | **20.66 s** | — | — | 68.51 s | — |
| tam/sticky_chrome_target | 28.21 s | 11.59 s | **10.60 s** | 92.65 s | 336.13 s | 30.62 s | 14.17 s |
| tam/text_input_variations | 36.03 s | — | **14.59 s** | — | 292.57 s | 32.50 s | — |
| tam/vision_only | — | — | — | — | — | — | — |
| tam/webview_accessibility | — | — | — | — | — | — | — |
| tam/Whole app suite (sum) | — | — | — | — | — | — | — |
| tam/App flows passed | 63% | 61% | **72%** | 53% | 49% | 59% | 39% |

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
| [playwright](https://github.com/microsoft/playwright) | 8 | 40 | 38 | 86 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 6 | 64 | 36 | 106 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 6 | 18 | 44 | 68 |
| [e2e](https://github.com/tester-army/e2e) | 6 | 3 | 3 | 12 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 3 | 0 | 0 | 3 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 6 | 4 | 10 |

### Chrome (Linux runner)

![Chrome (Linux runner)](docs/bench/chrome-linux-runner.svg)

Chrome for Testing 158.0.8127.88, headless, 1280 x 800; GitHub Linux runner.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 41 | 0 | 0 | 41 |
| [playwright](https://github.com/microsoft/playwright) | 3 | 5 | 24 | 32 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 2 | 33 | 2 | 37 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 2 | 1 | 18 | 21 |
| [e2e](https://github.com/tester-army/e2e) | 2 | 1 | 0 | 3 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 1 | 0 | 0 | 1 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 2 | 1 | 3 |

![Chrome (Linux runner): every scenario](docs/bench/chrome-linux-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | maestro | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | **3.0 MB** | 396.3 MB | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 73.6 MB |
| CLI start (--version) | **1 ms** | 1098 ms | 247 ms | 103 ms | 72 ms | 23 ms | 24 ms |
| Peak host memory | **228.6 MB** | 298.2 MB | **228.6 MB** | 242.8 MB | 236.6 MB | 468.9 MB | 259.7 MB |
| Host CPU time, whole suite | **23.04 s** | 624.25 s | 39.39 s | 34.33 s | 48.60 s | 393.20 s | 150.05 s |
| Runs passed | **100%** | 59% | **100%** | **100%** | **100%** | 97% | **100%** |
| Run-to-run variation | 3.4% (SD 15 ms) | **1.0%** (SD 126 ms) | 2.9% (SD 29 ms) | 3.9% (SD 35 ms) | 2.9% (SD 30 ms) | 1.5% (SD 71 ms) | 18.6% (SD 573 ms) |
| aria_hidden_flow | **0.43 s** | 11.20 s | 1.04 s | 0.90 s | 1.02 s | 5.47 s | 4.44 s |
| async_states | **2.41 s** | — | 3.32 s | 2.88 s | 3.09 s | 7.53 s | 4.87 s |
| cart_totals | **0.33 s** | 10.48 s | 0.85 s | 0.79 s | 0.87 s | 4.19 s | 2.38 s |
| checkout_review | **0.30 s** | 8.07 s | 0.70 s | 0.65 s | 0.75 s | 3.55 s | 3.54 s |
| context_menu_trap | **0.39 s** | 17.24 s | 0.95 s | 0.89 s | 1.02 s | 4.78 s | 4.11 s |
| control_inventory | **1.07 s** | — | 2.16 s | 1.82 s | 2.46 s | 6.99 s | 3.90 s |
| date_picker | **0.46 s** | 20.05 s | 1.21 s | 1.00 s | 1.26 s | 5.79 s | 3.20 s |
| debounced_search | **1.65 s** | 13.14 s | 2.26 s | 2.09 s | 2.20 s | 6.60 s | 4.10 s |
| deferred_dialog | **1.26 s** | — | 2.09 s | 1.60 s | 1.88 s | — | 3.30 s |
| div_soup | **0.34 s** | 18.16 s | 0.93 s | 0.96 s | 0.92 s | 4.14 s | 2.38 s |
| filter_deep_link | **0.38 s** | 8.63 s | 0.85 s | 0.82 s | 0.88 s | 4.48 s | 2.46 s |
| gift_card_purchase | **0.46 s** | — | 1.09 s | 1.03 s | 1.18 s | 5.60 s | 3.27 s |
| iframe_form | **0.46 s** | — | 1.14 s | 0.97 s | 1.19 s | 5.58 s | 3.22 s |
| infinite_scroll | **2.49 s** | — | 3.33 s | 3.23 s | 3.35 s | 8.22 s | 5.63 s |
| kanban_board | **0.70 s** | 10.76 s | 1.03 s | 0.91 s | 1.68 s | 4.77 s | 2.53 s |
| login_form | **0.36 s** | 16.40 s | 0.77 s | 0.72 s | 0.82 s | 3.86 s | 2.10 s |
| lying_labels | **0.39 s** | 12.72 s | 0.91 s | 0.83 s | 0.98 s | 4.67 s | 2.54 s |
| native_dialogs | **0.45 s** | — | 1.04 s | 0.88 s | 0.99 s | 5.37 s | 2.84 s |
| new_tab_flow | **0.50 s** | — | 1.14 s | 1.02 s | 1.22 s | 5.62 s | 3.11 s |
| newsletter_signup | **0.45 s** | 15.12 s | 1.01 s | 0.95 s | 1.03 s | 5.48 s | 2.88 s |
| onboarding_wizard | **0.80 s** | — | 2.01 s | 1.60 s | 2.35 s | 7.74 s | 4.13 s |
| order_history | **0.32 s** | 11.18 s | 0.77 s | 0.67 s | 0.78 s | 3.77 s | 2.17 s |
| otp_auto_advance | **0.68 s** | — | 1.70 s | 1.14 s | 1.38 s | 5.01 s | 2.91 s |
| overlay_trap | **0.89 s** | 12.91 s | 1.83 s | 1.38 s | 1.42 s | 5.99 s | 3.26 s |
| playbook_cleanup | **0.50 s** | 18.77 s | 1.12 s | 1.04 s | 1.24 s | 5.74 s | 3.06 s |
| price_sorting | **0.38 s** | 8.65 s | 0.97 s | 0.84 s | 0.96 s | 5.32 s | 2.75 s |
| product_reviews | **0.32 s** | 7.38 s | 0.79 s | 0.70 s | 0.79 s | 4.22 s | 2.23 s |
| promo_storefront | **1.49 s** | 15.74 s | 2.10 s | 1.83 s | 1.88 s | 4.96 s | 3.25 s |
| saved_addresses | **0.37 s** | 10.59 s | 0.92 s | 0.93 s | 1.00 s | 4.59 s | 2.60 s |
| shadow_dom_form | **0.46 s** | — | 1.06 s | 0.96 s | 1.13 s | 5.56 s | 2.86 s |
| stale_dom | **0.44 s** | — | 1.10 s | 0.92 s | 1.08 s | 5.59 s | 3.04 s |
| sticky_chrome | **0.44 s** | — | 1.01 s | 0.88 s | 0.95 s | 5.33 s | 2.82 s |
| virtualized_table | **1.11 s** | — | 7.61 s | 14.21 s | 14.30 s | 50.46 s | 23.88 s |
| wishlist | **0.32 s** | 14.03 s | 0.85 s | 0.76 s | 0.88 s | 3.81 s | 2.21 s |
| Whole app suite (sum) | **23.83 s** | — | 51.64 s | 52.80 s | 58.90 s | — | 128.01 s |
| App flows passed | **100%** | 59% | **100%** | **100%** | **100%** | 97% | **100%** |

</details>

### Chrome (Windows runner)

![Chrome (Windows runner)](docs/bench/chrome-windows-runner.svg)

Chrome for Testing 158.0.8127.88, headless, 1280 x 800; GitHub Windows runner.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 41 | 0 | 0 | 41 |
| [playwright](https://github.com/microsoft/playwright) | 2 | 33 | 4 | 39 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 2 | 6 | 25 | 33 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 2 | 1 | 10 | 13 |
| [e2e](https://github.com/tester-army/e2e) | 2 | 1 | 2 | 5 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 1 | 0 | 0 | 1 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 2 | 2 | 4 |

![Chrome (Windows runner): every scenario](docs/bench/chrome-windows-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | maestro | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | **2.6 MB** | 396.3 MB | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 78.4 MB |
| CLI start (--version) | **6 ms** | 1401 ms | 305 ms | 159 ms | 115 ms | 40 ms | 39 ms |
| Peak host memory | **6.5 MB** | 267.1 MB | 96.0 MB | 58.5 MB | 51.3 MB | 36.4 MB | 38.2 MB |
| Host CPU time, whole suite | **50.59 s** | 812.08 s | 92.08 s | 89.14 s | 104.48 s | 787.25 s | 246.56 s |
| Runs passed | **100%** | 59% | **100%** | **100%** | **100%** | 97% | **100%** |
| Run-to-run variation | 11.6% (SD 109 ms) | **1.9%** (SD 358 ms) | 11.9% (SD 282 ms) | 12.0% (SD 279 ms) | 8.2% (SD 205 ms) | 3.5% (SD 336 ms) | 5.2% (SD 212 ms) |
| aria_hidden_flow | **0.67 s** | 14.50 s | 1.79 s | 2.38 s | 3.05 s | 8.85 s | 3.20 s |
| async_states | **2.63 s** | — | 3.55 s | 4.22 s | 4.55 s | 10.53 s | 4.99 s |
| cart_totals | **0.80 s** | 17.33 s | 2.00 s | 2.17 s | 2.23 s | 10.69 s | 4.04 s |
| checkout_review | **0.79 s** | 13.92 s | 1.85 s | 2.07 s | 2.02 s | 10.17 s | 3.77 s |
| context_menu_trap | **0.80 s** | 24.28 s | 1.81 s | 1.98 s | 2.11 s | 9.68 s | 3.82 s |
| control_inventory | **1.36 s** | — | 2.09 s | 2.35 s | 3.29 s | 8.52 s | 3.62 s |
| date_picker | **0.93 s** | 26.67 s | 2.13 s | 2.42 s | 2.49 s | 8.39 s | 3.41 s |
| debounced_search | **1.86 s** | 14.78 s | 2.41 s | 2.90 s | 3.24 s | 9.44 s | 4.15 s |
| deferred_dialog | **1.73 s** | — | 2.86 s | 2.59 s | 3.27 s | — | 4.87 s |
| div_soup | **0.77 s** | 28.28 s | 1.98 s | 2.17 s | 2.29 s | 10.48 s | 3.91 s |
| filter_deep_link | **0.75 s** | 12.92 s | 1.77 s | 1.91 s | 1.82 s | 9.52 s | 3.54 s |
| gift_card_purchase | **0.63 s** | — | 1.64 s | 1.86 s | 1.91 s | 6.99 s | 2.56 s |
| iframe_form | **0.87 s** | — | 2.05 s | 2.40 s | 2.35 s | 8.62 s | 3.46 s |
| infinite_scroll | **3.04 s** | — | 3.60 s | 4.51 s | 4.60 s | 11.52 s | 5.87 s |
| kanban_board | **1.14 s** | 17.09 s | 2.05 s | 2.18 s | 3.07 s | 11.09 s | 4.15 s |
| login_form | **0.83 s** | 25.34 s | 1.86 s | 2.07 s | 2.24 s | 10.40 s | 3.70 s |
| lying_labels | **0.75 s** | 19.69 s | 1.75 s | 1.95 s | 2.05 s | 9.87 s | 3.79 s |
| native_dialogs | **0.64 s** | — | 1.55 s | 1.80 s | 1.81 s | 6.53 s | 2.38 s |
| new_tab_flow | **0.82 s** | — | 1.72 s | 2.11 s | 2.02 s | 8.53 s | 3.34 s |
| newsletter_signup | **0.64 s** | 18.29 s | 1.86 s | 2.23 s | 2.17 s | 8.23 s | 2.89 s |
| onboarding_wizard | **1.40 s** | — | 2.82 s | 2.84 s | 4.69 s | 14.54 s | 6.32 s |
| order_history | **0.80 s** | 19.15 s | 1.89 s | 2.12 s | 2.14 s | 10.13 s | 3.69 s |
| otp_auto_advance | **1.04 s** | — | 2.21 s | 1.95 s | 2.28 s | 9.93 s | 3.97 s |
| overlay_trap | **1.05 s** | 14.00 s | 1.80 s | 1.95 s | 2.47 s | 7.16 s | 3.02 s |
| playbook_cleanup | **0.78 s** | 22.80 s | 1.72 s | 2.25 s | 2.29 s | 8.41 s | 3.28 s |
| price_sorting | **0.64 s** | 11.00 s | 1.66 s | 2.00 s | 2.29 s | 8.03 s | 2.77 s |
| product_reviews | **0.79 s** | 12.51 s | 2.00 s | 2.13 s | 2.19 s | 10.60 s | 3.73 s |
| promo_storefront | **1.91 s** | 23.79 s | 3.10 s | 2.94 s | 3.24 s | 11.20 s | 4.67 s |
| saved_addresses | **0.72 s** | 15.85 s | 1.75 s | 1.89 s | 1.94 s | 9.60 s | 3.69 s |
| shadow_dom_form | **0.58 s** | — | 1.55 s | 1.87 s | 1.90 s | 6.60 s | 2.52 s |
| stale_dom | **0.74 s** | — | 1.99 s | 2.17 s | 2.48 s | 8.24 s | 3.19 s |
| sticky_chrome | **0.58 s** | — | 1.82 s | 1.88 s | 1.85 s | 8.04 s | 2.86 s |
| virtualized_table | **3.88 s** | — | 8.30 s | 15.74 s | 16.58 s | 85.75 s | 25.98 s |
| wishlist | **0.76 s** | 22.08 s | 1.87 s | 2.12 s | 2.20 s | 10.18 s | 3.81 s |
| Whole app suite (sum) | **38.15 s** | — | 76.82 s | 92.14 s | 101.11 s | — | 148.98 s |
| App flows passed | **100%** | 59% | **100%** | **100%** | **100%** | 97% | **100%** |

</details>

### Chrome (macOS runner)

![Chrome (macOS runner)](docs/bench/chrome-macos-runner.svg)

Chrome for Testing 158.0.8127.88, headless, 1280 x 800; GitHub macOS runner.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 41 | 0 | 0 | 41 |
| [playwright](https://github.com/microsoft/playwright) | 3 | 2 | 10 | 15 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 2 | 25 | 9 | 36 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 2 | 16 | 16 | 34 |
| [e2e](https://github.com/tester-army/e2e) | 2 | 1 | 1 | 4 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 1 | 0 | 0 | 1 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 2 | 1 | 3 |

![Chrome (macOS runner): every scenario](docs/bench/chrome-macos-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | maestro | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | **2.4 MB** | 396.3 MB | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 66.6 MB |
| CLI start (--version) | **4 ms** | 1313 ms | 306 ms | 137 ms | 95 ms | 40 ms | 42 ms |
| Peak host memory | **180.9 MB** | 259.4 MB | **180.4 MB** | 190.9 MB | 186.8 MB | 453.0 MB | 221.2 MB |
| Host CPU time, whole suite | **55.46 s** | 632.86 s | 107.12 s | 106.99 s | 61.24 s | 313.42 s | 197.86 s |
| Runs passed | **100%** | 59% | **100%** | **100%** | **100%** | 97% | **100%** |
| Run-to-run variation | 20.5% (SD 306 ms) | **8.5%** (SD 2724 ms) | 17.6% (SD 515 ms) | 22.2% (SD 540 ms) | 18.5% (SD 428 ms) | 15.4% (SD 1493 ms) | 15.3% (SD 740 ms) |
| aria_hidden_flow | **1.61 s** | 23.16 s | 2.88 s | 2.14 s | 2.48 s | 10.75 s | 5.57 s |
| async_states | **3.58 s** | — | 5.63 s | 4.94 s | 4.68 s | 16.80 s | 8.75 s |
| cart_totals | **1.34 s** | 25.07 s | 3.77 s | 3.53 s | 2.64 s | 11.00 s | 4.35 s |
| checkout_review | **1.26 s** | 19.72 s | 3.01 s | 2.45 s | 2.37 s | 10.01 s | 4.70 s |
| context_menu_trap | **1.37 s** | 46.22 s | 2.92 s | 2.20 s | 2.34 s | 11.20 s | 5.35 s |
| control_inventory | **2.72 s** | — | 5.93 s | 4.04 s | 4.45 s | 13.59 s | 6.62 s |
| date_picker | **1.16 s** | 46.22 s | 4.45 s | 3.03 s | 2.97 s | 11.75 s | 5.54 s |
| debounced_search | **2.62 s** | 25.90 s | 3.45 s | 3.22 s | 3.47 s | 10.89 s | 5.91 s |
| deferred_dialog | **2.18 s** | — | 3.70 s | 2.93 s | 3.56 s | — | 6.00 s |
| div_soup | **1.51 s** | 50.19 s | 3.81 s | 3.30 s | 2.97 s | 13.12 s | 6.36 s |
| filter_deep_link | **1.21 s** | 15.74 s | 2.17 s | 1.82 s | 1.87 s | 8.30 s | 3.89 s |
| gift_card_purchase | **1.03 s** | — | 2.35 s | 1.89 s | 2.10 s | 8.17 s | 4.87 s |
| iframe_form | **1.07 s** | — | 2.33 s | 1.93 s | 2.35 s | 9.18 s | 5.08 s |
| infinite_scroll | **3.55 s** | — | 5.25 s | 4.87 s | 5.45 s | 9.79 s | 8.52 s |
| kanban_board | **1.60 s** | 20.55 s | 2.72 s | 2.47 s | 3.22 s | 8.72 s | 4.88 s |
| login_form | **1.06 s** | 45.69 s | 2.16 s | 1.88 s | 1.89 s | 8.24 s | 4.70 s |
| lying_labels | **0.76 s** | 21.15 s | 1.61 s | 1.42 s | 1.52 s | 6.22 s | 3.59 s |
| native_dialogs | **1.20 s** | — | 2.54 s | 1.95 s | 1.93 s | 7.84 s | 4.22 s |
| new_tab_flow | **1.15 s** | — | 2.55 s | 2.12 s | 2.61 s | 9.31 s | 5.17 s |
| newsletter_signup | **0.76 s** | 23.62 s | 1.41 s | 1.29 s | 1.21 s | 5.19 s | 3.09 s |
| onboarding_wizard | **2.08 s** | — | 5.66 s | 5.74 s | 4.51 s | 14.22 s | 9.73 s |
| order_history | **0.99 s** | 21.65 s | 1.73 s | 1.45 s | 1.43 s | 6.41 s | 3.68 s |
| otp_auto_advance | **1.09 s** | — | 2.41 s | 1.92 s | 1.91 s | 6.32 s | 3.77 s |
| overlay_trap | **1.63 s** | 22.99 s | 3.08 s | 2.35 s | 2.45 s | 8.66 s | 5.26 s |
| playbook_cleanup | **1.30 s** | 46.15 s | 2.50 s | 1.98 s | 2.18 s | 10.42 s | 4.90 s |
| price_sorting | **0.86 s** | 14.69 s | 1.85 s | 1.58 s | 1.70 s | 7.98 s | 3.65 s |
| product_reviews | **1.07 s** | 17.19 s | 1.87 s | 1.99 s | 1.71 s | 6.96 s | 4.18 s |
| promo_storefront | **2.32 s** | 48.44 s | 3.29 s | 2.90 s | 2.87 s | 7.96 s | 5.72 s |
| saved_addresses | **0.86 s** | 18.28 s | 1.64 s | 1.84 s | 1.56 s | 6.23 s | 3.68 s |
| shadow_dom_form | **1.11 s** | — | 2.22 s | 1.95 s | 2.43 s | 8.39 s | 4.72 s |
| stale_dom | **1.11 s** | — | 2.57 s | 2.27 s | 2.43 s | 8.89 s | 4.94 s |
| sticky_chrome | **1.13 s** | — | 2.57 s | 1.66 s | 1.78 s | 8.00 s | 4.16 s |
| virtualized_table | **5.59 s** | — | 39.00 s | 44.27 s | 45.96 s | 48.49 s | 78.46 s |
| wishlist | **0.84 s** | 43.29 s | 2.35 s | 2.12 s | 1.90 s | 6.73 s | 3.96 s |
| Whole app suite (sum) | **54.73 s** | — | 137.36 s | 127.39 s | 130.86 s | — | 247.96 s |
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
| [virtuoso](https://github.com/marksmayo/virtuoso) | 158 | 6 | 0 | 164 |
| [playwright](https://github.com/microsoft/playwright) | 22 | 66 | 47 | 135 |
| [e2e](https://github.com/tester-army/e2e) | 7 | 2 | 4 | 13 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 4 | 72 | 38 | 114 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 2 | 0 | 1 | 3 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 1 | 8 | 63 | 72 |
| [appium](https://github.com/appium/appium) | 1 | 1 | 1 | 3 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 5 | 3 | 8 |

### Chrome as a Pixel 7 (Linux runner)

![Chrome as a Pixel 7 (Linux runner)](docs/bench/chrome-as-a-pixel-7-linux-runner.svg)

Chrome for Testing 158.0.8127.88, headless, emulating a pixel-7; GitHub Linux runner.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 41 | 0 | 0 | 41 |
| [playwright](https://github.com/microsoft/playwright) | 3 | 3 | 26 | 32 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 2 | 35 | 1 | 38 |
| [e2e](https://github.com/tester-army/e2e) | 2 | 1 | 0 | 3 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 1 | 0 | 0 | 1 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 2 | 11 | 13 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 2 | 1 | 3 |

![Chrome as a Pixel 7 (Linux runner): every scenario](docs/bench/chrome-as-a-pixel-7-linux-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | maestro | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | **3.0 MB** | 396.3 MB | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 73.6 MB |
| CLI start (--version) | **1 ms** | 1042 ms | 246 ms | 102 ms | 73 ms | 22 ms | 22 ms |
| Peak host memory | **224.9 MB** | 298.9 MB | **227.9 MB** | 243.2 MB | 237.7 MB | 468.8 MB | 263.2 MB |
| Host CPU time, whole suite | **23.22 s** | 560.27 s | 35.05 s | 30.44 s | 43.25 s | 345.25 s | 131.67 s |
| Runs passed | **100%** | 56% | **100%** | **100%** | 96% | 97% | **100%** |
| Run-to-run variation | 3.2% (SD 12 ms) | **0.7%** (SD 94 ms) | 2.6% (SD 23 ms) | 3.0% (SD 23 ms) | 1.9% (SD 21 ms) | 1.3% (SD 57 ms) | 23.6% (SD 670 ms) |
| aria_hidden_flow | **0.30 s** | 9.73 s | 0.78 s | 0.67 s | 0.88 s | 4.01 s | 2.25 s |
| async_states | **2.41 s** | — | 3.33 s | 2.89 s | 3.21 s | 7.55 s | 4.94 s |
| cart_totals | **0.30 s** | 9.80 s | 0.72 s | 0.73 s | 0.86 s | 3.55 s | 2.04 s |
| checkout_review | **0.29 s** | 8.14 s | 0.71 s | 0.61 s | 0.73 s | 3.71 s | 3.52 s |
| context_menu_trap | **0.36 s** | 16.33 s | 0.80 s | 0.78 s | 1.05 s | 4.05 s | 2.23 s |
| control_inventory | **1.00 s** | — | 2.06 s | 1.72 s | — | 6.35 s | 3.62 s |
| date_picker | **0.36 s** | 18.91 s | 0.95 s | 0.81 s | 1.37 s | 4.47 s | 2.61 s |
| debounced_search | **1.64 s** | 12.92 s | 2.27 s | 2.09 s | 2.28 s | 6.61 s | 4.18 s |
| deferred_dialog | **1.20 s** | — | 1.95 s | 1.51 s | 1.77 s | — | 2.95 s |
| div_soup | **0.32 s** | 18.27 s | 0.92 s | 0.91 s | 1.26 s | 4.20 s | 2.36 s |
| filter_deep_link | **0.32 s** | 7.82 s | 0.71 s | 0.68 s | 0.74 s | 3.77 s | 2.01 s |
| gift_card_purchase | **0.40 s** | — | 1.00 s | 0.93 s | 1.15 s | 5.07 s | 2.70 s |
| iframe_form | **0.36 s** | — | 0.89 s | 0.77 s | 1.18 s | 4.26 s | 2.39 s |
| infinite_scroll | **2.49 s** | — | 3.33 s | 3.17 s | 3.17 s | 8.20 s | 5.71 s |
| kanban_board | **0.62 s** | — | 0.89 s | 0.82 s | 2.19 s | 3.98 s | 2.15 s |
| login_form | **0.36 s** | 16.96 s | 0.82 s | 0.73 s | 0.98 s | 4.19 s | 2.22 s |
| lying_labels | **0.33 s** | 11.54 s | 0.73 s | 0.67 s | 0.89 s | 3.84 s | 2.06 s |
| native_dialogs | **0.39 s** | — | 0.93 s | 0.76 s | 0.89 s | 4.81 s | 2.57 s |
| new_tab_flow | **0.38 s** | — | 0.87 s | 0.80 s | 1.05 s | 4.24 s | 3.79 s |
| newsletter_signup | **0.44 s** | 15.19 s | 1.02 s | 0.97 s | 1.13 s | 5.51 s | 2.92 s |
| onboarding_wizard | **0.72 s** | — | 1.85 s | 1.49 s | 4.10 s | 6.86 s | 3.79 s |
| order_history | **0.31 s** | 11.47 s | 0.79 s | 0.63 s | 0.94 s | 3.93 s | 2.17 s |
| otp_auto_advance | **0.64 s** | — | 1.48 s | 0.97 s | 1.18 s | 4.03 s | 2.33 s |
| overlay_trap | **0.84 s** | 12.18 s | 1.73 s | 1.27 s | 1.46 s | 5.32 s | 2.95 s |
| playbook_cleanup | **0.38 s** | 17.41 s | 0.91 s | 0.86 s | 1.15 s | 4.41 s | 2.29 s |
| price_sorting | **0.38 s** | 8.60 s | 0.98 s | 0.88 s | 0.95 s | 5.36 s | 2.90 s |
| product_reviews | **0.27 s** | 6.66 s | 0.66 s | 0.61 s | 0.69 s | 3.51 s | 1.92 s |
| promo_storefront | **1.47 s** | 15.67 s | 2.07 s | 1.76 s | 2.01 s | 4.90 s | 3.13 s |
| saved_addresses | **0.31 s** | 9.48 s | 0.75 s | 0.73 s | 0.87 s | 3.73 s | 2.10 s |
| shadow_dom_form | **0.41 s** | — | 0.95 s | 0.82 s | 1.23 s | 4.94 s | 2.59 s |
| stale_dom | **0.34 s** | — | 0.89 s | 0.77 s | 1.08 s | 4.40 s | 2.40 s |
| sticky_chrome | **0.43 s** | — | 0.99 s | 0.90 s | 0.99 s | 5.33 s | 2.96 s |
| virtualized_table | **1.01 s** | — | 10.82 s | 10.77 s | 2.60 s | 44.32 s | 19.72 s |
| wishlist | **0.31 s** | 14.23 s | 0.84 s | 0.71 s | 1.05 s | 3.97 s | 2.18 s |
| Whole app suite (sum) | **22.11 s** | — | 51.38 s | 46.19 s | — | — | 112.64 s |
| App flows passed | **100%** | 56% | **100%** | **100%** | 96% | 97% | **100%** |

</details>

### Chrome as a Pixel 7 (Windows runner)

![Chrome as a Pixel 7 (Windows runner)](docs/bench/chrome-as-a-pixel-7-windows-runner.svg)

Chrome for Testing 158.0.8127.88, headless, emulating a pixel-7; GitHub Windows runner.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 41 | 0 | 0 | 41 |
| [e2e](https://github.com/tester-army/e2e) | 3 | 0 | 2 | 5 |
| [playwright](https://github.com/microsoft/playwright) | 2 | 32 | 5 | 39 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 2 | 6 | 26 | 34 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 2 | 1 | 3 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 1 | 5 | 6 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 0 | 0 | 1 | 1 |

![Chrome as a Pixel 7 (Windows runner): every scenario](docs/bench/chrome-as-a-pixel-7-windows-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | maestro | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | **2.6 MB** | 396.3 MB | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 78.4 MB |
| CLI start (--version) | **5 ms** | 1713 ms | 377 ms | 217 ms | 146 ms | 46 ms | 47 ms |
| Peak host memory | **6.5 MB** | 266.1 MB | 97.2 MB | 58.8 MB | 51.5 MB | 36.5 MB | 38.3 MB |
| Host CPU time, whole suite | **52.72 s** | 865.30 s | 97.95 s | 93.06 s | 104.75 s | 793.25 s | 250.67 s |
| Runs passed | **100%** | 59% | **100%** | **100%** | 95% | 97% | **100%** |
| Run-to-run variation | 14.5% (SD 187 ms) | 7.1% (SD 1639 ms) | 13.6% (SD 401 ms) | 11.4% (SD 292 ms) | 6.9% (SD 220 ms) | 8.9% (SD 1097 ms) | **4.9%** (SD 194 ms) |
| aria_hidden_flow | **0.75 s** | 15.46 s | 1.77 s | 2.05 s | 2.13 s | 9.74 s | 3.64 s |
| async_states | **2.68 s** | — | 3.53 s | 3.96 s | 5.83 s | 10.96 s | 4.95 s |
| cart_totals | **0.91 s** | 18.57 s | 2.76 s | 2.70 s | 4.00 s | 10.68 s | 3.49 s |
| checkout_review | **0.73 s** | 13.78 s | 1.75 s | 2.12 s | 2.00 s | 10.16 s | 3.82 s |
| context_menu_trap | **0.88 s** | 24.42 s | 1.92 s | 2.10 s | 2.39 s | 10.45 s | 4.05 s |
| control_inventory | **1.60 s** | — | 2.70 s | 2.95 s | — | 12.80 s | 5.00 s |
| date_picker | **0.77 s** | 27.96 s | 1.98 s | 2.10 s | 2.75 s | 10.06 s | 4.02 s |
| debounced_search | **1.79 s** | 14.59 s | 2.42 s | 2.83 s | 3.29 s | 9.28 s | 4.15 s |
| deferred_dialog | **1.93 s** | — | 2.98 s | 3.63 s | 4.68 s | — | 4.36 s |
| div_soup | **0.78 s** | 27.96 s | 2.09 s | 2.07 s | 2.64 s | 10.37 s | 4.11 s |
| filter_deep_link | **0.80 s** | 13.20 s | 1.85 s | 2.15 s | 2.07 s | 10.39 s | 3.82 s |
| gift_card_purchase | **0.95 s** | — | 2.33 s | 2.56 s | 2.99 s | 11.28 s | 3.96 s |
| iframe_form | **0.78 s** | — | 1.79 s | 1.94 s | 2.48 s | 10.04 s | 4.07 s |
| infinite_scroll | **2.78 s** | — | 3.50 s | 3.98 s | 4.07 s | 10.93 s | 5.64 s |
| kanban_board | **1.13 s** | 15.68 s | 2.42 s | 2.78 s | 5.02 s | 10.51 s | 3.79 s |
| login_form | **0.77 s** | 25.46 s | 1.75 s | 1.96 s | 2.25 s | 10.38 s | 3.91 s |
| lying_labels | **0.80 s** | 19.50 s | 1.97 s | 2.07 s | 2.30 s | 10.16 s | 3.84 s |
| native_dialogs | **0.94 s** | — | 2.29 s | 2.64 s | 2.56 s | 10.78 s | 3.63 s |
| new_tab_flow | **0.81 s** | — | 1.92 s | 1.99 s | 2.27 s | 9.87 s | 3.82 s |
| newsletter_signup | **0.67 s** | 18.09 s | 1.63 s | 1.95 s | 1.87 s | 8.07 s | 2.89 s |
| onboarding_wizard | **1.70 s** | — | 3.72 s | 4.46 s | 8.01 s | 14.24 s | 6.19 s |
| order_history | **0.77 s** | 18.74 s | 1.74 s | 1.98 s | 2.22 s | 10.16 s | 3.87 s |
| otp_auto_advance | **1.09 s** | — | 2.27 s | 2.13 s | 2.54 s | 10.62 s | 4.16 s |
| overlay_trap | **1.36 s** | 19.67 s | 2.99 s | 2.68 s | 3.20 s | 11.29 s | 4.21 s |
| playbook_cleanup | **0.78 s** | 25.08 s | 1.82 s | 1.92 s | 2.35 s | 9.91 s | 3.78 s |
| price_sorting | **0.63 s** | 10.52 s | 1.62 s | 1.95 s | 1.92 s | 8.14 s | 2.77 s |
| product_reviews | **0.99 s** | 13.25 s | 2.57 s | 3.14 s | 3.72 s | 10.64 s | 3.93 s |
| promo_storefront | **1.94 s** | 23.37 s | 2.98 s | 2.59 s | 3.17 s | 11.16 s | 4.87 s |
| saved_addresses | **0.80 s** | 16.60 s | 1.99 s | 2.09 s | 2.22 s | 10.31 s | 3.88 s |
| shadow_dom_form | **0.93 s** | — | 2.32 s | 2.71 s | 3.11 s | 11.10 s | 3.78 s |
| stale_dom | **0.76 s** | — | 1.85 s | 1.91 s | 2.17 s | 9.80 s | 3.73 s |
| sticky_chrome | **0.73 s** | — | 1.75 s | 2.07 s | 2.17 s | 7.97 s | 3.10 s |
| virtualized_table | **4.12 s** | — | 11.51 s | 12.11 s | — | 73.00 s | 25.54 s |
| wishlist | **0.76 s** | 22.15 s | 1.78 s | 2.01 s | 2.37 s | 10.22 s | 3.99 s |
| Whole app suite (sum) | **40.61 s** | — | 86.28 s | 94.25 s | — | — | 158.76 s |
| App flows passed | **100%** | 59% | **100%** | **100%** | 95% | 97% | **100%** |

</details>

### Chrome as a Pixel 7 (macOS runner)

![Chrome as a Pixel 7 (macOS runner)](docs/bench/chrome-as-a-pixel-7-macos-runner.svg)

Chrome for Testing 158.0.8127.88, headless, emulating a pixel-7; GitHub macOS runner.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 41 | 0 | 0 | 41 |
| [playwright](https://github.com/microsoft/playwright) | 2 | 7 | 16 | 25 |
| [e2e](https://github.com/tester-army/e2e) | 2 | 1 | 2 | 5 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 1 | 0 | 0 | 1 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 0 | 31 | 4 | 35 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 3 | 15 | 18 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 1 | 1 | 2 |

![Chrome as a Pixel 7 (macOS runner): every scenario](docs/bench/chrome-as-a-pixel-7-macos-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | maestro | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | **2.4 MB** | 396.3 MB | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 66.6 MB |
| CLI start (--version) | **4 ms** | 905 ms | 266 ms | 109 ms | 81 ms | 34 ms | 36 ms |
| Peak host memory | **177.1 MB** | 266.8 MB | 181.0 MB | 191.5 MB | 188.0 MB | 452.8 MB | 221.1 MB |
| Host CPU time, whole suite | **58.69 s** | 634.57 s | 105.37 s | 105.03 s | 162.27 s | 309.14 s | 189.35 s |
| Runs passed | **100%** | 56% | **100%** | 97% | 96% | 97% | **100%** |
| Run-to-run variation | 18.9% (SD 250 ms) | **9.5%** (SD 3195 ms) | 16.7% (SD 488 ms) | 17.7% (SD 447 ms) | 14.8% (SD 424 ms) | 15.1% (SD 1565 ms) | 12.8% (SD 619 ms) |
| aria_hidden_flow | **1.38 s** | 23.78 s | 2.84 s | 2.26 s | 2.66 s | 13.39 s | 5.55 s |
| async_states | **2.66 s** | — | 3.40 s | 3.04 s | 3.32 s | 6.16 s | 4.23 s |
| cart_totals | **1.84 s** | 24.01 s | 3.37 s | 2.22 s | 2.33 s | 12.13 s | 4.88 s |
| checkout_review | **1.37 s** | 20.91 s | 2.73 s | 2.27 s | 2.91 s | 12.53 s | 4.82 s |
| context_menu_trap | **1.19 s** | 46.43 s | 2.98 s | 2.20 s | 2.71 s | 11.34 s | 4.66 s |
| control_inventory | **2.24 s** | — | 5.69 s | — | 7.16 s | 12.08 s | 7.43 s |
| date_picker | **1.19 s** | 46.62 s | 4.49 s | 2.87 s | 3.88 s | 12.48 s | 5.54 s |
| debounced_search | **1.81 s** | 16.99 s | 2.32 s | 2.17 s | 2.60 s | 5.01 s | 3.35 s |
| deferred_dialog | **1.79 s** | — | 3.00 s | 2.23 s | 3.10 s | — | 4.30 s |
| div_soup | **1.17 s** | 46.48 s | 3.56 s | 3.85 s | 4.46 s | 13.20 s | 5.72 s |
| filter_deep_link | **1.20 s** | 19.36 s | 2.63 s | 2.10 s | 2.13 s | 11.26 s | 4.99 s |
| gift_card_purchase | **1.16 s** | — | 2.42 s | 2.01 s | 2.70 s | 9.02 s | 4.60 s |
| iframe_form | **1.05 s** | — | 2.76 s | 2.52 s | 3.38 s | 9.34 s | 5.06 s |
| infinite_scroll | **2.95 s** | — | 4.66 s | 4.39 s | 3.53 s | 6.17 s | 6.47 s |
| kanban_board | **1.10 s** | — | 2.28 s | 1.89 s | 4.98 s | 5.57 s | 3.70 s |
| login_form | **1.19 s** | 45.84 s | 2.68 s | 2.11 s | 2.82 s | 10.03 s | 4.91 s |
| lying_labels | **1.20 s** | 26.49 s | 3.02 s | 2.41 s | 2.75 s | 10.79 s | 5.06 s |
| native_dialogs | **1.24 s** | — | 2.83 s | 2.34 s | 2.42 s | 9.94 s | 5.23 s |
| new_tab_flow | **0.95 s** | — | 2.64 s | 2.06 s | 2.72 s | 8.86 s | 4.52 s |
| newsletter_signup | **0.64 s** | 21.44 s | 1.09 s | 0.83 s | 1.20 s | 3.35 s | 1.85 s |
| onboarding_wizard | **2.33 s** | — | 6.13 s | 5.66 s | 11.66 s | 13.63 s | 9.71 s |
| order_history | **1.07 s** | 22.46 s | 2.45 s | 2.01 s | 2.60 s | 8.72 s | 4.25 s |
| otp_auto_advance | **1.59 s** | — | 2.50 s | 2.14 s | 2.39 s | 8.41 s | 5.12 s |
| overlay_trap | **1.47 s** | 20.72 s | 2.35 s | 2.18 s | 2.61 s | 7.70 s | 3.92 s |
| playbook_cleanup | **1.20 s** | 46.85 s | 3.16 s | 2.24 s | 2.77 s | 9.68 s | 5.13 s |
| price_sorting | **0.45 s** | 10.15 s | 1.03 s | 0.83 s | 0.84 s | 3.13 s | 1.73 s |
| product_reviews | **1.08 s** | 15.52 s | 2.42 s | 1.99 s | 2.15 s | 8.66 s | 4.88 s |
| promo_storefront | **2.39 s** | 46.27 s | 3.40 s | 2.65 s | 3.04 s | 9.39 s | 5.94 s |
| saved_addresses | **1.01 s** | 21.63 s | 2.72 s | 2.49 s | 2.96 s | 8.83 s | 4.23 s |
| shadow_dom_form | **0.89 s** | — | 1.83 s | 1.58 s | 2.17 s | 6.98 s | 3.60 s |
| stale_dom | **1.20 s** | — | 3.17 s | 2.61 s | — | 12.00 s | 6.05 s |
| sticky_chrome | **0.61 s** | — | 1.01 s | 0.82 s | 0.94 s | 3.22 s | 1.86 s |
| virtualized_table | **5.58 s** | — | 39.67 s | 44.13 s | — | 52.30 s | 78.46 s |
| wishlist | **1.08 s** | 42.82 s | 2.27 s | 2.04 s | 2.74 s | 6.20 s | 4.88 s |
| Whole app suite (sum) | **51.25 s** | — | 135.53 s | — | — | — | 236.63 s |
| App flows passed | **100%** | 56% | **100%** | 97% | 96% | 97% | **100%** |

</details>

### Chrome on a Pixel 7 emulator (Linux runner)

![Chrome on a Pixel 7 emulator (Linux runner)](docs/bench/chrome-on-a-pixel-7-emulator-linux-runner.svg)

Chromium on a Pixel 7 emulator (API 36, Google APIs): Chromium 159.0.8154.0 (org.chromium.chrome); GitHub ubuntu-latest runner (4 vCPU, 16 GB), Android emulator on KVM.

Not measured: maestro, which reads the page through Android's accessibility tree: from Chrome 158 an ordinary tab builds that tree only while an accessibility service runs, and Maestro's driver (its UiAutomation) suppresses every accessibility service while it is connected, so it sees no page.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 35 | 6 | 0 | 41 |
| [playwright](https://github.com/microsoft/playwright) | 15 | 24 | 0 | 39 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 1 | 2 | 32 | 35 |
| [appium](https://github.com/appium/appium) | 1 | 1 | 1 | 3 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 0 | 0 | 7 | 7 |

![Chrome on a Pixel 7 emulator (Linux runner): every scenario](docs/bench/chrome-on-a-pixel-7-emulator-linux-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | playwright | puppeteer | selenium | appium |
|---|---:|---:|---:|---:|---:|
| Install size | **3.0 MB** | 14.0 MB | 27.2 MB | 25.7 MB | 147.7 MB |
| CLI start (--version) | **2 ms** | 437 ms | 181 ms | 119 ms | 110 ms |
| Peak host memory | **5.4 MB** | 139.9 MB | 84.2 MB | 70.9 MB | 210.3 MB |
| Host CPU time, whole suite | **1.65 s** | 34.73 s | 21.85 s | 20.24 s | 121.16 s |
| Runs passed | **100%** | **100%** | 94% | 72% | 68% |
| Run-to-run variation | 12.2% (SD 1015 ms) | **9.3%** (SD 829 ms) | 11.6% (SD 2484 ms) | **9.5%** (SD 1124 ms) | **9.4%** (SD 1592 ms) |
| aria_hidden_flow | **8.50 s** | 8.72 s | 18.37 s | — | 14.50 s |
| async_states | **8.13 s** | 10.08 s | 20.89 s | 12.44 s | 16.58 s |
| cart_totals | **8.53 s** | 9.06 s | 19.58 s | 12.37 s | 14.84 s |
| checkout_review | **7.04 s** | 7.19 s | 13.11 s | 8.85 s | 13.19 s |
| context_menu_trap | **8.67 s** | 8.99 s | 23.42 s | 12.81 s | — |
| control_inventory | **9.75 s** | 10.07 s | 28.24 s | — | — |
| date_picker | **9.63 s** | 9.86 s | 26.33 s | 14.42 s | 21.30 s |
| debounced_search | **9.86 s** | 10.09 s | 20.06 s | 12.54 s | 18.17 s |
| deferred_dialog | **8.94 s** | 9.56 s | 14.91 s | — | — |
| div_soup | **9.64 s** | **9.74 s** | 30.98 s | 15.12 s | 22.67 s |
| filter_deep_link | **7.29 s** | **7.34 s** | 13.08 s | 8.46 s | 13.12 s |
| gift_card_purchase | 9.29 s | **8.99 s** | 25.38 s | 12.90 s | 17.96 s |
| iframe_form | **8.05 s** | 8.45 s | 20.87 s | 12.51 s | 17.13 s |
| infinite_scroll | 12.67 s | **12.16 s** | 29.09 s | 16.98 s | 22.97 s |
| kanban_board | 8.13 s | **7.60 s** | 22.02 s | — | — |
| login_form | 7.79 s | **7.54 s** | 24.08 s | 11.28 s | 15.58 s |
| lying_labels | **7.64 s** | 8.09 s | 18.11 s | 10.33 s | — |
| native_dialogs | **8.33 s** | 9.07 s | 16.57 s | 12.70 s | 15.87 s |
| new_tab_flow | **8.46 s** | 9.21 s | 21.71 s | 12.85 s | 15.68 s |
| newsletter_signup | **8.06 s** | 8.68 s | 24.40 s | 11.81 s | 13.68 s |
| onboarding_wizard | **12.50 s** | **12.34 s** | 84.37 s | 33.35 s | 38.20 s |
| order_history | **8.18 s** | 8.56 s | 17.24 s | 11.12 s | 17.01 s |
| otp_auto_advance | **7.99 s** | 8.34 s | 17.28 s | 10.07 s | 15.50 s |
| overlay_trap | **8.87 s** | 9.06 s | 18.48 s | 12.63 s | 17.89 s |
| playbook_cleanup | **8.57 s** | 8.82 s | 26.31 s | 12.38 s | 18.37 s |
| price_sorting | **5.31 s** | 8.16 s | 13.56 s | 9.56 s | 13.16 s |
| product_reviews | **6.02 s** | 9.17 s | 16.99 s | 11.28 s | 16.46 s |
| promo_storefront | **7.84 s** | 8.46 s | 19.61 s | 10.94 s | — |
| saved_addresses | **8.43 s** | **8.46 s** | 18.78 s | 11.71 s | — |
| shadow_dom_form | **8.14 s** | **8.09 s** | 18.53 s | 11.90 s | 16.07 s |
| stale_dom | 9.41 s | **8.97 s** | — | 12.60 s | 17.84 s |
| sticky_chrome | **7.23 s** | 7.56 s | 13.90 s | 10.05 s | — |
| virtualized_table | 68.60 s | **51.95 s** | — | 83.95 s | 88.69 s |
| wishlist | **7.91 s** | 8.46 s | 21.07 s | 11.56 s | 13.99 s |
| Whole app suite (sum) | **349.39 s** | **346.90 s** | — | — | — |
| App flows passed | **100%** | **100%** | 94% | 72% | 68% |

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

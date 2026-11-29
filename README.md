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
| [virtuoso](https://github.com/marksmayo/virtuoso) | 204 | 11 | 4 | 219 |
| [speedrun](https://github.com/hubastard/speedrun) | 43 | 75 | 7 | 125 |
| [maestro-runner](https://github.com/devicelab-dev/maestro-runner) | 37 | 27 | 56 | 120 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 27 | 4 | 10 | 41 |
| [argent](https://github.com/software-mansion/argent) | 9 | 30 | 32 | 71 |
| [e2e](https://github.com/tester-army/e2e) | 3 | 11 | 45 | 59 |
| [appium](https://github.com/appium/appium) | 2 | 4 | 20 | 26 |

**Performance**

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 159 | 11 | 4 | 174 |
| [speedrun](https://github.com/hubastard/speedrun) | 21 | 74 | 5 | 100 |
| [argent](https://github.com/software-mansion/argent) | 9 | 30 | 32 | 71 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 4 | 1 | 6 | 11 |
| [e2e](https://github.com/tester-army/e2e) | 3 | 11 | 45 | 59 |
| [maestro-runner](https://github.com/devicelab-dev/maestro-runner) | 2 | 26 | 53 | 81 |
| [appium](https://github.com/appium/appium) | 2 | 4 | 20 | 26 |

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
| [virtuoso](https://github.com/marksmayo/virtuoso) | 41 | 9 | 3 | 53 |
| [speedrun](https://github.com/hubastard/speedrun) | 16 | 23 | 4 | 43 |
| [argent](https://github.com/software-mansion/argent) | 3 | 4 | 10 | 17 |
| [maestro-runner](https://github.com/devicelab-dev/maestro-runner) | 1 | 4 | 13 | 18 |
| [e2e](https://github.com/tester-army/e2e) | 1 | 4 | 12 | 17 |
| [appium](https://github.com/appium/appium) | 1 | 0 | 4 | 5 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 0 | 0 | 3 | 3 |

![iOS (macOS runner): every scenario](docs/bench/ios-macos-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | maestro-runner | speedrun | virtuoso | maestro | appium | e2e | argent |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | 48.7 MB | 4.9 MB | **2.3 MB** | 396.3 MB | 122.1 MB | 41.6 MB | 239.1 MB |
| CLI start (--version) | 10 ms | **3 ms** | **3 ms** | 1397 ms | 376 ms | 33 ms | 35 ms |
| Invalid flow reported | 18 ms | 7 ms | **6 ms** | 2266 ms | — | — | 228 ms |
| One-command flow (connect + run) | 5.36 s | **1.30 s** | 1.73 s | 42.05 s | 288.99 s | 16.68 s | 1.38 s |
| App launch | 7.75 s | 9.66 s | **5.38 s** | 45.35 s | 210.86 s | 18.90 s | 7.22 s |
| Navigation | — | **15.94 s** | 16.63 s | 54.85 s | 233.59 s | 28.40 s | — |
| Scroll to element | 26.24 s | 15.78 s | **11.97 s** | 68.20 s | 260.15 s | 32.30 s | 17.40 s |
| Text input | 25.46 s | — | **15.49 s** | — | 295.51 s | 54.17 s | 42.49 s |
| Assertion burst | 16.15 s | 9.41 s | **5.40 s** | 66.71 s | 280.65 s | 25.09 s | 11.03 s |
| Repeated taps | 30.01 s | **15.82 s** | 25.06 s | 101.92 s | 251.29 s | 47.97 s | 39.77 s |
| Whole suite (sum of medians) | — | — | **79.94 s** | — | 1532.05 s | 206.82 s | — |
| Peak host memory | 29.9 MB | **20.8 MB** | **20.9 MB** | 225.1 MB | 192.5 MB | 138.2 MB | 87.3 MB |
| Host CPU time, whole suite | 19.18 s | 5.57 s | **1.24 s** | 125.22 s | 60.42 s | 13.45 s | 2.28 s |
| Runs passed | 83% | 83% | 93% | 83% | **100%** | **100%** | 80% |
| Run-to-run variation | **7.1%** (SD 1538 ms) | 10.6% (SD 1220 ms) | 12.4% (SD 1596 ms) | 10.3% (SD 7077 ms) | 10.7% (SD 26222 ms) | 9.8% (SD 3054 ms) | 13.9% (SD 2751 ms) |
| app/animations | 152.39 s | 72.28 s | **49.89 s** | 522.57 s | 281.28 s | 90.77 s | — |
| app/appearance | — | **14.92 s** | 18.54 s | 147.13 s | 353.46 s | 123.74 s | — |
| app/cart | — | 36.07 s | **32.40 s** | — | 406.36 s | 67.86 s | 38.81 s |
| app/chat | — | 29.91 s | **28.75 s** | — | 352.67 s | 80.15 s | — |
| app/deep_links | 43.41 s | **31.43 s** | 33.02 s | 108.54 s | 356.94 s | 32.30 s | — |
| app/device | — | 68.06 s | **41.79 s** | 184.85 s | — | — | — |
| app/drag | — | 56.27 s | **42.19 s** | — | 343.41 s | — | — |
| app/feed | — | 86.50 s | **75.81 s** | — | 422.45 s | — | 87.73 s |
| app/gestures | 34.12 s | 22.65 s | **19.20 s** | 134.90 s | 242.34 s | 29.33 s | — |
| app/inputs | — | — | **85.38 s** | — | — | — | — |
| app/native | — | **33.09 s** | **32.56 s** | — | 427.49 s | — | — |
| app/onboarding | — | 20.30 s | **15.82 s** | — | — | — | 44.50 s |
| app/popups | — | **34.98 s** | **34.58 s** | 105.98 s | 320.93 s | 59.01 s | — |
| app/profile | — | 48.46 s | **47.13 s** | — | — | 113.83 s | — |
| app/remember_me | 63.67 s | **27.19 s** | 29.19 s | 150.52 s | — | — | — |
| app/scripting | 23.02 s | **15.91 s** | 17.72 s | 67.21 s | 327.33 s | 38.77 s | — |
| app/selectors | — | 38.17 s | **28.09 s** | — | — | — | — |
| app/shop_checkout | — | 97.39 s | **85.29 s** | — | — | — | — |
| app/sign_in | 40.24 s | 30.77 s | **24.04 s** | 99.92 s | 359.96 s | — | — |
| app/timing | 39.37 s | **22.15 s** | 27.13 s | — | 382.42 s | 69.53 s | — |
| app/Whole app suite (sum) | — | — | **768.51 s** | — | — | — | — |
| app/App flows passed | 32% | 95% | **99%** | 44% | 61% | 53% | 25% |
| tam/async_states | 33.60 s | 22.32 s | 19.67 s | 78.34 s | — | 30.31 s | **16.68 s** |
| tam/bottom_tabs | 23.21 s | 8.06 s | **6.62 s** | 61.02 s | 299.67 s | 23.50 s | 9.40 s |
| tam/broken_accessibility | — | — | — | — | — | — | — |
| tam/choice_controls | 27.51 s | **10.02 s** | **10.11 s** | 58.52 s | 298.99 s | 25.96 s | 11.05 s |
| tam/control_inventory | — | — | — | — | — | — | — |
| tam/debounced_search | 37.32 s | — | **12.90 s** | 74.40 s | — | 29.35 s | — |
| tam/error_recovery | 29.25 s | 13.11 s | 10.88 s | 34.22 s | 171.26 s | 14.38 s | **9.50 s** |
| tam/flattened_login | — | — | — | — | — | — | — |
| tam/flattened_registration_form | — | — | — | — | — | — | — |
| tam/gestures | — | 11.10 s | **9.39 s** | — | 192.37 s | 15.06 s | — |
| tam/huge_virtualized_list | 161.16 s | 59.81 s | **50.17 s** | 335.43 s | 531.20 s | 200.26 s | 106.48 s |
| tam/infinite_scroll_list | 55.60 s | 19.47 s | **16.19 s** | 144.54 s | 347.87 s | 43.46 s | 26.09 s |
| tam/login_form | 34.20 s | — | **14.25 s** | — | — | — | — |
| tam/modal_flow | 19.83 s | **7.31 s** | 7.52 s | 38.18 s | 212.55 s | 19.51 s | — |
| tam/permission_prompt | — | 14.67 s | **13.77 s** | 50.52 s | 294.36 s | — | — |
| tam/photo_picker | 29.76 s | 18.92 s | **13.81 s** | 78.77 s | — | 32.68 s | — |
| tam/product_catalog | 19.49 s | **7.86 s** | **7.83 s** | 43.99 s | 213.59 s | 18.81 s | 8.08 s |
| tam/sequential_onboarding | 35.65 s | **23.42 s** | **23.41 s** | — | — | 62.65 s | — |
| tam/sticky_chrome_target | 25.13 s | 14.16 s | **12.00 s** | 60.64 s | 265.91 s | 25.01 s | **12.06 s** |
| tam/text_input_variations | 39.17 s | — | **16.03 s** | — | 328.43 s | 41.61 s | — |
| tam/vision_only | — | — | — | — | — | — | — |
| tam/webview_accessibility | — | — | — | — | — | — | — |
| tam/Whole app suite (sum) | — | — | — | — | — | — | — |
| tam/App flows passed | 64% | 60% | **73%** | 53% | 50% | 62% | 37% |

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
| [virtuoso](https://github.com/marksmayo/virtuoso) | 117 | 5 | 1 | 123 |
| [playwright](https://github.com/microsoft/playwright) | 11 | 35 | 35 | 81 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 9 | 60 | 38 | 107 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 8 | 16 | 48 | 72 |
| [e2e](https://github.com/tester-army/e2e) | 6 | 3 | 3 | 12 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 3 | 0 | 0 | 3 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 6 | 5 | 11 |

### Chrome (Linux runner)

![Chrome (Linux runner)](docs/bench/chrome-linux-runner.svg)

Chrome for Testing 158.0.8127.88, headless, 1280 x 800; GitHub Linux runner.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 40 | 1 | 0 | 41 |
| [playwright](https://github.com/microsoft/playwright) | 3 | 4 | 23 | 30 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 2 | 34 | 2 | 38 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 2 | 3 | 20 | 25 |
| [e2e](https://github.com/tester-army/e2e) | 2 | 1 | 0 | 3 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 1 | 0 | 0 | 1 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 2 | 1 | 3 |

![Chrome (Linux runner): every scenario](docs/bench/chrome-linux-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | maestro | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | **2.8 MB** | 396.3 MB | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 73.6 MB |
| CLI start (--version) | **2 ms** | 1274 ms | 322 ms | 132 ms | 85 ms | 26 ms | 26 ms |
| Peak host memory | 233.2 MB | 301.0 MB | **228.4 MB** | 242.5 MB | 236.7 MB | 468.8 MB | 259.0 MB |
| Host CPU time, whole suite | **23.95 s** | 648.82 s | 40.95 s | 35.76 s | 52.71 s | 417.50 s | 159.57 s |
| Runs passed | **100%** | 59% | **100%** | **100%** | **100%** | 97% | **100%** |
| Run-to-run variation | 4.6% (SD 27 ms) | **1.1%** (SD 146 ms) | 3.1% (SD 37 ms) | 4.2% (SD 42 ms) | 3.3% (SD 36 ms) | 1.8% (SD 99 ms) | 21.2% (SD 687 ms) |
| aria_hidden_flow | **0.44 s** | 11.19 s | 1.03 s | 0.89 s | 1.00 s | 5.51 s | 2.74 s |
| async_states | **2.38 s** | — | 3.13 s | 2.71 s | 2.89 s | 6.44 s | 5.75 s |
| cart_totals | **0.45 s** | 11.96 s | 1.05 s | 0.97 s | 1.05 s | 5.31 s | 2.83 s |
| checkout_review | **0.35 s** | 8.73 s | 0.80 s | 0.72 s | 0.81 s | 4.28 s | 2.32 s |
| context_menu_trap | **0.49 s** | 18.75 s | 1.12 s | 1.05 s | 1.19 s | 5.75 s | 3.07 s |
| control_inventory | **1.10 s** | — | 1.95 s | 1.69 s | 2.17 s | 5.90 s | 3.52 s |
| date_picker | **0.51 s** | 20.23 s | 1.20 s | 1.03 s | 1.22 s | 5.87 s | 3.29 s |
| debounced_search | **1.60 s** | 11.97 s | 2.10 s | 1.93 s | 2.03 s | 5.53 s | 4.95 s |
| deferred_dialog | **1.33 s** | — | 2.28 s | 1.75 s | 2.02 s | — | 5.18 s |
| div_soup | **0.43 s** | 18.63 s | 1.01 s | 1.01 s | 1.01 s | 4.72 s | 4.07 s |
| filter_deep_link | **0.45 s** | 9.69 s | 1.00 s | 0.94 s | 0.97 s | 5.53 s | 2.81 s |
| gift_card_purchase | **0.40 s** | — | 0.90 s | 0.85 s | 0.95 s | 4.59 s | 2.63 s |
| iframe_form | **0.47 s** | — | 1.12 s | 0.96 s | 1.17 s | 5.64 s | 3.10 s |
| infinite_scroll | **2.43 s** | — | 3.15 s | 3.05 s | 3.14 s | 6.98 s | 4.94 s |
| kanban_board | **0.76 s** | 12.12 s | 1.21 s | 1.07 s | 1.84 s | 5.98 s | 3.02 s |
| login_form | **0.43 s** | 17.20 s | 0.89 s | 0.82 s | 0.97 s | 4.63 s | 3.91 s |
| lying_labels | **0.48 s** | 14.08 s | 1.07 s | 0.95 s | 1.11 s | 5.75 s | 3.01 s |
| native_dialogs | **0.46 s** | — | 0.84 s | 0.85 s | 0.78 s | 4.30 s | 2.43 s |
| new_tab_flow | **0.50 s** | — | 1.16 s | 0.99 s | 1.22 s | 5.60 s | 2.84 s |
| newsletter_signup | **0.38 s** | 13.84 s | 0.83 s | 0.79 s | 0.86 s | 4.37 s | 2.23 s |
| onboarding_wizard | **1.12 s** | — | 2.28 s | 1.84 s | 2.99 s | 9.27 s | 6.24 s |
| order_history | **0.39 s** | 11.87 s | 0.89 s | 0.75 s | 0.87 s | 4.46 s | 2.49 s |
| otp_auto_advance | **0.78 s** | — | 1.82 s | 1.22 s | 1.40 s | 5.95 s | 4.67 s |
| overlay_trap | **0.98 s** | 11.71 s | 1.64 s | 1.27 s | 1.45 s | 5.03 s | 3.73 s |
| playbook_cleanup | **0.53 s** | 19.00 s | 1.14 s | 1.06 s | 1.20 s | 5.79 s | 2.94 s |
| price_sorting | **0.33 s** | 7.44 s | 0.78 s | 0.68 s | 0.79 s | 4.18 s | 2.12 s |
| product_reviews | **0.38 s** | 8.72 s | 1.01 s | 0.85 s | 0.93 s | 5.32 s | 2.71 s |
| promo_storefront | **1.54 s** | 16.44 s | 2.19 s | 1.88 s | 1.97 s | 5.63 s | 3.44 s |
| saved_addresses | **0.45 s** | 11.78 s | 1.03 s | 0.97 s | 1.03 s | 5.48 s | 3.00 s |
| shadow_dom_form | **0.39 s** | — | 0.93 s | 0.83 s | 1.00 s | 4.53 s | 2.45 s |
| stale_dom | **0.48 s** | — | 1.16 s | 0.97 s | 1.10 s | 5.84 s | 4.33 s |
| sticky_chrome | **0.38 s** | — | 0.80 s | 0.73 s | 0.80 s | 4.31 s | 2.23 s |
| virtualized_table | **1.36 s** | — | 7.80 s | 14.37 s | 14.57 s | 60.67 s | 25.85 s |
| wishlist | **0.41 s** | 14.95 s | 0.95 s | 0.86 s | 0.97 s | 4.65 s | 2.54 s |
| Whole app suite (sum) | **25.37 s** | — | 52.26 s | 53.27 s | 59.48 s | — | 137.39 s |
| App flows passed | **100%** | 59% | **100%** | **100%** | **100%** | 97% | **100%** |

</details>

### Chrome (Windows runner)

![Chrome (Windows runner)](docs/bench/chrome-windows-runner.svg)

Chrome for Testing 158.0.8127.88, headless, 1280 x 800; GitHub Windows runner.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 38 | 2 | 1 | 41 |
| [playwright](https://github.com/microsoft/playwright) | 5 | 29 | 5 | 39 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 4 | 7 | 22 | 33 |
| [e2e](https://github.com/tester-army/e2e) | 2 | 1 | 2 | 5 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 2 | 0 | 10 | 12 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 1 | 0 | 0 | 1 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 2 | 2 | 4 |

![Chrome (Windows runner): every scenario](docs/bench/chrome-windows-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | maestro | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | **2.4 MB** | 396.3 MB | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 78.4 MB |
| CLI start (--version) | **4 ms** | 1338 ms | 283 ms | 150 ms | 105 ms | 34 ms | 35 ms |
| Peak host memory | **6.4 MB** | 265.5 MB | 96.1 MB | 58.6 MB | 50.9 MB | 36.4 MB | 38.1 MB |
| Host CPU time, whole suite | **52.36 s** | 857.36 s | 97.00 s | 92.83 s | 106.58 s | 815.86 s | 254.70 s |
| Runs passed | **100%** | 59% | **100%** | **100%** | **100%** | 97% | **100%** |
| Run-to-run variation | 12.1% (SD 284 ms) | **3.2%** (SD 559 ms) | 11.8% (SD 303 ms) | 10.7% (SD 268 ms) | 6.9% (SD 166 ms) | 5.5% (SD 632 ms) | 4.9% (SD 217 ms) |
| aria_hidden_flow | **1.45 s** | 15.61 s | 1.77 s | 1.92 s | 2.03 s | 10.23 s | 3.73 s |
| async_states | 4.19 s | — | 3.87 s | **3.78 s** | 4.67 s | 10.38 s | 5.33 s |
| cart_totals | **1.47 s** | 16.72 s | 1.90 s | 2.06 s | 2.02 s | 9.95 s | 3.83 s |
| checkout_review | **1.60 s** | 13.91 s | 2.05 s | 2.26 s | 2.63 s | 10.40 s | 3.63 s |
| context_menu_trap | **1.45 s** | 24.51 s | 1.78 s | 2.28 s | 2.11 s | 10.20 s | 3.95 s |
| control_inventory | **2.05 s** | — | **2.02 s** | 2.47 s | 2.84 s | 7.87 s | 3.31 s |
| date_picker | **1.49 s** | 27.91 s | 1.79 s | 1.97 s | 2.21 s | 10.24 s | 3.98 s |
| debounced_search | 3.07 s | 15.47 s | **2.68 s** | 3.01 s | 3.48 s | 9.70 s | 4.23 s |
| deferred_dialog | **2.32 s** | — | 2.75 s | 2.49 s | 3.05 s | — | 4.69 s |
| div_soup | **1.78 s** | 28.61 s | 1.97 s | 2.30 s | 2.45 s | 10.73 s | 4.09 s |
| filter_deep_link | **1.39 s** | 13.13 s | 1.73 s | 1.93 s | 1.97 s | 10.05 s | 3.58 s |
| gift_card_purchase | **1.24 s** | — | 1.40 s | 1.61 s | 1.69 s | 6.50 s | 2.43 s |
| iframe_form | **1.49 s** | — | 1.82 s | 2.00 s | 2.10 s | 10.25 s | 4.08 s |
| infinite_scroll | **3.41 s** | — | **3.41 s** | 3.88 s | 4.46 s | 11.40 s | 5.64 s |
| kanban_board | **1.51 s** | 16.55 s | 1.90 s | 1.90 s | 2.89 s | 10.49 s | 4.03 s |
| login_form | **1.67 s** | 25.51 s | 2.02 s | 2.32 s | 2.35 s | 10.68 s | 3.80 s |
| lying_labels | **1.34 s** | 19.67 s | 1.76 s | 1.88 s | 2.03 s | 10.20 s | 3.73 s |
| native_dialogs | **1.18 s** | — | 1.41 s | 1.68 s | 1.58 s | 6.65 s | 2.45 s |
| new_tab_flow | **1.46 s** | — | 1.79 s | 2.02 s | 2.15 s | 10.30 s | 3.89 s |
| newsletter_signup | **1.41 s** | 18.21 s | 1.71 s | 1.76 s | 1.82 s | 8.13 s | 2.85 s |
| onboarding_wizard | **2.20 s** | — | 2.69 s | 2.60 s | 4.40 s | 14.00 s | 6.04 s |
| order_history | **1.63 s** | 19.37 s | 1.95 s | 2.14 s | 2.27 s | 10.48 s | 3.76 s |
| otp_auto_advance | **1.64 s** | — | 2.25 s | 1.92 s | 2.29 s | 10.31 s | 3.93 s |
| overlay_trap | **1.66 s** | 13.76 s | 1.77 s | 1.75 s | 2.26 s | 6.85 s | 2.91 s |
| playbook_cleanup | **1.42 s** | 25.24 s | 1.83 s | 2.03 s | 2.16 s | 10.39 s | 3.89 s |
| price_sorting | **1.47 s** | 10.21 s | 1.79 s | 2.07 s | 1.84 s | 7.95 s | 2.77 s |
| product_reviews | **1.37 s** | 12.21 s | 1.80 s | 1.87 s | 1.90 s | 10.01 s | 3.66 s |
| promo_storefront | 2.85 s | 24.21 s | 2.92 s | **2.79 s** | 3.42 s | 11.65 s | 4.81 s |
| saved_addresses | **1.36 s** | 16.57 s | 1.81 s | 2.08 s | 1.98 s | 10.23 s | 3.77 s |
| shadow_dom_form | **1.24 s** | — | 1.49 s | 1.71 s | 1.90 s | 6.85 s | 2.54 s |
| stale_dom | **1.41 s** | — | 1.82 s | 2.14 s | 2.12 s | 10.35 s | 3.90 s |
| sticky_chrome | **1.45 s** | — | 1.68 s | 1.87 s | 1.86 s | 8.23 s | 2.93 s |
| virtualized_table | **4.58 s** | — | 8.32 s | 15.21 s | 15.85 s | 82.40 s | 25.65 s |
| wishlist | **1.67 s** | 22.58 s | 1.99 s | 2.15 s | 2.30 s | 10.70 s | 3.98 s |
| Whole app suite (sum) | **62.93 s** | — | 75.63 s | 87.87 s | 97.11 s | — | 151.79 s |
| App flows passed | **100%** | 59% | **100%** | **100%** | **100%** | 97% | **100%** |

</details>

### Chrome (macOS runner)

![Chrome (macOS runner)](docs/bench/chrome-macos-runner.svg)

Chrome for Testing 158.0.8127.88, headless, 1280 x 800; GitHub macOS runner.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 39 | 2 | 0 | 41 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 4 | 13 | 18 | 35 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 3 | 19 | 14 | 36 |
| [playwright](https://github.com/microsoft/playwright) | 3 | 2 | 7 | 12 |
| [e2e](https://github.com/tester-army/e2e) | 2 | 1 | 1 | 4 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 1 | 0 | 0 | 1 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 2 | 2 | 4 |

![Chrome (macOS runner): every scenario](docs/bench/chrome-macos-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | maestro | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | **2.3 MB** | 396.3 MB | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 66.6 MB |
| CLI start (--version) | **4 ms** | 885 ms | 248 ms | 103 ms | 69 ms | 32 ms | 31 ms |
| Peak host memory | **181.1 MB** | 268.9 MB | **181.0 MB** | 190.9 MB | 186.7 MB | 452.1 MB | 221.7 MB |
| Host CPU time, whole suite | **53.97 s** | 592.03 s | 96.82 s | 96.58 s | **53.20 s** | 268.41 s | 172.11 s |
| Runs passed | **100%** | 59% | **100%** | **100%** | **100%** | 97% | **100%** |
| Run-to-run variation | 15.9% (SD 236 ms) | **8.7%** (SD 2898 ms) | 14.2% (SD 397 ms) | 19.1% (SD 440 ms) | 18.2% (SD 405 ms) | 10.4% (SD 996 ms) | 11.3% (SD 525 ms) |
| aria_hidden_flow | **1.20 s** | 22.33 s | 3.20 s | 2.16 s | 2.03 s | 11.92 s | 4.13 s |
| async_states | **2.79 s** | — | 3.29 s | 3.01 s | 3.20 s | 6.21 s | 4.48 s |
| cart_totals | **0.60 s** | 12.74 s | 1.08 s | 0.98 s | 0.92 s | 3.39 s | 2.00 s |
| checkout_review | **1.72 s** | 21.55 s | 3.14 s | 2.70 s | 1.89 s | 10.68 s | 6.24 s |
| context_menu_trap | **1.98 s** | 55.41 s | 3.66 s | 2.48 s | 2.42 s | 12.32 s | 5.48 s |
| control_inventory | **3.20 s** | — | 5.37 s | 3.59 s | 3.89 s | 15.10 s | 7.36 s |
| date_picker | **1.30 s** | 43.44 s | 3.49 s | 2.39 s | 2.53 s | 9.75 s | 5.16 s |
| debounced_search | **2.01 s** | 17.45 s | 2.79 s | 2.17 s | 2.53 s | 4.86 s | 3.52 s |
| deferred_dialog | **1.49 s** | — | 2.55 s | 1.85 s | 2.27 s | — | 3.12 s |
| div_soup | **1.51 s** | 45.32 s | 4.19 s | 3.26 s | 2.59 s | 9.44 s | 6.09 s |
| filter_deep_link | **1.12 s** | 19.20 s | 2.23 s | 2.15 s | 1.89 s | 8.02 s | 4.50 s |
| gift_card_purchase | **1.39 s** | — | 2.69 s | 2.17 s | 2.47 s | 10.11 s | 5.58 s |
| iframe_form | **1.38 s** | — | 2.96 s | 2.16 s | 2.55 s | 9.41 s | 4.51 s |
| infinite_scroll | **3.12 s** | — | 4.48 s | 4.38 s | 4.62 s | 6.40 s | 6.48 s |
| kanban_board | 1.61 s | 16.03 s | 1.85 s | **1.43 s** | 2.51 s | 3.94 s | 2.75 s |
| login_form | **1.27 s** | 52.36 s | 2.71 s | 1.94 s | 1.82 s | 9.07 s | 4.76 s |
| lying_labels | **1.23 s** | 24.85 s | 2.60 s | 2.24 s | 2.11 s | 8.27 s | 4.46 s |
| native_dialogs | **1.46 s** | — | 3.76 s | 2.36 s | 2.28 s | 10.06 s | 5.25 s |
| new_tab_flow | **1.00 s** | — | 2.67 s | 1.68 s | 2.00 s | 7.02 s | 4.09 s |
| newsletter_signup | **0.75 s** | 21.29 s | 1.23 s | 1.02 s | 1.07 s | 4.08 s | 2.19 s |
| onboarding_wizard | 2.99 s | — | 4.81 s | 4.19 s | **2.41 s** | 9.21 s | 7.47 s |
| order_history | **1.05 s** | 21.31 s | 1.88 s | 1.78 s | 1.90 s | 7.29 s | 3.79 s |
| otp_auto_advance | **1.66 s** | — | 3.09 s | 3.33 s | 3.55 s | 11.22 s | 5.02 s |
| overlay_trap | **1.77 s** | 22.47 s | 2.78 s | 2.69 s | 2.48 s | 10.02 s | 5.28 s |
| playbook_cleanup | **1.01 s** | 50.69 s | 2.04 s | 1.50 s | 1.54 s | 5.83 s | 3.38 s |
| price_sorting | **0.49 s** | 10.99 s | 1.12 s | 0.87 s | 0.93 s | 3.46 s | 1.87 s |
| product_reviews | **0.47 s** | 10.28 s | 1.13 s | 0.93 s | 0.87 s | 3.34 s | 1.88 s |
| promo_storefront | **2.53 s** | 46.12 s | 3.78 s | 3.50 s | 3.72 s | 10.45 s | 6.45 s |
| saved_addresses | **1.62 s** | 23.42 s | 2.88 s | 2.98 s | 2.40 s | 10.56 s | 5.32 s |
| shadow_dom_form | **1.24 s** | — | 2.27 s | 1.91 s | 2.18 s | 7.77 s | 4.80 s |
| stale_dom | **1.23 s** | — | 2.06 s | 1.83 s | 1.88 s | 7.31 s | 4.39 s |
| sticky_chrome | **0.68 s** | — | 0.97 s | 0.78 s | 0.84 s | 3.06 s | 1.88 s |
| virtualized_table | **3.37 s** | — | 35.21 s | 41.62 s | 44.95 s | 27.41 s | 74.83 s |
| wishlist | **1.37 s** | 43.83 s | 2.58 s | 2.19 s | 2.15 s | 7.56 s | 4.75 s |
| Whole app suite (sum) | **53.61 s** | — | 126.53 s | 116.21 s | 119.39 s | — | 223.26 s |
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
| [virtuoso](https://github.com/marksmayo/virtuoso) | 151 | 12 | 1 | 164 |
| [playwright](https://github.com/microsoft/playwright) | 28 | 67 | 45 | 140 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 6 | 66 | 45 | 117 |
| [e2e](https://github.com/tester-army/e2e) | 6 | 4 | 4 | 14 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 3 | 0 | 0 | 3 |
| [appium](https://github.com/appium/appium) | 1 | 1 | 5 | 7 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 13 | 52 | 65 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 5 | 4 | 9 |

### Chrome as a Pixel 7 (Linux runner)

![Chrome as a Pixel 7 (Linux runner)](docs/bench/chrome-as-a-pixel-7-linux-runner.svg)

Chrome for Testing 158.0.8127.88, headless, emulating a pixel-7; GitHub Linux runner.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 41 | 0 | 0 | 41 |
| [playwright](https://github.com/microsoft/playwright) | 3 | 3 | 28 | 34 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 2 | 34 | 2 | 38 |
| [e2e](https://github.com/tester-army/e2e) | 2 | 1 | 0 | 3 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 1 | 0 | 0 | 1 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 2 | 11 | 13 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 2 | 1 | 3 |

![Chrome as a Pixel 7 (Linux runner): every scenario](docs/bench/chrome-as-a-pixel-7-linux-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | maestro | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | **2.8 MB** | 396.3 MB | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 73.6 MB |
| CLI start (--version) | **1 ms** | 1127 ms | 285 ms | 112 ms | 73 ms | 24 ms | 24 ms |
| Peak host memory | **229.9 MB** | 300.6 MB | **228.0 MB** | 242.7 MB | 237.1 MB | 468.8 MB | 259.6 MB |
| Host CPU time, whole suite | **25.31 s** | 613.39 s | 38.51 s | 33.53 s | 46.87 s | 385.18 s | 146.12 s |
| Runs passed | **100%** | 56% | **100%** | **100%** | 96% | 98% | **100%** |
| Run-to-run variation | 6.1% (SD 29 ms) | **1.0%** (SD 127 ms) | 2.3% (SD 25 ms) | 2.9% (SD 26 ms) | 3.4% (SD 37 ms) | 1.9% (SD 90 ms) | 18.5% (SD 541 ms) |
| aria_hidden_flow | **0.46 s** | 11.53 s | 1.06 s | 0.96 s | 1.15 s | 5.54 s | 2.73 s |
| async_states | **2.37 s** | — | 3.13 s | 2.74 s | 3.01 s | 6.47 s | 4.39 s |
| cart_totals | **0.36 s** | 10.68 s | 0.89 s | 0.80 s | 0.96 s | 4.24 s | 2.49 s |
| checkout_review | **0.30 s** | 8.32 s | 0.72 s | 0.63 s | 0.73 s | 3.76 s | 2.06 s |
| context_menu_trap | **0.42 s** | 17.14 s | 0.93 s | 0.88 s | 1.14 s | 4.62 s | 2.55 s |
| control_inventory | **1.14 s** | — | 2.15 s | 1.84 s | — | 6.91 s | 5.22 s |
| date_picker | **0.54 s** | 20.31 s | 1.21 s | 1.02 s | 1.53 s | 5.79 s | 3.09 s |
| debounced_search | **1.60 s** | 11.87 s | 2.12 s | 1.98 s | 2.11 s | 5.62 s | 3.62 s |
| deferred_dialog | **1.25 s** | — | 2.13 s | 1.63 s | 1.87 s | — | 3.54 s |
| div_soup | **0.36 s** | 18.15 s | 0.90 s | 0.90 s | 1.24 s | 4.15 s | 2.33 s |
| filter_deep_link | **0.39 s** | 8.67 s | 0.81 s | 0.76 s | 0.82 s | 4.48 s | 2.56 s |
| gift_card_purchase | **0.47 s** | — | 1.05 s | 1.03 s | 1.22 s | 5.46 s | 2.80 s |
| iframe_form | **0.47 s** | — | 1.12 s | 0.97 s | 1.41 s | 5.51 s | 3.41 s |
| infinite_scroll | **2.45 s** | — | 3.17 s | 3.08 s | 2.99 s | 7.29 s | 5.21 s |
| kanban_board | **0.66 s** | — | 1.02 s | 0.91 s | 2.30 s | 4.71 s | 2.65 s |
| login_form | **0.36 s** | 16.77 s | 0.77 s | 0.69 s | 0.96 s | 4.08 s | 2.15 s |
| lying_labels | **0.40 s** | 12.48 s | 0.86 s | 0.79 s | 1.03 s | 4.56 s | 2.41 s |
| native_dialogs | **0.46 s** | — | 1.00 s | 0.87 s | 0.98 s | 5.26 s | 2.75 s |
| new_tab_flow | **0.49 s** | — | 1.17 s | 1.04 s | 1.30 s | 5.61 s | 2.89 s |
| newsletter_signup | **0.41 s** | 14.45 s | 0.89 s | 0.88 s | 0.98 s | 4.71 s | 2.55 s |
| onboarding_wizard | **0.94 s** | — | 1.99 s | 1.59 s | 4.63 s | 7.72 s | 4.23 s |
| order_history | **0.32 s** | 11.38 s | 0.79 s | 0.65 s | 0.90 s | 3.92 s | 2.15 s |
| otp_auto_advance | **0.74 s** | — | 1.64 s | 1.09 s | 1.28 s | 4.81 s | 2.69 s |
| overlay_trap | **0.91 s** | 12.63 s | 1.83 s | 1.37 s | 1.57 s | 5.87 s | 3.15 s |
| playbook_cleanup | **0.49 s** | 18.39 s | 1.11 s | 1.01 s | 1.38 s | 5.62 s | 2.79 s |
| price_sorting | **0.34 s** | 7.60 s | 0.80 s | 0.76 s | 0.80 s | 4.33 s | 2.25 s |
| product_reviews | **0.33 s** | 7.44 s | 0.78 s | 0.72 s | 0.77 s | 4.26 s | 2.29 s |
| promo_storefront | **1.49 s** | 15.82 s | 2.09 s | 1.78 s | 2.03 s | 5.00 s | 3.15 s |
| saved_addresses | **0.37 s** | 10.32 s | 0.87 s | 0.82 s | 0.97 s | 4.37 s | 2.42 s |
| shadow_dom_form | **0.49 s** | — | 1.05 s | 1.00 s | 1.41 s | 5.64 s | 2.85 s |
| stale_dom | **0.45 s** | — | 1.13 s | 0.92 s | 1.24 s | 5.56 s | 2.80 s |
| sticky_chrome | **0.38 s** | — | 0.84 s | 0.76 s | 0.86 s | 4.40 s | 3.86 s |
| virtualized_table | **1.38 s** | — | 10.98 s | 10.86 s | 3.19 s | 54.50 s | 24.06 s |
| wishlist | **0.35 s** | 14.05 s | 0.82 s | 0.70 s | 1.01 s | 3.90 s | 2.21 s |
| Whole app suite (sum) | **24.33 s** | — | 53.81 s | 48.41 s | — | — | 122.31 s |
| App flows passed | **100%** | 56% | **100%** | **100%** | 96% | 98% | **100%** |

</details>

### Chrome as a Pixel 7 (Windows runner)

![Chrome as a Pixel 7 (Windows runner)](docs/bench/chrome-as-a-pixel-7-windows-runner.svg)

Chrome for Testing 158.0.8127.88, headless, emulating a pixel-7; GitHub Windows runner.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 37 | 3 | 1 | 41 |
| [playwright](https://github.com/microsoft/playwright) | 7 | 28 | 4 | 39 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 4 | 6 | 26 | 36 |
| [e2e](https://github.com/tester-army/e2e) | 2 | 2 | 1 | 5 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 1 | 0 | 0 | 1 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 2 | 2 | 4 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 1 | 3 | 4 |

![Chrome as a Pixel 7 (Windows runner): every scenario](docs/bench/chrome-as-a-pixel-7-windows-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | maestro | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | **2.4 MB** | 396.3 MB | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 78.4 MB |
| CLI start (--version) | **4 ms** | 1293 ms | 294 ms | 159 ms | 116 ms | 39 ms | 40 ms |
| Peak host memory | **6.4 MB** | 264.9 MB | 97.3 MB | 58.9 MB | 51.2 MB | 36.5 MB | 38.2 MB |
| Host CPU time, whole suite | **43.48 s** | 735.17 s | 83.20 s | 81.92 s | 93.94 s | 718.44 s | 222.53 s |
| Runs passed | **100%** | 59% | **100%** | **100%** | 97% | 97% | **100%** |
| Run-to-run variation | 8.3% (SD 145 ms) | **2.3%** (SD 422 ms) | 9.9% (SD 205 ms) | 12.9% (SD 283 ms) | 16.7% (SD 648 ms) | 3.4% (SD 311 ms) | 2.7% (SD 87 ms) |
| aria_hidden_flow | **1.45 s** | 13.97 s | 1.72 s | 1.87 s | 2.13 s | 8.33 s | 3.11 s |
| async_states | **3.46 s** | — | **3.38 s** | **3.43 s** | 4.16 s | 9.16 s | 4.92 s |
| cart_totals | **1.43 s** | 16.77 s | 1.76 s | 2.01 s | 2.13 s | 9.95 s | 3.61 s |
| checkout_review | **1.41 s** | 12.18 s | 1.67 s | 1.83 s | 1.98 s | 8.10 s | 2.97 s |
| context_menu_trap | **1.52 s** | 24.55 s | 1.93 s | 2.10 s | 2.39 s | 10.30 s | 3.74 s |
| control_inventory | 2.11 s | — | **2.07 s** | 2.36 s | — | 8.14 s | 3.33 s |
| date_picker | **1.59 s** | 26.04 s | 1.73 s | 2.02 s | 2.52 s | 8.76 s | 3.30 s |
| debounced_search | 2.64 s | 13.41 s | **2.25 s** | 2.49 s | 3.12 s | 8.27 s | 3.79 s |
| deferred_dialog | **2.25 s** | — | 2.73 s | 2.50 s | 3.03 s | — | 4.42 s |
| div_soup | **1.45 s** | 26.17 s | 1.72 s | 2.04 s | 2.51 s | 8.58 s | 3.28 s |
| filter_deep_link | **1.46 s** | 12.96 s | 1.75 s | 1.98 s | 2.01 s | 9.89 s | 3.47 s |
| gift_card_purchase | **1.58 s** | — | 1.67 s | 2.01 s | 2.12 s | 6.74 s | 2.63 s |
| iframe_form | **1.52 s** | — | 1.68 s | 1.98 s | 2.36 s | 8.56 s | 3.42 s |
| infinite_scroll | 3.60 s | — | **3.34 s** | 3.74 s | 4.10 s | 10.01 s | 5.36 s |
| kanban_board | **1.51 s** | 16.23 s | 1.74 s | 2.00 s | 3.53 s | 10.36 s | 3.82 s |
| login_form | **1.56 s** | 24.27 s | 2.12 s | 1.96 s | 2.54 s | 8.57 s | 3.21 s |
| lying_labels | **1.48 s** | 19.57 s | 1.84 s | 2.09 s | 2.18 s | 10.11 s | 3.64 s |
| native_dialogs | **1.38 s** | — | 1.43 s | 1.71 s | 1.79 s | 6.56 s | 2.40 s |
| new_tab_flow | **1.52 s** | — | 1.74 s | 1.95 s | 2.25 s | 8.55 s | 3.24 s |
| newsletter_signup | **1.56 s** | 17.52 s | 1.69 s | 1.92 s | 2.08 s | 7.50 s | 2.70 s |
| onboarding_wizard | **2.06 s** | — | 2.64 s | 2.62 s | 6.57 s | 13.78 s | 5.58 s |
| order_history | **1.53 s** | 16.49 s | 1.72 s | 1.89 s | 2.23 s | 8.36 s | 3.04 s |
| otp_auto_advance | **1.74 s** | — | 2.21 s | 2.09 s | 2.41 s | 10.22 s | 3.88 s |
| overlay_trap | **1.83 s** | 14.26 s | **1.83 s** | 1.97 s | 2.41 s | 7.33 s | 2.98 s |
| playbook_cleanup | **1.42 s** | 23.46 s | 1.75 s | 1.83 s | 2.29 s | 8.59 s | 3.23 s |
| price_sorting | **1.36 s** | 9.64 s | 1.61 s | 1.92 s | 1.81 s | 7.03 s | 2.49 s |
| product_reviews | **1.33 s** | 12.04 s | 1.79 s | 2.00 s | 1.90 s | 9.90 s | 3.42 s |
| promo_storefront | 2.67 s | 21.94 s | 2.63 s | **2.41 s** | 3.25 s | 9.37 s | 4.11 s |
| saved_addresses | **1.43 s** | 15.89 s | 1.78 s | 2.06 s | 2.13 s | 9.97 s | 3.61 s |
| shadow_dom_form | **1.39 s** | — | 1.54 s | 1.76 s | 2.04 s | 6.63 s | 2.38 s |
| stale_dom | **1.47 s** | — | 1.76 s | 1.90 s | 2.13 s | 8.53 s | 3.21 s |
| sticky_chrome | **1.50 s** | — | 1.68 s | 1.89 s | 1.95 s | 7.23 s | 2.59 s |
| virtualized_table | **4.52 s** | — | 11.63 s | 11.81 s | 6.18 s | 76.17 s | 25.21 s |
| wishlist | **1.46 s** | 20.42 s | 1.68 s | 1.94 s | 2.22 s | 8.04 s | 3.16 s |
| Whole app suite (sum) | **62.19 s** | — | 76.25 s | 82.11 s | — | — | 139.24 s |
| App flows passed | **100%** | 59% | **100%** | **100%** | 97% | 97% | **100%** |

</details>

### Chrome as a Pixel 7 (macOS runner)

![Chrome as a Pixel 7 (macOS runner)](docs/bench/chrome-as-a-pixel-7-macos-runner.svg)

Chrome for Testing 158.0.8127.88, headless, emulating a pixel-7; GitHub macOS runner.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 41 | 1 | 0 | 42 |
| [playwright](https://github.com/microsoft/playwright) | 3 | 12 | 13 | 28 |
| [e2e](https://github.com/tester-army/e2e) | 2 | 1 | 3 | 6 |
| [maestro](https://github.com/mobile-dev-inc/maestro) | 1 | 0 | 0 | 1 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 0 | 26 | 9 | 35 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 6 | 11 | 17 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 1 | 1 | 2 |

![Chrome as a Pixel 7 (macOS runner): every scenario](docs/bench/chrome-as-a-pixel-7-macos-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | maestro | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|---:|
| Install size | **2.3 MB** | 396.3 MB | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 66.6 MB |
| CLI start (--version) | **5 ms** | 1487 ms | 316 ms | 151 ms | 89 ms | 40 ms | 40 ms |
| Peak host memory | **177.6 MB** | 263.6 MB | **181.0 MB** | 191.6 MB | 188.0 MB | 452.5 MB | 221.1 MB |
| Host CPU time, whole suite | **65.82 s** | 659.22 s | 110.58 s | 113.17 s | 167.19 s | 330.65 s | 202.45 s |
| Runs passed | **100%** | 56% | **100%** | 97% | 95% | 97% | **100%** |
| Run-to-run variation | 13.6% (SD 208 ms) | **7.9%** (SD 2620 ms) | 15.9% (SD 473 ms) | 19.4% (SD 484 ms) | 15.3% (SD 485 ms) | 14.8% (SD 1530 ms) | 14.4% (SD 746 ms) |
| aria_hidden_flow | **1.63 s** | 24.26 s | 3.20 s | 2.58 s | 2.89 s | 10.91 s | 6.26 s |
| async_states | **3.73 s** | — | 5.97 s | 4.78 s | 4.62 s | 12.17 s | 6.84 s |
| cart_totals | **1.66 s** | 24.17 s | 3.21 s | 2.46 s | 3.25 s | 11.56 s | 5.66 s |
| checkout_review | **1.94 s** | 23.02 s | 4.21 s | 3.18 s | 3.36 s | 12.75 s | 5.82 s |
| context_menu_trap | **1.34 s** | 43.85 s | 3.02 s | 1.85 s | 2.74 s | 10.45 s | 5.40 s |
| control_inventory | **2.47 s** | — | 4.75 s | — | 6.69 s | 10.25 s | 5.97 s |
| date_picker | **1.29 s** | 45.67 s | 2.45 s | 1.85 s | 3.53 s | 8.22 s | 5.08 s |
| debounced_search | **2.46 s** | 23.94 s | 3.84 s | 3.62 s | 4.15 s | 11.24 s | 5.73 s |
| deferred_dialog | **2.24 s** | — | 3.46 s | 2.31 s | 3.36 s | — | 6.08 s |
| div_soup | **2.07 s** | 45.81 s | 3.28 s | 3.36 s | 4.10 s | 12.13 s | 5.24 s |
| filter_deep_link | **1.07 s** | 15.42 s | 1.61 s | 1.39 s | 1.44 s | 5.99 s | 3.89 s |
| gift_card_purchase | **1.08 s** | — | 2.25 s | 2.19 s | 2.48 s | 7.79 s | 4.29 s |
| iframe_form | **1.06 s** | — | 2.00 s | 2.18 s | 2.39 s | 8.43 s | 4.69 s |
| infinite_scroll | **3.83 s** | — | 5.53 s | 5.26 s | 4.41 s | 11.17 s | 9.46 s |
| kanban_board | **1.71 s** | — | 3.36 s | 3.02 s | 5.88 s | 10.10 s | 5.91 s |
| login_form | **1.66 s** | 46.65 s | 2.50 s | 2.38 s | 3.08 s | 10.32 s | 5.68 s |
| lying_labels | **0.97 s** | 21.06 s | 1.60 s | 1.40 s | 1.70 s | 6.39 s | 3.44 s |
| native_dialogs | **1.25 s** | — | 2.82 s | 2.42 s | 2.23 s | 9.01 s | 4.89 s |
| new_tab_flow | **1.24 s** | — | 2.43 s | 2.46 s | 2.85 s | 7.92 s | 4.77 s |
| newsletter_signup | **1.04 s** | 26.28 s | 1.90 s | 1.53 s | 1.90 s | 7.34 s | 4.31 s |
| onboarding_wizard | **4.05 s** | — | 5.79 s | 5.49 s | 11.51 s | 13.78 s | 10.51 s |
| order_history | **1.33 s** | 24.36 s | 2.48 s | 2.45 s | 2.95 s | 10.58 s | 5.27 s |
| otp_auto_advance | **1.18 s** | — | 2.42 s | 1.75 s | 2.09 s | 6.11 s | 3.76 s |
| overlay_trap | **1.98 s** | 24.62 s | 2.80 s | 2.80 s | 3.15 s | 10.39 s | 5.44 s |
| playbook_cleanup | **1.18 s** | 52.17 s | 2.57 s | 2.13 s | 2.57 s | 7.74 s | 3.62 s |
| price_sorting | **1.20 s** | 16.90 s | 2.24 s | 2.20 s | 2.29 s | 8.79 s | 4.89 s |
| product_reviews | **1.09 s** | 15.95 s | 2.21 s | 1.99 s | 1.98 s | 8.20 s | 4.26 s |
| promo_storefront | **2.58 s** | 45.38 s | 4.11 s | 3.50 s | 3.79 s | 10.35 s | 6.14 s |
| saved_addresses | **0.93 s** | 18.36 s | 1.88 s | 1.82 s | 1.97 s | 6.09 s | 3.54 s |
| shadow_dom_form | **1.27 s** | — | 2.29 s | 2.24 s | 2.34 s | 8.31 s | 4.72 s |
| stale_dom | **1.04 s** | — | 2.22 s | 2.33 s | — | 8.57 s | 4.52 s |
| sticky_chrome | **1.13 s** | — | 2.40 s | 1.82 s | 1.85 s | 7.91 s | 4.18 s |
| virtualized_table | **5.17 s** | — | 34.49 s | 42.68 s | — | 58.82 s | 78.92 s |
| wishlist | **1.78 s** | 46.66 s | 4.14 s | 3.27 s | 4.46 s | 13.76 s | 6.77 s |
| Whole app suite (sum) | **61.61 s** | — | 135.41 s | — | — | — | 255.97 s |
| App flows passed | **100%** | 56% | **100%** | 97% | 95% | 97% | **100%** |

</details>

### Chrome on a Pixel 7 emulator (Linux runner)

![Chrome on a Pixel 7 emulator (Linux runner)](docs/bench/chrome-on-a-pixel-7-emulator-linux-runner.svg)

Chromium on a Pixel 7 emulator (API 36, Google APIs): Chromium 159.0.8154.0 (org.chromium.chrome); GitHub ubuntu-latest runner (4 vCPU, 16 GB), Android emulator on KVM.

Not measured: maestro, which reads the page through Android's accessibility tree: from Chrome 158 an ordinary tab builds that tree only while an accessibility service runs, and Maestro's driver (its UiAutomation) suppresses every accessibility service while it is connected, so it sees no page.

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 32 | 8 | 0 | 40 |
| [playwright](https://github.com/microsoft/playwright) | 15 | 24 | 0 | 39 |
| [appium](https://github.com/appium/appium) | 1 | 1 | 5 | 7 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 4 | 27 | 31 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 0 | 0 | 8 | 8 |

![Chrome on a Pixel 7 emulator (Linux runner): every scenario](docs/bench/chrome-on-a-pixel-7-emulator-linux-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | playwright | puppeteer | selenium | appium |
|---|---:|---:|---:|---:|---:|
| Install size | **2.8 MB** | 14.0 MB | 27.2 MB | 25.7 MB | 147.7 MB |
| CLI start (--version) | **1 ms** | 248 ms | 101 ms | 65 ms | 66 ms |
| Peak host memory | **5.4 MB** | 139.5 MB | 83.9 MB | 69.6 MB | 208.1 MB |
| Host CPU time, whole suite | **1.56 s** | 31.97 s | 20.35 s | 18.83 s | 112.72 s |
| Runs passed | **99%** | **100%** | 94% | 71% | 70% |
| Run-to-run variation | 12.4% (SD 971 ms) | 4.2% (SD 351 ms) | 6.0% (SD 1138 ms) | 4.8% (SD 522 ms) | **4.0%** (SD 626 ms) |
| aria_hidden_flow | **6.98 s** | 7.23 s | 14.45 s | 9.25 s | — |
| async_states | **7.66 s** | 9.49 s | 19.79 s | 11.38 s | 14.75 s |
| cart_totals | **7.24 s** | 7.46 s | 18.41 s | 10.01 s | 14.99 s |
| checkout_review | **8.42 s** | **8.39 s** | 16.13 s | 10.86 s | 16.28 s |
| context_menu_trap | 10.23 s | **9.97 s** | 30.93 s | — | 21.12 s |
| control_inventory | **9.40 s** | 10.23 s | 26.00 s | — | 19.31 s |
| date_picker | **7.57 s** | 8.36 s | 22.92 s | 12.58 s | 16.12 s |
| debounced_search | 8.86 s | **8.67 s** | 17.46 s | — | 14.14 s |
| deferred_dialog | **8.08 s** | 8.58 s | 13.34 s | — | — |
| div_soup | **7.77 s** | 8.11 s | 23.81 s | 12.18 s | 16.57 s |
| filter_deep_link | **8.59 s** | 8.91 s | 15.35 s | 10.96 s | 16.01 s |
| gift_card_purchase | **7.91 s** | 8.18 s | 22.06 s | 10.50 s | 15.04 s |
| iframe_form | 8.25 s | **8.00 s** | 20.79 s | 11.59 s | 15.14 s |
| infinite_scroll | **10.14 s** | 10.55 s | 25.05 s | 14.86 s | 18.57 s |
| kanban_board | **9.28 s** | **9.23 s** | 27.08 s | — | — |
| login_form | 8.98 s | **7.72 s** | 26.42 s | 11.61 s | 15.04 s |
| lying_labels | **6.36 s** | 6.59 s | 13.80 s | — | 12.49 s |
| native_dialogs | **7.61 s** | **7.60 s** | 12.70 s | 8.97 s | 13.62 s |
| new_tab_flow | **8.59 s** | 8.87 s | 21.26 s | — | — |
| newsletter_signup | **7.71 s** | 7.88 s | 20.18 s | 10.15 s | 14.13 s |
| onboarding_wizard | **13.84 s** | 14.67 s | 99.38 s | 38.00 s | 44.27 s |
| order_history | **9.25 s** | 10.00 s | 21.50 s | 13.50 s | — |
| otp_auto_advance | **7.18 s** | 7.47 s | 15.49 s | 9.57 s | 13.71 s |
| overlay_trap | **7.44 s** | 7.76 s | 15.37 s | 10.45 s | — |
| playbook_cleanup | **7.33 s** | **7.38 s** | 22.42 s | 10.68 s | 14.32 s |
| price_sorting | **4.75 s** | 7.07 s | 13.31 s | 8.41 s | 12.80 s |
| product_reviews | **4.81 s** | 7.29 s | 12.13 s | 8.80 s | 13.30 s |
| promo_storefront | 10.13 s | **9.46 s** | 21.14 s | 13.16 s | — |
| saved_addresses | **7.59 s** | 7.76 s | 16.02 s | 9.61 s | 14.33 s |
| shadow_dom_form | **6.72 s** | 7.60 s | 17.93 s | 11.02 s | 14.46 s |
| stale_dom | 8.10 s | **7.71 s** | — | 11.29 s | 15.60 s |
| sticky_chrome | 9.53 s | **8.93 s** | 16.23 s | — | — |
| virtualized_table | 99.90 s | **53.40 s** | — | 87.66 s | 93.74 s |
| wishlist | **6.08 s** | 6.53 s | 15.80 s | 8.66 s | — |
| Whole app suite (sum) | 368.27 s | **333.09 s** | — | — | — |
| App flows passed | **99%** | **100%** | 94% | 71% | 70% |

</details>
<!-- benchmark-web-phone:end -->

<!-- benchmark-firefox:start -->
Each of the 126 performance events is a medal event. A performance metric is an event of its own on each platform and host (Firefox (Linux runner), Firefox (Windows runner), Firefox (macOS runner)), so a tool that wins on one and not another shows it. Written by `virtuoso-bench readme`, from GitHub Actions runs.

**Performance**

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 84 | 31 | 5 | 120 |
| [playwright](https://github.com/microsoft/playwright) | 55 | 52 | 7 | 114 |
| [e2e](https://github.com/tester-army/e2e) | 9 | 7 | 10 | 26 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 3 | 9 | 67 | 79 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 3 | 9 | 63 | 75 |
| [cypress](https://github.com/cypress-io/cypress) | 3 | 6 | 10 | 19 |

### Firefox (Linux runner)

![Firefox (Linux runner)](docs/bench/firefox-linux-runner.svg)

Firefox 161.0 (Playwright and e2e on Playwright's own Firefox build), headless, 1280 x 800; GitHub Linux runner.

Not measured: maestro: its web mode drives Chrome only (chromedriver and the Chrome DevTools Protocol).

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 37 | 1 | 3 | 41 |
| [playwright](https://github.com/microsoft/playwright) | 4 | 30 | 3 | 37 |
| [e2e](https://github.com/tester-army/e2e) | 3 | 2 | 3 | 8 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 1 | 5 | 22 | 28 |
| [cypress](https://github.com/cypress-io/cypress) | 1 | 2 | 3 | 6 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 3 | 20 | 23 |

![Firefox (Linux runner): every scenario](docs/bench/firefox-linux-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|
| Install size | **2.9 MB** | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 73.6 MB |
| CLI start (--version) | **1 ms** | 294 ms | 112 ms | 77 ms | 22 ms | 24 ms |
| Peak host memory | 442.5 MB | **371.6 MB** | 494.5 MB | 516.7 MB | 516.2 MB | **375.1 MB** |
| Host CPU time, whole suite | 133.50 s | **96.68 s** | 223.75 s | 169.77 s | 343.17 s | 155.06 s |
| Runs passed | **100%** | 97% | 97% | 97% | 97% | **100%** |
| Run-to-run variation | 2.8% (SD 58 ms) | 3.8% (SD 98 ms) | 4.0% (SD 106 ms) | 4.1% (SD 112 ms) | **1.3%** (SD 81 ms) | 1.8% (SD 70 ms) |
| aria_hidden_flow | **1.82 s** | 2.37 s | 2.47 s | 2.50 s | 5.91 s | 3.87 s |
| async_states | **3.72 s** | 3.95 s | 4.26 s | 4.35 s | 7.70 s | 5.27 s |
| cart_totals | **1.85 s** | 2.25 s | 2.48 s | 2.50 s | 5.46 s | 3.55 s |
| checkout_review | **2.08 s** | 2.69 s | 2.75 s | 2.76 s | 6.88 s | 4.26 s |
| context_menu_trap | **1.70 s** | 2.08 s | 2.49 s | 2.55 s | 5.35 s | 3.39 s |
| control_inventory | **2.38 s** | 3.14 s | 3.40 s | 3.73 s | 6.54 s | 4.10 s |
| date_picker | **1.85 s** | 2.50 s | 2.67 s | 2.95 s | 6.16 s | 3.98 s |
| debounced_search | **2.96 s** | 3.37 s | 3.49 s | 3.52 s | 6.75 s | 4.53 s |
| deferred_dialog | **2.76 s** | 3.41 s | 3.26 s | 3.41 s | — | 4.62 s |
| div_soup | **2.19 s** | 3.01 s | 3.59 s | 3.44 s | 7.37 s | 4.63 s |
| filter_deep_link | **1.69 s** | 1.72 s | 2.15 s | 2.10 s | 5.22 s | 3.25 s |
| gift_card_purchase | **1.86 s** | 1.99 s | 2.57 s | 2.39 s | 5.18 s | 3.15 s |
| iframe_form | **1.78 s** | 2.31 s | 2.42 s | 2.28 s | 5.73 s | 3.89 s |
| infinite_scroll | **3.83 s** | 4.35 s | 4.58 s | 4.62 s | 7.88 s | 6.25 s |
| kanban_board | 2.81 s | **2.35 s** | 2.58 s | 3.41 s | 5.84 s | 3.55 s |
| login_form | **2.20 s** | 2.79 s | 3.11 s | 2.81 s | 7.29 s | 4.46 s |
| lying_labels | **1.71 s** | 2.05 s | 2.22 s | 2.25 s | 5.39 s | 3.38 s |
| native_dialogs | **1.68 s** | 2.04 s | 2.41 s | 2.41 s | 5.02 s | 3.15 s |
| new_tab_flow | 6.82 s | **2.47 s** | **2.51 s** | 2.70 s | 5.86 s | 3.85 s |
| newsletter_signup | **1.78 s** | 2.13 s | 2.31 s | 2.26 s | 5.58 s | 3.51 s |
| onboarding_wizard | **3.03 s** | 3.88 s | 3.90 s | 4.85 s | 9.08 s | 5.53 s |
| order_history | **2.10 s** | 2.79 s | 2.82 s | 2.98 s | 7.04 s | 4.43 s |
| otp_auto_advance | **2.05 s** | 2.83 s | 2.65 s | 2.67 s | 5.64 s | 3.66 s |
| overlay_trap | **2.17 s** | 2.27 s | 2.64 s | 2.73 s | 5.65 s | 3.37 s |
| playbook_cleanup | **1.94 s** | 2.38 s | 2.49 s | 2.81 s | 5.95 s | 4.14 s |
| price_sorting | **1.64 s** | 1.95 s | 2.18 s | 2.18 s | 5.38 s | 3.38 s |
| product_reviews | **1.66 s** | 2.00 s | 2.19 s | 2.16 s | 5.06 s | 3.18 s |
| promo_storefront | **3.26 s** | 3.68 s | 3.92 s | 4.00 s | 8.18 s | 5.13 s |
| saved_addresses | **1.64 s** | 2.01 s | 2.46 s | 2.61 s | 5.24 s | 3.34 s |
| shadow_dom_form | **1.69 s** | 1.96 s | 2.40 s | 2.30 s | 5.22 s | 3.14 s |
| stale_dom | **1.80 s** | 2.30 s | 2.50 s | 2.69 s | 5.82 s | 3.90 s |
| sticky_chrome | **1.73 s** | 2.13 s | 2.26 s | 2.25 s | 5.45 s | 3.49 s |
| virtualized_table | **5.25 s** | — | — | — | 17.63 s | 25.32 s |
| wishlist | **2.16 s** | 2.89 s | 2.96 s | 3.40 s | 7.15 s | 4.59 s |
| Whole app suite (sum) | **81.56 s** | — | — | — | — | 157.22 s |
| App flows passed | **100%** | 97% | 97% | 97% | 97% | **100%** |

</details>

### Firefox (Windows runner)

![Firefox (Windows runner)](docs/bench/firefox-windows-runner.svg)

Firefox 161.0 (Playwright and e2e on Playwright's own Firefox build), headless, 1280 x 800; GitHub Windows runner.

Not measured: maestro: its web mode drives Chrome only (chromedriver and the Chrome DevTools Protocol).

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [playwright](https://github.com/microsoft/playwright) | 24 | 11 | 3 | 38 |
| [virtuoso](https://github.com/marksmayo/virtuoso) | 22 | 18 | 0 | 40 |
| [e2e](https://github.com/tester-army/e2e) | 3 | 3 | 6 | 12 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 4 | 3 | 7 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 0 | 1 | 29 | 30 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 1 | 25 | 26 |

![Firefox (Windows runner): every scenario](docs/bench/firefox-windows-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|
| Install size | **2.5 MB** | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 78.4 MB |
| CLI start (--version) | **6 ms** | 332 ms | 186 ms | 131 ms | 43 ms | 43 ms |
| Peak host memory | **6.6 MB** | 96.0 MB | 67.6 MB | 51.5 MB | 36.5 MB | 36.6 MB |
| Host CPU time, whole suite | **168.92 s** | 185.42 s | 374.25 s | 365.00 s | 600.17 s | 287.27 s |
| Runs passed | **100%** | 97% | 97% | 97% | 97% | **100%** |
| Run-to-run variation | 12.7% (SD 883 ms) | 8.5% (SD 388 ms) | 9.6% (SD 569 ms) | 9.0% (SD 522 ms) | 6.6% (SD 981 ms) | **5.0%** (SD 335 ms) |
| aria_hidden_flow | **3.56 s** | **3.56 s** | 4.70 s | 4.73 s | 9.11 s | 5.02 s |
| async_states | 5.60 s | **4.98 s** | 6.59 s | 6.54 s | 12.42 s | 6.54 s |
| cart_totals | **3.65 s** | **3.65 s** | 4.73 s | 4.82 s | 9.87 s | 5.22 s |
| checkout_review | **3.62 s** | **3.58 s** | 4.66 s | 4.74 s | 11.04 s | 5.25 s |
| context_menu_trap | **4.28 s** | 4.45 s | 6.16 s | 6.25 s | 12.41 s | 6.43 s |
| control_inventory | **4.43 s** | 4.86 s | 6.06 s | 6.33 s | 13.35 s | 7.10 s |
| date_picker | 4.01 s | **3.85 s** | 5.21 s | 5.23 s | 10.04 s | 5.58 s |
| debounced_search | 4.85 s | **4.45 s** | 5.67 s | 5.73 s | 11.12 s | 6.17 s |
| deferred_dialog | 4.63 s | **4.43 s** | 5.51 s | 5.62 s | — | 6.02 s |
| div_soup | **3.65 s** | **3.66 s** | 5.17 s | 4.91 s | 11.06 s | 5.51 s |
| filter_deep_link | 3.93 s | **3.35 s** | 4.99 s | 4.95 s | 11.96 s | 5.95 s |
| gift_card_purchase | **3.70 s** | 4.04 s | 4.81 s | 4.78 s | 12.01 s | 6.14 s |
| iframe_form | **3.57 s** | 3.78 s | 4.66 s | 4.62 s | 8.90 s | 5.28 s |
| infinite_scroll | 5.79 s | **5.53 s** | 6.95 s | 6.82 s | 12.50 s | 7.82 s |
| kanban_board | 4.48 s | **3.69 s** | 4.77 s | 5.37 s | 9.98 s | 5.39 s |
| login_form | 3.90 s | **3.64 s** | 4.60 s | 4.59 s | 10.74 s | 5.36 s |
| lying_labels | **3.81 s** | 4.06 s | 5.04 s | 5.17 s | 12.25 s | 6.10 s |
| native_dialogs | 3.83 s | **3.58 s** | 4.73 s | 4.92 s | 11.79 s | 6.06 s |
| new_tab_flow | 8.68 s | **3.79 s** | 4.90 s | 4.88 s | 9.48 s | 5.16 s |
| newsletter_signup | 3.59 s | **3.35 s** | 4.66 s | 4.58 s | 10.01 s | 5.05 s |
| onboarding_wizard | **4.49 s** | 5.49 s | 5.91 s | 7.13 s | 13.13 s | 7.75 s |
| order_history | 3.69 s | **3.47 s** | 4.69 s | 4.65 s | 10.52 s | 5.36 s |
| otp_auto_advance | 4.25 s | **4.14 s** | 5.60 s | 5.49 s | 12.49 s | 6.27 s |
| overlay_trap | 4.12 s | **3.98 s** | 5.13 s | 5.01 s | 12.32 s | 6.10 s |
| playbook_cleanup | **3.71 s** | 3.79 s | 5.93 s | 5.91 s | 9.54 s | 5.60 s |
| price_sorting | 3.81 s | **3.06 s** | 4.94 s | 5.40 s | 10.14 s | 4.75 s |
| product_reviews | 3.53 s | **3.20 s** | 4.69 s | 5.68 s | 9.48 s | 5.13 s |
| promo_storefront | **4.75 s** | 5.08 s | 5.67 s | 5.67 s | 11.68 s | 5.90 s |
| saved_addresses | **3.87 s** | **3.93 s** | 5.04 s | 4.89 s | 12.05 s | 6.03 s |
| shadow_dom_form | **3.53 s** | 3.70 s | 4.65 s | 4.73 s | 12.00 s | 6.02 s |
| stale_dom | 3.74 s | **3.54 s** | 4.82 s | 4.86 s | 9.31 s | 5.10 s |
| sticky_chrome | 3.79 s | **3.17 s** | 4.83 s | 4.90 s | 10.26 s | 4.99 s |
| virtualized_table | **7.57 s** | — | — | — | 22.40 s | 30.48 s |
| wishlist | 3.67 s | **3.57 s** | 4.69 s | 4.84 s | 10.89 s | 5.39 s |
| Whole app suite (sum) | **146.10 s** | — | — | — | — | 222.02 s |
| App flows passed | **100%** | 97% | 97% | 97% | 97% | **100%** |

</details>

### Firefox (macOS runner)

![Firefox (macOS runner)](docs/bench/firefox-macos-runner.svg)

Firefox 161.0 (Playwright and e2e on Playwright's own Firefox build), headless, 1280 x 800; GitHub macOS runner.

Not measured: maestro: its web mode drives Chrome only (chromedriver and the Chrome DevTools Protocol).

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [playwright](https://github.com/microsoft/playwright) | 27 | 11 | 1 | 39 |
| [virtuoso](https://github.com/marksmayo/virtuoso) | 25 | 12 | 2 | 39 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 3 | 5 | 18 | 26 |
| [e2e](https://github.com/tester-army/e2e) | 3 | 2 | 1 | 6 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 2 | 3 | 16 | 21 |
| [cypress](https://github.com/cypress-io/cypress) | 2 | 0 | 4 | 6 |

![Firefox (macOS runner): every scenario](docs/bench/firefox-macos-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|
| Install size | **2.4 MB** | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 66.6 MB |
| CLI start (--version) | **4 ms** | 303 ms | 120 ms | 84 ms | 36 ms | 35 ms |
| Peak host memory | 593.4 MB | **465.8 MB** | 659.3 MB | 632.4 MB | 510.9 MB | **469.0 MB** |
| Host CPU time, whole suite | **176.38 s** | 190.72 s | 420.33 s | 249.24 s | 449.44 s | 272.98 s |
| Runs passed | **100%** | **98%** | **97%** | **99%** | **97%** | **100%** |
| Run-to-run variation | 12.6% (SD 562 ms) | **11.0%** (SD 470 ms) | 12.0% (SD 614 ms) | 12.7% (SD 653 ms) | 12.7% (SD 1595 ms) | 11.4% (SD 789 ms) |
| aria_hidden_flow | **3.87 s** | **3.92 s** | 5.22 s | 4.62 s | 13.01 s | 7.09 s |
| async_states | 6.36 s | **5.85 s** | 6.88 s | 6.46 s | 16.23 s | 8.77 s |
| cart_totals | 3.03 s | **2.80 s** | 3.62 s | 3.77 s | 7.83 s | 4.78 s |
| checkout_review | **3.99 s** | **4.05 s** | 4.97 s | 5.14 s | 12.52 s | 6.85 s |
| context_menu_trap | 6.14 s | **5.99 s** | 7.87 s | 6.67 s | 18.96 s | 10.36 s |
| control_inventory | **6.46 s** | **6.54 s** | 7.60 s | 7.78 s | 16.97 s | 9.75 s |
| date_picker | **3.93 s** | 4.52 s | 5.90 s | 5.13 s | 12.49 s | 7.60 s |
| debounced_search | 5.23 s | **5.08 s** | 5.75 s | 5.87 s | 13.86 s | 7.39 s |
| deferred_dialog | **3.72 s** | 4.02 s | 3.99 s | 4.70 s | — | 5.70 s |
| div_soup | **3.90 s** | 4.31 s | 5.72 s | 4.84 s | 11.35 s | 6.91 s |
| filter_deep_link | **4.97 s** | **4.94 s** | 7.18 s | 6.72 s | 17.90 s | 8.29 s |
| gift_card_purchase | 5.20 s | **5.05 s** | 6.03 s | 6.11 s | 14.65 s | 7.55 s |
| iframe_form | **3.48 s** | 3.96 s | 5.40 s | 4.30 s | 10.36 s | 6.60 s |
| infinite_scroll | **5.81 s** | **5.77 s** | 6.90 s | 6.84 s | 14.48 s | 9.74 s |
| kanban_board | 3.45 s | **2.55 s** | 2.76 s | 3.78 s | 7.47 s | 3.95 s |
| login_form | 4.02 s | **3.52 s** | 4.69 s | 5.46 s | 11.57 s | 5.84 s |
| lying_labels | **3.71 s** | 4.10 s | 4.68 s | 4.87 s | 12.29 s | 6.82 s |
| native_dialogs | **4.71 s** | **4.76 s** | 5.68 s | 7.37 s | 14.92 s | 7.45 s |
| new_tab_flow | 9.01 s | **4.14 s** | 5.13 s | 4.44 s | 12.56 s | 6.01 s |
| newsletter_signup | 4.33 s | **3.84 s** | 5.28 s | 5.19 s | 12.97 s | 6.98 s |
| onboarding_wizard | **3.43 s** | 4.16 s | 4.09 s | 5.34 s | 10.57 s | 5.95 s |
| order_history | 3.81 s | **3.72 s** | 5.00 s | 4.33 s | 11.00 s | 6.13 s |
| otp_auto_advance | **4.69 s** | 5.11 s | 5.16 s | 4.89 s | 11.89 s | 6.22 s |
| overlay_trap | 4.55 s | **3.92 s** | 4.89 s | 4.42 s | 10.58 s | 6.23 s |
| playbook_cleanup | **4.62 s** | 4.73 s | 6.17 s | 5.99 s | 13.85 s | 9.02 s |
| price_sorting | **4.04 s** | **4.04 s** | 5.18 s | 4.20 s | 12.73 s | 6.94 s |
| product_reviews | **2.31 s** | **2.33 s** | 2.76 s | 2.76 s | 6.44 s | 3.64 s |
| promo_storefront | 3.95 s | **3.74 s** | 4.27 s | 4.42 s | 9.33 s | 5.38 s |
| saved_addresses | **3.20 s** | 3.35 s | 4.41 s | 3.94 s | 10.49 s | 5.87 s |
| shadow_dom_form | 3.29 s | **2.93 s** | 3.63 s | 3.39 s | 8.74 s | 5.19 s |
| stale_dom | **3.41 s** | 3.71 s | 4.22 s | 4.58 s | 11.15 s | 6.46 s |
| sticky_chrome | **3.26 s** | **3.26 s** | 4.52 s | 4.04 s | 10.57 s | 5.35 s |
| virtualized_table | 5.95 s | — | — | **5.16 s** | 23.24 s | 26.50 s |
| wishlist | 3.22 s | **2.85 s** | 4.05 s | 3.90 s | 8.66 s | 5.51 s |
| Whole app suite (sum) | **149.06 s** | — | — | 171.38 s | — | 248.80 s |
| App flows passed | **100%** | **98%** | **97%** | **99%** | **97%** | **100%** |

</details>
<!-- benchmark-firefox:end -->

<!-- benchmark-firefox-phone:start -->
Each of the 126 performance events is a medal event. A performance metric is an event of its own on each platform and host (Firefox as a Pixel 7 (Linux runner), Firefox as a Pixel 7 (Windows runner), Firefox as a Pixel 7 (macOS runner)), so a tool that wins on one and not another shows it. Written by `virtuoso-bench readme`, from GitHub Actions runs.

**Performance**

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 88 | 29 | 2 | 119 |
| [playwright](https://github.com/microsoft/playwright) | 42 | 58 | 3 | 103 |
| [e2e](https://github.com/tester-army/e2e) | 9 | 7 | 8 | 24 |
| [cypress](https://github.com/cypress-io/cypress) | 4 | 6 | 10 | 20 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 3 | 13 | 66 | 82 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 3 | 11 | 53 | 67 |

### Firefox as a Pixel 7 (Linux runner)

![Firefox as a Pixel 7 (Linux runner)](docs/bench/firefox-as-a-pixel-7-linux-runner.svg)

Firefox 161.0 (Playwright and e2e on Playwright's own Firefox build), headless, emulating a pixel-7; GitHub Linux runner.

Not measured: maestro: its web mode drives Chrome only (chromedriver and the Chrome DevTools Protocol).

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 37 | 2 | 1 | 40 |
| [playwright](https://github.com/microsoft/playwright) | 3 | 30 | 2 | 35 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 3 | 3 | 23 | 29 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 3 | 3 | 20 | 26 |
| [e2e](https://github.com/tester-army/e2e) | 3 | 2 | 2 | 7 |
| [cypress](https://github.com/cypress-io/cypress) | 3 | 1 | 2 | 6 |

![Firefox as a Pixel 7 (Linux runner): every scenario](docs/bench/firefox-as-a-pixel-7-linux-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|
| Install size | **2.9 MB** | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 73.6 MB |
| CLI start (--version) | **2 ms** | 299 ms | 113 ms | 77 ms | 24 ms | 23 ms |
| Peak host memory | 452.0 MB | **368.2 MB** | 510.5 MB | 501.7 MB | 516.1 MB | **370.5 MB** |
| Host CPU time, whole suite | 161.35 s | **118.45 s** | 272.04 s | 198.43 s | 415.63 s | 193.46 s |
| Runs passed | **100%** | 91% | **97%** | **99%** | **97%** | **100%** |
| Run-to-run variation | 3.3% (SD 76 ms) | 1.8% (SD 52 ms) | 3.8% (SD 119 ms) | 2.9% (SD 89 ms) | **1.3%** (SD 91 ms) | 1.3% (SD 63 ms) |
| aria_hidden_flow | **2.18 s** | 2.64 s | 3.08 s | 3.10 s | 6.54 s | 4.09 s |
| async_states | **4.19 s** | 4.55 s | 4.82 s | 4.96 s | 9.29 s | 6.14 s |
| cart_totals | **2.27 s** | 2.92 s | 3.04 s | 3.10 s | 7.38 s | 4.72 s |
| checkout_review | **2.09 s** | 2.77 s | 3.12 s | 2.92 s | 6.96 s | 4.45 s |
| context_menu_trap | **1.81 s** | 2.05 s | 2.65 s | 2.49 s | 5.39 s | 3.44 s |
| control_inventory | **3.06 s** | — | 4.01 s | 4.49 s | 8.48 s | 5.58 s |
| date_picker | **2.26 s** | 2.83 s | 3.25 s | 3.32 s | 6.97 s | 4.40 s |
| debounced_search | **3.43 s** | 3.95 s | 4.18 s | 4.18 s | 8.37 s | 5.37 s |
| deferred_dialog | **3.16 s** | 3.58 s | 3.86 s | 3.92 s | — | 5.60 s |
| div_soup | **2.15 s** | 2.99 s | 3.64 s | 3.29 s | 7.36 s | 4.83 s |
| filter_deep_link | **1.65 s** | 1.69 s | 2.13 s | 2.17 s | 5.11 s | 3.20 s |
| gift_card_purchase | **2.29 s** | 2.78 s | 3.18 s | 3.19 s | 7.12 s | 4.54 s |
| iframe_form | **2.16 s** | 2.72 s | 3.12 s | 2.85 s | 6.69 s | 4.35 s |
| infinite_scroll | **4.35 s** | 4.96 s | 5.16 s | 5.02 s | 9.46 s | 7.26 s |
| kanban_board | **3.16 s** | — | **3.10 s** | 3.96 s | 7.84 s | 4.91 s |
| login_form | **2.19 s** | 2.82 s | 2.95 s | 3.19 s | 7.25 s | 4.59 s |
| lying_labels | **1.71 s** | 1.99 s | 2.16 s | 2.42 s | 5.27 s | 3.33 s |
| native_dialogs | **2.20 s** | 2.83 s | 3.19 s | 3.27 s | 6.83 s | 4.55 s |
| new_tab_flow | 7.16 s | **2.76 s** | 3.22 s | 3.19 s | 6.66 s | 4.27 s |
| newsletter_signup | **2.26 s** | 2.78 s | 2.98 s | 2.93 s | 7.15 s | 4.34 s |
| onboarding_wizard | **3.77 s** | 4.72 s | 4.85 s | 5.59 s | 10.98 s | 7.31 s |
| order_history | **2.11 s** | 2.78 s | 2.86 s | 2.94 s | 6.97 s | 4.56 s |
| otp_auto_advance | **1.95 s** | 2.72 s | 2.54 s | 2.70 s | 5.35 s | 3.51 s |
| overlay_trap | **2.68 s** | 2.88 s | 3.51 s | 3.31 s | 7.39 s | 4.53 s |
| playbook_cleanup | **2.28 s** | 2.71 s | 3.40 s | 3.18 s | 6.76 s | 4.21 s |
| price_sorting | **2.06 s** | 2.51 s | 2.83 s | 2.83 s | 6.90 s | 4.23 s |
| product_reviews | **2.13 s** | 2.58 s | 2.95 s | 2.90 s | 7.25 s | 4.54 s |
| promo_storefront | **3.36 s** | 3.74 s | 3.97 s | 4.05 s | 8.36 s | 5.38 s |
| saved_addresses | **1.58 s** | 1.95 s | 2.17 s | 2.36 s | 5.02 s | 3.26 s |
| shadow_dom_form | **2.14 s** | 2.73 s | 3.16 s | 2.90 s | 7.05 s | 4.48 s |
| stale_dom | **2.16 s** | 2.69 s | 3.17 s | 3.18 s | 6.70 s | 4.19 s |
| sticky_chrome | **2.17 s** | 2.76 s | 3.13 s | 2.87 s | 6.94 s | 4.40 s |
| virtualized_table | 5.92 s | — | — | **5.66 s** | 21.95 s | 34.54 s |
| wishlist | **2.18 s** | 2.94 s | 3.32 s | 3.26 s | 7.33 s | 4.77 s |
| Whole app suite (sum) | **92.20 s** | — | — | 115.70 s | — | 187.86 s |
| App flows passed | **100%** | 91% | **97%** | **99%** | **97%** | **100%** |

</details>

### Firefox as a Pixel 7 (Windows runner)

![Firefox as a Pixel 7 (Windows runner)](docs/bench/firefox-as-a-pixel-7-windows-runner.svg)

Firefox 161.0 (Playwright and e2e on Playwright's own Firefox build), headless, emulating a pixel-7; GitHub Windows runner.

Not measured: maestro: its web mode drives Chrome only (chromedriver and the Chrome DevTools Protocol).

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 27 | 13 | 0 | 40 |
| [playwright](https://github.com/microsoft/playwright) | 19 | 15 | 0 | 34 |
| [e2e](https://github.com/tester-army/e2e) | 3 | 3 | 3 | 9 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 0 | 3 | 28 | 31 |
| [cypress](https://github.com/cypress-io/cypress) | 0 | 3 | 4 | 7 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 1 | 15 | 16 |

![Firefox as a Pixel 7 (Windows runner): every scenario](docs/bench/firefox-as-a-pixel-7-windows-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|
| Install size | **2.5 MB** | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 78.4 MB |
| CLI start (--version) | **5 ms** | 284 ms | 149 ms | 109 ms | 35 ms | 35 ms |
| Peak host memory | **6.6 MB** | 95.6 MB | 67.6 MB | 51.4 MB | 36.5 MB | 36.6 MB |
| Host CPU time, whole suite | **196.41 s** | 208.81 s | 414.94 s | 412.39 s | 667.28 s | 328.31 s |
| Runs passed | **100%** | 91% | 97% | 97% | 97% | **100%** |
| Run-to-run variation | 8.0% (SD 425 ms) | 3.7% (SD 147 ms) | 9.3% (SD 624 ms) | 11.3% (SD 810 ms) | 4.1% (SD 606 ms) | **2.5%** (SD 152 ms) |
| aria_hidden_flow | **3.64 s** | 3.82 s | 4.70 s | 4.84 s | 12.25 s | 5.91 s |
| async_states | **5.09 s** | **5.16 s** | 5.74 s | 5.87 s | 10.02 s | 6.27 s |
| cart_totals | **3.74 s** | 3.89 s | 5.11 s | 4.95 s | 12.28 s | 6.16 s |
| checkout_review | 4.25 s | **3.86 s** | 5.45 s | 5.75 s | 13.88 s | 6.38 s |
| context_menu_trap | **4.14 s** | **4.22 s** | 5.51 s | 5.94 s | 12.25 s | 6.59 s |
| control_inventory | **4.12 s** | — | 5.56 s | 5.77 s | 11.54 s | 6.16 s |
| date_picker | **3.84 s** | 4.11 s | 5.05 s | 5.28 s | 12.53 s | 6.39 s |
| debounced_search | **4.33 s** | **4.37 s** | 5.12 s | 5.17 s | 9.12 s | 5.58 s |
| deferred_dialog | 4.76 s | **4.40 s** | 5.99 s | 5.89 s | — | 6.76 s |
| div_soup | 4.52 s | **4.26 s** | 5.71 s | 5.99 s | 13.19 s | 6.80 s |
| filter_deep_link | 3.73 s | **3.36 s** | 4.87 s | 5.00 s | 12.12 s | 5.96 s |
| gift_card_purchase | 3.61 s | **3.43 s** | 4.80 s | 4.58 s | 10.53 s | 5.26 s |
| iframe_form | **3.69 s** | 4.03 s | 4.92 s | 5.10 s | 12.23 s | 6.23 s |
| infinite_scroll | **5.14 s** | **5.24 s** | 5.97 s | 5.81 s | 10.21 s | 7.23 s |
| kanban_board | **4.60 s** | — | 4.95 s | 5.76 s | 12.53 s | 6.28 s |
| login_form | 4.34 s | **4.18 s** | 5.49 s | 5.66 s | 12.83 s | 6.40 s |
| lying_labels | **3.71 s** | 3.89 s | 4.94 s | 4.96 s | 12.31 s | 6.18 s |
| native_dialogs | 3.60 s | **3.16 s** | 4.46 s | 4.60 s | 10.31 s | 5.18 s |
| new_tab_flow | 8.61 s | **4.03 s** | 4.93 s | 4.89 s | 12.27 s | 6.20 s |
| newsletter_signup | **3.02 s** | 3.30 s | 3.83 s | 3.97 s | 8.00 s | 4.70 s |
| onboarding_wizard | **4.59 s** | 5.83 s | 6.89 s | 7.25 s | 15.70 s | 9.18 s |
| order_history | 4.36 s | **4.04 s** | 5.30 s | 5.73 s | 12.91 s | 6.29 s |
| otp_auto_advance | **3.93 s** | 4.21 s | 5.15 s | 5.50 s | 12.43 s | 6.18 s |
| overlay_trap | 3.83 s | **3.55 s** | 4.94 s | 4.99 s | 10.77 s | 5.21 s |
| playbook_cleanup | **3.90 s** | 4.06 s | 5.60 s | 5.47 s | 12.30 s | 6.56 s |
| price_sorting | 3.03 s | **2.74 s** | 3.69 s | 3.97 s | 7.70 s | 4.39 s |
| product_reviews | 3.66 s | **3.39 s** | 5.03 s | 5.00 s | 12.17 s | 5.86 s |
| promo_storefront | 5.43 s | **5.09 s** | 6.96 s | 7.13 s | 13.71 s | 7.08 s |
| saved_addresses | **3.79 s** | 4.01 s | 4.84 s | 4.95 s | 12.08 s | 6.00 s |
| shadow_dom_form | 3.41 s | **3.16 s** | 4.29 s | 4.44 s | 10.10 s | 4.97 s |
| stale_dom | **3.69 s** | 3.91 s | 4.82 s | 4.94 s | 12.16 s | 6.17 s |
| sticky_chrome | **2.99 s** | 3.13 s | 3.80 s | 4.14 s | 8.03 s | 4.84 s |
| virtualized_table | **8.03 s** | — | — | — | 26.00 s | 36.08 s |
| wishlist | **4.22 s** | **4.17 s** | 5.77 s | 5.66 s | 12.94 s | 6.45 s |
| Whole app suite (sum) | **145.32 s** | — | — | — | — | 237.89 s |
| App flows passed | **100%** | 91% | 97% | 97% | 97% | **100%** |

</details>

### Firefox as a Pixel 7 (macOS runner)

![Firefox as a Pixel 7 (macOS runner)](docs/bench/firefox-as-a-pixel-7-macos-runner.svg)

Firefox 161.0 (Playwright and e2e on Playwright's own Firefox build), headless, emulating a pixel-7; GitHub macOS runner.

Not measured: maestro: its web mode drives Chrome only (chromedriver and the Chrome DevTools Protocol).

| Tool | 🥇 | 🥈 | 🥉 | Total |
|---|---:|---:|---:|---:|
| [virtuoso](https://github.com/marksmayo/virtuoso) | 24 | 14 | 1 | 39 |
| [playwright](https://github.com/microsoft/playwright) | 20 | 13 | 1 | 34 |
| [e2e](https://github.com/tester-army/e2e) | 3 | 2 | 3 | 8 |
| [cypress](https://github.com/cypress-io/cypress) | 1 | 2 | 4 | 7 |
| [puppeteer](https://github.com/puppeteer/puppeteer) | 0 | 7 | 18 | 25 |
| [selenium](https://github.com/SeleniumHQ/selenium) | 0 | 7 | 15 | 22 |

![Firefox as a Pixel 7 (macOS runner): every scenario](docs/bench/firefox-as-a-pixel-7-macos-runner-scenarios.svg)

<details><summary>Every metric's scores</summary>

| Metric | virtuoso | playwright | puppeteer | selenium | cypress | e2e |
|---|---:|---:|---:|---:|---:|---:|
| Install size | **2.4 MB** | 14.0 MB | 27.2 MB | 25.7 MB | 18.3 MB | 66.6 MB |
| CLI start (--version) | **3 ms** | 289 ms | 117 ms | 88 ms | 31 ms | 36 ms |
| Peak host memory | 600.8 MB | **462.6 MB** | 656.5 MB | 600.4 MB | 511.2 MB | **465.4 MB** |
| Host CPU time, whole suite | **176.16 s** | 190.00 s | 261.21 s | 388.91 s | 438.01 s | 271.13 s |
| Runs passed | **100%** | 92% | 97% | 98% | 97% | **100%** |
| Run-to-run variation | 11.8% (SD 515 ms) | 12.2% (SD 498 ms) | 11.9% (SD 589 ms) | 10.4% (SD 498 ms) | **10.2%** (SD 1298 ms) | 11.1% (SD 751 ms) |
| aria_hidden_flow | **3.60 s** | 3.68 s | 5.63 s | 4.57 s | 11.08 s | 6.85 s |
| async_states | **3.94 s** | **3.97 s** | 4.28 s | 4.56 s | 8.01 s | 5.20 s |
| cart_totals | 5.36 s | **4.93 s** | 6.26 s | 6.70 s | 16.97 s | 9.04 s |
| checkout_review | **3.90 s** | 3.99 s | 4.45 s | 4.44 s | 11.09 s | 6.36 s |
| context_menu_trap | 4.95 s | **3.90 s** | 6.09 s | 6.41 s | 15.56 s | 7.74 s |
| control_inventory | **6.04 s** | — | 8.83 s | 7.18 s | 18.44 s | 9.10 s |
| date_picker | **4.20 s** | 4.40 s | 4.79 s | 4.92 s | 11.13 s | 6.50 s |
| debounced_search | **3.13 s** | 3.42 s | 3.38 s | 3.76 s | 6.93 s | 4.51 s |
| deferred_dialog | 4.77 s | **4.63 s** | 5.41 s | 5.36 s | — | 7.82 s |
| div_soup | 4.97 s | **4.20 s** | 5.73 s | 4.56 s | 12.24 s | 6.85 s |
| filter_deep_link | 5.27 s | **4.61 s** | 5.88 s | 5.18 s | 14.68 s | 7.70 s |
| gift_card_purchase | 5.08 s | **4.41 s** | 6.34 s | 5.90 s | 16.76 s | 8.14 s |
| iframe_form | **3.45 s** | 4.21 s | 4.65 s | 4.54 s | 11.28 s | 6.38 s |
| infinite_scroll | **3.84 s** | 4.23 s | 4.19 s | 4.19 s | 7.13 s | 5.66 s |
| kanban_board | **4.30 s** | — | 4.49 s | 5.26 s | 10.82 s | 5.23 s |
| login_form | 4.30 s | **3.93 s** | 4.46 s | 4.28 s | 10.81 s | 6.57 s |
| lying_labels | 4.65 s | **4.12 s** | 5.19 s | 5.25 s | 13.13 s | 5.94 s |
| native_dialogs | 4.91 s | **4.70 s** | 4.95 s | 5.28 s | 13.93 s | 7.03 s |
| new_tab_flow | 9.05 s | **4.37 s** | 5.02 s | 4.96 s | 12.15 s | 6.76 s |
| newsletter_signup | **1.75 s** | 1.88 s | 2.09 s | 2.20 s | 5.13 s | 2.97 s |
| onboarding_wizard | **4.64 s** | 5.63 s | 5.29 s | 7.01 s | 15.37 s | 7.34 s |
| order_history | **3.21 s** | 3.44 s | 4.29 s | 4.41 s | 10.44 s | 5.95 s |
| otp_auto_advance | 4.25 s | **4.00 s** | 4.84 s | 5.30 s | 11.85 s | 5.81 s |
| overlay_trap | 5.05 s | **4.60 s** | 5.00 s | 5.22 s | 13.95 s | 6.76 s |
| playbook_cleanup | 4.69 s | **4.30 s** | 6.12 s | 5.82 s | 13.76 s | 7.19 s |
| price_sorting | **1.68 s** | 1.86 s | 2.00 s | 2.05 s | 4.62 s | 3.01 s |
| product_reviews | 2.99 s | **2.88 s** | 4.25 s | 3.72 s | 8.78 s | 5.07 s |
| promo_storefront | **4.58 s** | **4.65 s** | 5.43 s | 4.75 s | 10.67 s | 6.30 s |
| saved_addresses | 4.52 s | **4.16 s** | 4.75 s | 5.06 s | 13.44 s | 8.37 s |
| shadow_dom_form | 4.50 s | **4.33 s** | 5.74 s | 5.07 s | 12.87 s | 6.74 s |
| stale_dom | **3.21 s** | **3.15 s** | 3.98 s | 3.78 s | 9.26 s | 5.27 s |
| sticky_chrome | **1.64 s** | 1.82 s | 1.95 s | 2.09 s | 4.65 s | 2.87 s |
| virtualized_table | **8.34 s** | — | — | — | 31.29 s | 31.40 s |
| wishlist | **2.49 s** | 2.57 s | 2.94 s | 2.98 s | 7.12 s | 4.07 s |
| Whole app suite (sum) | **147.23 s** | — | — | — | — | 238.49 s |
| App flows passed | **100%** | 92% | 97% | 98% | 97% | **100%** |

</details>
<!-- benchmark-firefox-phone:end -->



## License

MIT, see [LICENSE](LICENSE). The faker word lists in `crates/virtuoso/src/datafaker` come from
Datafaker and keep its Apache 2.0 license.

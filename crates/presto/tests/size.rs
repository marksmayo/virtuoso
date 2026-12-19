//! Install size: the binary is everything a user installs (the agent is embedded), and the
//! benchmark measures it. Release builds only:
//!
//!   cargo test --release -p presto --test size
//!
//! PRESTO_SIZE_BIN checks another build (the Linux release in WSL) against its own budget.

#[cfg(not(debug_assertions))]
mod release {
    /// The size the binary must not exceed: lowered with each saving, so a change that
    /// grows the binary fails here. Windows (MSVC) and Linux (static musl) differ. Raised by
    /// 50 KB each for the web backend (Chrome over its DevTools Protocol), 2026-11-16. Windows
    /// raised again, to 2_326_000, 2026-11-22: the web work since (PRs #4 to #15, ~37 KB) went
    /// over it unnoticed, as this test is not run in CI; Linux stayed within its budget.
    /// Both raised to 2_500_000, 2026-11-27, by the owner's decision: main was already at
    /// 2_358_784 on Windows, and the Firefox (WebDriver BiDi) and Safari (WebDriver classic)
    /// backends add about 50 KB and 42 KB.
    #[cfg(windows)]
    const BUDGET: u64 = 2_500_000;
    #[cfg(not(windows))]
    const BUDGET: u64 = 2_500_000;

    fn binary() -> (String, Vec<u8>) {
        let path = std::env::var("PRESTO_SIZE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_presto").to_string());
        let bytes = std::fs::read(&path).unwrap();
        (path, bytes)
    }

    #[test]
    fn the_binary_fits_its_budget() {
        let (path, bytes) = binary();
        let n = bytes.len() as u64;
        assert!(n <= BUDGET, "{path} is {n} bytes, over the budget of {BUDGET}");
    }
}

#[cfg(not(debug_assertions))]
mod linked {
    fn binary() -> Vec<u8> {
        std::fs::read(std::env::var("PRESTO_SIZE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_presto").to_string())).unwrap()
    }

    fn contains(hay: &[u8], needle: &[u8]) -> bool {
        hay.windows(needle.len()).any(|w| w == needle)
    }

    #[test]
    fn no_name_resolver_is_linked() {
        // Every address presto connects to is a loopback IP: resolving "127.0.0.1" pulled in
        // getaddrinfo, and with static glibc its NSS and dlopen machinery (~140 KB).
        assert!(!contains(&binary(), b"getaddrinfo"));
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn no_ios_code_or_agent_sources_off_macos() {
        // Simulators need xcrun, which only a Mac has: elsewhere the iOS driving code and the
        // agent's Swift sources it builds from (~113 KB) could never run.
        let b = binary();
        assert!(!contains(&b, b"import XCTest"), "the iOS agent's sources are embedded");
        // (not "simctl" alone: the no-device message names `xcrun simctl list` on every platform)
        assert!(!contains(&b, b"simctl's device list"), "the iOS simulator code is linked");
    }
}

#[test]
fn the_embedded_agent_fits_its_budget() {
    // Shrunk by R8 (unused code removed, names shortened); only Main is kept by name.
    // Raised to 16_300, 2026-11-28, for the agent's reliable start on the Windows runner (#115).
    // Raised again, 2026-11-28, for typing that never sends a key twice (a field short of its
    // keys is repaired only once they cannot still be on their way; typing sent again after a
    // lost agent goes on from what the field shows): the jar is 16_346 with both.
    // Raised again, 2026-11-28, for the deep-link settle (M035: a link's settle ends 100 ms after
    // the app's last event): the jar is 16_450 with it.
    // The APK of the builds that start the agent as an instrumentation (Windows: the Linux and
    // macOS builds embed the jar, unchanged), 2026-12-17: a manifest, a signing block, and the
    // instrumentation class: 19_507 signed by build.rs with no gap before the signing block.
    // Raised for the non-instrument jar, 2026-12-18, for the token the agent makes and says on its ready
    // line (not in its command line): a measured bump, see the pull request.
    #[cfg(not(instrument))]
    const AGENT_BUDGET: usize = 16_600;
    // Raised to 19_690, 2026-12-18, for the token the instrumentation makes and says on its ready
    // line (not in its command line): the APK is 19_638 with it.
    #[cfg(instrument)]
    const AGENT_BUDGET: usize = 19_690;
    let n = presto::android::AGENT_JAR.len();
    assert!(n > 0 && n <= AGENT_BUDGET, "the agent jar is {n} bytes, over the budget of {AGENT_BUDGET}");
}

#[test]
fn the_built_agent_is_kept_for_other_builds_of_the_same_sources() {
    // Under target/presto-agent, named by a hash of what went into it: another profile, or a
    // build script run again for an iOS change, copies it instead of running javac and R8.
    if std::env::var_os("PRESTO_AGENT_JAR").is_some() || presto::android::AGENT_JAR.is_empty() {
        return;
    }
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("../presto-agent");
    // A CI cache can bring back a build without the folder; the build script, up to date, is
    // not run again to make it. The folder there without this jar is what fails.
    if !dir.exists() {
        eprintln!("{} is not there (a restored build): nothing to check", dir.display());
        return;
    }
    let kept = std::fs::read_dir(&dir).map(|d| d.flatten().any(|e| std::fs::read(e.path()).is_ok_and(|b| b == presto::android::AGENT_JAR)));
    assert!(kept.unwrap_or(false), "no copy of the embedded agent in {}", dir.display());
}

/// The Linux release as `bench/ci/build-linux.sh` builds it (bench/build.sh installs it in WSL as
/// /opt/bench/presto; PRESTO_SIZE_BIN points here at it).
#[cfg(all(not(debug_assertions), target_os = "linux"))]
mod linux {
    fn binary() -> Vec<u8> {
        std::fs::read(std::env::var("PRESTO_SIZE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_presto").to_string())).unwrap()
    }

    /// What the Linux release must not exceed: the file the benchmark measures as the install
    /// size. Set 2026-12-17 for the build that rebuilds std (nightly, -Zbuild-std; no backtrace
    /// code, no panic messages), packs the embedded text and has no unwinder: 2_016_624 in CI
    /// (2_578_288 before). Raised from 2_019_000 to 2_019_700 for the iOS text matching (#295) on
    /// top of the supply-chain guard's code: 2_019_536 in CI. QuickJS has been compiled with
    /// -DNDEBUG since (no asserts, leak report or bytecode dump text): 2_019_248 -> 1_973_648, a
    /// saving of 45_600. Gold on install size is within 2% of uiautomator's 1_980_258, that is
    /// |a - b| / max(a, b) <= 0.02 (crates/presto-bench/src/medals.rs `ties`), so up to
    /// 1_980_258 / 0.98 = 2_020_671; presto is now below uiautomator itself. Budget: measured
    /// plus about 1_050 of room for the other changes that add a few hundred bytes each.
    /// Raised from 1_974_700 to 1_976_200 for the bounded adb calls (android::output_bounded,
    /// +1_504 B, 1_975_152 in CI): `presto doctor` hung on a Windows runner without them.
    /// Raised from 1_976_200 to 1_980_900, 2026-12-19, for the release that embeds the agent as
    /// the signed APK of an installed app's instrumentation (build-linux.sh passes the
    /// `instrument` feature): 1_979_568 in CI, +4_416 B over the jar build; 1_980_336 after merging main (2026-12-19); about 560 B of room.
    /// Still within the gold line (2_020_671) and the policy cap (2_019_800).
    const LINUX_BUDGET: usize = 1_980_900;

    #[test]
    fn the_linux_release_fits_its_budget() {
        // Only the build of bench/ci/build-linux.sh is the Linux release: a plain `cargo build`
        // of it is bigger and meant to be.
        let Some(path) = std::env::var_os("PRESTO_SIZE_BIN") else { return };
        let n = std::fs::metadata(&path).unwrap().len() as usize;
        assert!(n <= LINUX_BUDGET, "{} is {n} bytes, over the Linux budget of {LINUX_BUDGET}", path.to_string_lossy());
    }

    fn contains(hay: &[u8], needle: &[u8]) -> bool {
        hay.windows(needle.len()).any(|w| w == needle)
    }

    #[test]
    fn the_linux_release_embeds_the_instrumented_agent() {
        // The device agent's peak memory is 40-50 MB lower as an installed app's instrumentation
        // than as an app_process jar, so the release carries the signed APK (APK Signature
        // Scheme v2's block magic is stored as is). Only the build of build-linux.sh is checked.
        if std::env::var_os("PRESTO_SIZE_BIN").is_none() {
            return;
        }
        assert!(contains(&binary(), b"APK Sig Block 42"), "the Linux release embeds the jar, not the APK");
    }

    #[test]
    fn the_linux_build_script_turns_on_the_instrumented_agent() {
        // Runs wherever the tests run (the check above needs the built release): the script
        // passes the `instrument` feature, except for the one build that needs the jar too.
        let script = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../bench/ci/build-linux.sh")).unwrap();
        assert!(script.contains("features='--features instrument'"), "build-linux.sh does not build with the instrument feature");
        assert!(script.contains("-Zbuild-std-features= $features"), "build-linux.sh does not pass the feature to cargo");
        assert!(script.contains("if [ -n \"$PRESTO_BUILD_APK\" ]; then features=; fi"), "PRESTO_BUILD_APK no longer keeps the jar build");
    }

    /// The ELF64 header's section table fields: (e_shoff, e_shentsize, e_shnum, e_shstrndx).
    fn section_table(b: &[u8]) -> (usize, usize, usize, usize) {
        let u16_at = |o: usize| u16::from_le_bytes(b[o..o + 2].try_into().unwrap()) as usize;
        let u64_at = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap()) as usize;
        (u64_at(0x28), u16_at(0x3a), u16_at(0x3c), u16_at(0x3e))
    }

    #[test]
    fn the_section_table_is_stripped() {
        // The kernel loads a static binary from its program headers: the section table and its
        // name strings (~1 KB) only feed tools like objdump. build-linux.sh cuts them off after
        // it has removed .eh_frame (~225 KB: panic=abort unwinds nothing), notes and comments.
        // Only the build of bench/ci/build-linux.sh is cut: a plain `cargo build` keeps its table.
        if std::env::var_os("PRESTO_SIZE_BIN").is_none() {
            return;
        }
        let b = binary();
        assert_eq!(section_table(&b), (0, 0, 0, 0));
        let u16_at = |o: usize| u16::from_le_bytes(b[o..o + 2].try_into().unwrap()) as usize;
        let u32_at = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let u64_at = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap()) as usize;
        let (phoff, phentsize, phnum) = (u64_at(0x20), u16_at(0x36), u16_at(0x38));
        let loaded = (0..phnum)
            .map(|i| phoff + i * phentsize)
            .filter(|&h| u32_at(h) == 1)
            .map(|h| u64_at(h + 8) + u64_at(h + 32))
            .max()
            .unwrap();
        assert_eq!(b.len(), loaded, "bytes after the last loaded segment");
    }

    #[test]
    fn quickjs_carries_no_asserts_or_debug_dumps() {
        // QuickJS is compiled with -DNDEBUG (CFLAGS in build-linux.sh): its assert() expressions,
        // leak report and bytecode dump text are dead weight in a release. Only the build of
        // bench/ci/build-linux.sh is checked: a plain `cargo build` keeps them.
        if std::env::var_os("PRESTO_SIZE_BIN").is_none() {
            return;
        }
        let b = binary();
        for text in ["Object leaks:", "Memory leak: %zd bytes lost", "JS_MODULE_STATUS_EVALUATING"] {
            assert!(!contains(&b, text.as_bytes()), "the Linux release still contains {text:?}");
        }
    }

    #[test]
    fn panic_messages_carry_no_build_paths() {
        assert!(!contains(&binary(), b"/.cargo/registry/src/"));
    }

    #[test]
    fn the_release_is_static() {
        // No loader, shared libraries, symbol binding or start-up relocations: a dynamic PIE
        // build took ~0.7-0.9 ms a --version in WSL, this one ~0.3 ms.
        let b = binary();
        let u16_at = |o: usize| u16::from_le_bytes(b[o..o + 2].try_into().unwrap()) as usize;
        let u32_at = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let u64_at = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap()) as usize;
        let (phoff, phentsize, phnum) = (u64_at(0x20), u16_at(0x36), u16_at(0x38));
        let types: Vec<u32> = (0..phnum).map(|i| u32_at(phoff + i * phentsize)).collect();
        // PT_DYNAMIC (2), PT_INTERP (3); e_type ET_EXEC (2), not a PIE's ET_DYN.
        assert!(!types.contains(&2) && !types.contains(&3), "program headers {types:?}");
        assert_eq!(u16_at(0x10), 2, "not a plain executable");
    }
}

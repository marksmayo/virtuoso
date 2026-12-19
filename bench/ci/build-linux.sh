#!/bin/sh
# Builds presto's Linux release the way the benchmark measures it, to the path given:
#   sh bench/ci/build-linux.sh out/presto
# Used by both Android bench workflows and, inside WSL, by bench/build.sh. Needs the rustup
# target x86_64-unknown-linux-musl, musl-tools, lld and binutils. Honours CARGO_TARGET_DIR.
#
# Each step measured (docs/install-size-backlog.md):
# - static musl: no dynamic loader, shared libc or start-up relocations, and none of glibc's
#   static NSS and stdio weight (-1.1 MB); non-PIE (relocation-model=static). --version took
#   ~0.3 ms in WSL against ~0.7-0.9 ms for the dynamic glibc PIE;
# - QuickJS compiled without unwind tables, without its asserts and debug dumps (-DNDEBUG), and
#   identical functions folded by lld;
# - no build id, and build paths taken out of panic messages;
# - std rebuilt on a pinned nightly without its backtrace code, panics that abort at once (see
#   the build step below);
# - after linking: .eh_frame (panic=abort unwinds nothing), notes and comments removed, then the
#   section table and its names cut off (the kernel loads from the program headers).
# - the agent embedded as the signed APK of an installed app's instrumentation (the `instrument`
#   feature, as the Windows build): the device agent's peak memory fell 128 -> 78 MB and
#   138 -> 91 MB against the app_process jar (a forked zygote child). The binary benchmarked is
#   the one released. PRESTO_BUILD_APK=1 (the Windows bench job's WSL build, which needs the jar
#   beside the APK) keeps the jar build. Devices that refuse `pm install` fall back to
#   app_process either way.
# --target keeps the flags off build scripts and proc-macros.
set -e
out=${1:?usage: build-linux.sh <output path>}
target=x86_64-unknown-linux-musl
repo=$(pwd)
registry=${CARGO_HOME:-$HOME/.cargo}/registry/src
export CC_x86_64_unknown_linux_musl=musl-gcc
export CFLAGS_x86_64_unknown_linux_musl='-fno-asynchronous-unwind-tables -fno-unwind-tables -fcf-protection=none -DNDEBUG'
# std is rebuilt on a pinned nightly (-Zbuild-std), at the size optimisation the release profile
# asks for, without its backtrace code (-Zbuild-std-features= leaves out std's defaults), and
# with panics that abort at once (-Cpanic=immediate-abort: no message, no backtrace, still a
# SIGABRT) and no source locations or derived Debug text in the binary (-Zlocation-detail=none,
# -Zfmt-debug=none), and the machine outliner folding repeated instruction runs. Measured
# 2,578,288 -> 2,096,912 bytes before the embedded text was compressed. Bump the nightly on
# purpose: a newer one can change what these flags save, or take a flag away.
nightly=${PRESTO_NIGHTLY:-nightly-2026-12-14}
features='--features instrument'
if [ -n "$PRESTO_BUILD_APK" ]; then features=; fi
rustup toolchain install "$nightly" --profile minimal --component rust-src --target $target >/dev/null
RUSTFLAGS="-C target-feature=+crt-static -C relocation-model=static -C link-arg=-fuse-ld=lld -C link-arg=-Wl,--icf=all -C link-arg=-Wl,--build-id=none -C link-arg=-Wl,-z,noseparate-code --remap-path-prefix=$registry/= --remap-path-prefix=$repo/= -Zlocation-detail=none -Zfmt-debug=none -Cpanic=immediate-abort -Zunstable-options -Cllvm-args=-enable-machine-outliner=always" \
  cargo "+$nightly" build --release -p presto --target $target -Zbuild-std=std,panic_abort -Zbuild-std-features= $features
cp "${CARGO_TARGET_DIR:-target}/$target/release/presto" "$out"
objcopy --remove-section .eh_frame --remove-section .eh_frame_hdr --remove-section .comment \
  --remove-section .note.stapsdt --remove-section .note.gnu.build-id "$out"
# The section table (and .shstrtab) sit after the last loaded segment: zero their ELF header fields
# (e_shoff, e_shentsize, e_shnum, e_shstrndx) and cut the file where that segment ends.
end=0
for f in $(readelf -lW "$out" | awk '$1=="LOAD"{print $2 "+" $5}'); do
  e=$((${f%+*} + ${f#*+}))
  if [ "$e" -gt "$end" ]; then end=$e; fi
done
printf '\0\0\0\0\0\0\0\0' | dd of="$out" bs=1 seek=40 conv=notrunc 2>/dev/null
printf '\0\0\0\0\0\0' | dd of="$out" bs=1 seek=58 conv=notrunc 2>/dev/null
truncate -s "$end" "$out"

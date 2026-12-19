#!/bin/sh
# Builds the two presto binaries the benchmark compares, embedding one agent jar:
#   target/release/presto.exe   native Windows build (builds the agent from agent/android)
#   /opt/bench/presto           Linux build in the WSL distribution: static musl
# Two builds with different agents on one device delete each other's jar and push their own on
# every run, so the Linux build takes the jar the Windows build just made. The Linux binary is
# then checked against its size budget (crates/presto/tests/size.rs).
#
# Needs musl-tools and lld in the distribution. Run from the repository root in Git Bash:
#   sh bench/build.sh
set -e
distro=${PRESTO_BENCH_WSL:-PrestoUbuntu}

cargo build --release -p presto
jar=$(ls -t target/release/build/presto-*/out/presto-agent.jar | head -n 1)
cp "$jar" bench/tools/presto-agent.jar

# Linux: the static musl release, built as the bench workflows build it (bench/ci/build-linux.sh,
# read without the CRLF a Windows checkout gives it).
repo=$(wsl -d "$distro" -u root -- wslpath -a "$(pwd -W)" | tr -d '\r')
MSYS_NO_PATHCONV=1 wsl -d "$distro" -u root -- sh -c "
  set -e
  . /root/.cargo/env
  cd '$repo'
  export PRESTO_AGENT_JAR='$repo/bench/tools/presto-agent.jar'
  export PRESTO_AGENT_APK='$repo/bench/tools/presto-agent.jar'
  tr -d '\r' < bench/ci/build-linux.sh | CARGO_TARGET_DIR=/root/presto-target sh -s /opt/bench/presto
  CARGO_TARGET_DIR=/root/presto-target-test PRESTO_SIZE_BIN=/opt/bench/presto \
    cargo test -q --release -p presto --test size --target x86_64-unknown-linux-musl
"
target/release/presto.exe --version
MSYS_NO_PATHCONV=1 wsl -d "$distro" -u root -- /opt/bench/presto --version

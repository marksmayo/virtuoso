#!/usr/bin/env bash
# peak-detail.sh: what the largest process of a run is made of (Linux; a diagnostic).
#
# Usage: bench/ci/peak-detail.sh <command...>
#
# Runs the command and every 100 ms reads /proc/<pid>/status of each process under it. At the
# end it prints, to stderr, one row per process: its type (a Chrome process's --type=, with a
# utility's sub-type; "browser" for Chrome's own; the program's name otherwise), its peak RSS
# (VmHWM, the figure wait4's ru_maxrss gives the bench), and at the sample its RSS was largest
# that RSS split into anonymous, file-backed and shared memory. For the largest process of all,
# the 15 mappings with the most RSS at its largest sample (from /proc/<pid>/smaps) follow, and
# its command line.
# Exit status: the command's.

set -u

[ "$#" -eq 0 ] && { echo "usage: $0 <command...>" >&2; exit 2; }

dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT

"$@" &
root=$!

descendants() {
  local p=$1 c
  echo "$p"
  for c in $(cat /proc/"$p"/task/*/children 2>/dev/null); do
    descendants "$c"
  done
}

kind() {
  local cmd t
  cmd=$(tr '\0' ' ' </proc/"$1"/cmdline 2>/dev/null)
  case "$cmd" in
    *--type=utility*--utility-sub-type=*|*--utility-sub-type=*--type=utility*)
      t=$(echo "$cmd" | grep -o -- '--utility-sub-type=[^ ]*' | head -1); echo "utility:${t#--utility-sub-type=}" ;;
    *--type=*) t=$(echo "$cmd" | grep -o -- '--type=[^ ]*' | head -1); echo "${t#--type=}" ;;
    *[Cc]hrome*|*[Cc]hromium*) echo browser ;;
    *) set -- $cmd ""; t=${1##*/}; echo "${t:-gone}" ;;
  esac
}

best=0
while kill -0 "$root" 2>/dev/null; do
  for p in $(descendants "$root"); do
    s=/proc/$p/status
    [ -r "$s" ] || continue
    read -r rss anon file shmem hwm < <(awk '/^VmRSS:/{r=$2} /^RssAnon:/{a=$2} /^RssFile:/{f=$2} /^RssShmem:/{s=$2} /^VmHWM:/{h=$2} END{print r+0, a+0, f+0, s+0, h+0}' "$s")
    [ -n "$rss" ] || continue
    [ -f "$dir/$p.kind" ] || kind "$p" >"$dir/$p.kind" || true
    old=$(cat "$dir/$p.max" 2>/dev/null || echo 0)
    echo "$hwm" >"$dir/$p.hwm"
    if [ "$rss" -gt "$old" ]; then
      echo "$rss" >"$dir/$p.max"
      echo "$anon $file $shmem" >"$dir/$p.split"
      if [ "$rss" -gt "$best" ]; then
        best=$rss
        echo "$p" >"$dir/best"
        tr '\0' ' ' </proc/"$p"/cmdline >"$dir/best.cmd" 2>/dev/null
        awk '/^[0-9a-f]+-[0-9a-f]+ /{name=$6; if (name=="") name="[anon]"} /^Rss:/{rss[name]+=$2} END{for (n in rss) if (rss[n] > 0) printf "%9.1f MB  %s\n", rss[n]/1024, n}' /proc/"$p"/smaps 2>/dev/null | sort -rn | head -15 >"$dir/best.maps"
      fi
    fi
  done
  sleep 0.1
done

wait "$root"
status=$?

{
  echo "peak-detail: each process's peak (VmHWM) and, at its largest sample, RSS = anon + file + shmem (MB):"
  for f in "$dir"/*.max; do
    [ -e "$f" ] || continue
    p=$(basename "$f" .max)
    read -r anon file shmem <"$dir/$p.split"
    printf "  %-44s pid %-7s peak %7.1f  rss %7.1f = anon %7.1f + file %6.1f + shmem %6.1f\n" "$(cat "$dir/$p.kind")" "$p" "$(($(cat "$dir/$p.hwm") * 10 / 1024))e-1" "$(($(cat "$f") * 10 / 1024))e-1" "$((anon * 10 / 1024))e-1" "$((file * 10 / 1024))e-1" "$((shmem * 10 / 1024))e-1"
  done | sort -k5 -rn
  if [ -f "$dir/best" ]; then
    echo "peak-detail: largest process $(cat "$dir/best") ($(cat "$dir/$(cat "$dir/best").kind")), its mappings with the most RSS:"
    sed 's/^/  /' "$dir/best.maps"
    echo "peak-detail: its command line: $(cat "$dir/best.cmd")"
  fi
} >&2

exit "$status"

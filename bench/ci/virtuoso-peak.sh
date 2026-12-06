#!/usr/bin/env bash
# virtuoso, run under peak-detail.sh (web-bench's peak_detail diagnostic): VIRTUOSO_PEAK_REAL_BIN.
exec bash "$(dirname "$0")/peak-detail.sh" "$VIRTUOSO_PEAK_REAL_BIN" "$@"

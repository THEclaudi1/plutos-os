#!/usr/bin/env bash
# A stub exporter: writes an empty zip (just the end-of-archive record) whatever it is asked.
# usage: stub-exporter.sh <in> <fmt> <out> --today YYYY-MM-DD
printf 'PK\005\006\000\000\000\000\000\000\000\000\000\000\000\000\000\000\000\000\000\000' > "$3"

#!/usr/bin/env bash
# "Exports" by copying the hand-made known-good file for that sample and format.
# usage: known-good-exporter.sh <in> <fmt> <out> --today YYYY-MM-DD
id=$(basename "$1"); id=${id%%.*}
src="$(dirname "$0")/known-good/$id.$2"
[ -f "$src" ] || { echo "no known-good file for $id.$2" >&2; exit 1; }
cp "$src" "$3"

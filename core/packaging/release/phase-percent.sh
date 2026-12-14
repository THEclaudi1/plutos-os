#!/bin/sh
# Prints the Phased-Update-Percentage for a release of a given age (R9).
#   phase-percent.sh AGE_HOURS [immediate]
# Under 24 hours -> 10, under 48 -> 25, under 96 -> 50, else 100.
# "immediate" (the release notes' first line is "Phasing: immediate") -> 100.
set -eu
usage() { echo "usage: phase-percent.sh AGE_HOURS [immediate]" >&2; exit 2; }
case "$#" in 1 | 2) ;; *) usage ;; esac
age=$1
case "$age" in '' | *[!0-9]*) usage ;; esac
[ "${#age}" -le 9 ] || usage
if [ "$#" -eq 2 ]; then
    [ "$2" = immediate ] || usage
    echo 100
    exit 0
fi
if [ "$age" -lt 24 ]; then echo 10
elif [ "$age" -lt 48 ]; then echo 25
elif [ "$age" -lt 96 ]; then echo 50
else echo 100
fi

"""Spike B, stands in for the partition module's output: it puts the "partitions" global
storage entry where Calamares's own `mount` module reads it, with one unformatted root
entry, so `mount` runs for real without any block device (P4b)."""
import libcalamares


def pretty_name():
    return "Pikko probe seed"


def run():
    gs = libcalamares.globalstorage
    gs.insert("firmwareType", "bios")
    gs.insert("partitions", [{
        "device": "/dev/null", "mountPoint": "/", "fs": "unformatted", "fsName": "unformatted",
        "claimed": True,
    }])
    return None

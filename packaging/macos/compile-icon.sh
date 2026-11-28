#!/bin/sh
# Bundle the packaged ICNS icon into the macOS Resources directory.
set -eu
resources="$1"
mkdir -p "$resources"
cp packaging/macos/Rustcord.icns "$resources/Rustcord.icns"

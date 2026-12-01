#!/bin/bash
# Removes FLint's programs and plugins for the current user. Your FLint data (sessions,
# versions, settings) in ~/Library/Application Support/dev.FLint.FLint is kept; delete that
# folder yourself if you want it gone too.
set -uo pipefail

BIN="$HOME/Library/Application Support/dev.FLint.FLint/bin"
LABEL="dev.flint.daemon"

launchctl bootout "gui/$(id -u)/$LABEL" 2>/dev/null || true
pkill -x flintd 2>/dev/null || true
pkill -x flint-daemon 2>/dev/null || true

rm -f "$HOME/Library/LaunchAgents/$LABEL.plist"
rm -rf "$HOME/Library/Audio/Plug-Ins/VST3/FLint.vst3"
rm -rf "$HOME/Library/Audio/Plug-Ins/Components/FLint.component"
rm -rf "$BIN"
killall -9 AudioComponentRegistrar 2>/dev/null || true

echo "FLint has been removed. Your data is still in:"
echo "  $HOME/Library/Application Support/dev.FLint.FLint"

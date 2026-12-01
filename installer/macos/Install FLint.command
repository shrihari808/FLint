#!/bin/bash
# Installs FLint for the current user (no administrator password needed).
#
#   ~/Library/Audio/Plug-Ins/VST3/FLint.vst3
#   ~/Library/Audio/Plug-Ins/Components/FLint.component     (Audio Unit)
#   ~/Library/Application Support/dev.FLint.FLint/bin/      (flint-daemon, flintd)
#   ~/Library/LaunchAgents/dev.flint.daemon.plist          (start FLint at login)
#
# Your FLint data (sessions, versions) is kept in ~/Library/Application Support/dev.FLint.FLint
# and is never removed by installing or uninstalling.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
PLUGINS="$HOME/Library/Audio/Plug-Ins"
BIN="$HOME/Library/Application Support/dev.FLint.FLint/bin"
LABEL="dev.flint.daemon"

echo "Installing FLint into your user Library..."

# Stop a running daemon so its files can be replaced.
launchctl bootout "gui/$(id -u)/$LABEL" 2>/dev/null || true
pkill -x flintd 2>/dev/null || true
pkill -x flint-daemon 2>/dev/null || true

mkdir -p "$PLUGINS/VST3" "$PLUGINS/Components" "$BIN"
rm -rf "$PLUGINS/VST3/FLint.vst3" "$PLUGINS/Components/FLint.component"
cp -R "$HERE/FLint.vst3" "$PLUGINS/VST3/"
cp -R "$HERE/FLint.component" "$PLUGINS/Components/"
cp "$HERE/flint-daemon" "$HERE/flintd" "$BIN/"
chmod +x "$BIN/flint-daemon" "$BIN/flintd"

# These beta builds are not notarized yet: clear the "downloaded from the internet" flag so
# macOS lets FL Studio load the plugin and the daemon run.
xattr -dr com.apple.quarantine "$PLUGINS/VST3/FLint.vst3" "$PLUGINS/Components/FLint.component" "$BIN" 2>/dev/null || true

# Start at login (writes the LaunchAgent), then start it now.
"$BIN/flint-daemon" autostart enable
launchctl bootstrap "gui/$(id -u)" "$HOME/Library/LaunchAgents/$LABEL.plist" 2>/dev/null || true

# Make Logic / FL Studio re-scan Audio Units.
killall -9 AudioComponentRegistrar 2>/dev/null || true

echo
echo "FLint is installed."
echo "Open FL Studio, then Options > Manage plugins > Find plugins, and add FLint to a mixer insert."
echo "To remove it later, run 'Uninstall FLint.command'."

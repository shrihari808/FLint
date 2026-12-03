#!/bin/bash
# Installs FLint for the current user (no administrator password needed).
#
#   ~/Library/Audio/Plug-Ins/VST3/FLint.vst3
#   ~/Library/Audio/Plug-Ins/Components/FLint.component     (Audio Unit)
#   ~/Library/Application Support/dev.FLint.FLint/bin/      (flint-daemon)
#   ~/Library/LaunchAgents/dev.flint.daemon.plist          (start FLint at login)
#
# Your FLint data (sessions, versions) is kept in ~/Library/Application Support/dev.FLint.FLint
# and is never removed by installing or uninstalling.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
PLUGINS="$HOME/Library/Audio/Plug-Ins"
BIN="$HOME/Library/Application Support/dev.FLint.FLint/bin"
LABEL="dev.flint.daemon"

# This script only works from the release download, where the built plugin and daemon sit next
# to it. The "Source code" archive on the release page has the script but nothing to install.
missing=""
for f in FLint.vst3 FLint.component flint-daemon; do
    [ -e "$HERE/$f" ] || missing="$missing $f"
done
if [ -n "$missing" ]; then
    echo "Can't install:$missing not found next to this script."
    echo
    echo "You probably downloaded the \"Source code\" archive. On the FLint release page, open"
    echo "Assets and download FLint-<version>-macos-universal.zip instead, unzip it, and run"
    echo "'Install FLint.command' from that folder."
    exit 1
fi

echo "Installing FLint into your user Library..."

# Stop a running daemon so its files can be replaced (flintd is the beta.1 name).
launchctl bootout "gui/$(id -u)/$LABEL" 2>/dev/null || true
pkill -x flintd 2>/dev/null || true
pkill -x flint-daemon 2>/dev/null || true

mkdir -p "$PLUGINS/VST3" "$PLUGINS/Components" "$BIN"
rm -rf "$PLUGINS/VST3/FLint.vst3" "$PLUGINS/Components/FLint.component"
cp -R "$HERE/FLint.vst3" "$PLUGINS/VST3/"
cp -R "$HERE/FLint.component" "$PLUGINS/Components/"
# beta.1 also shipped a second copy of the daemon named flintd. Remove it: the start-at-login
# entry would otherwise keep running the old binary.
rm -f "$BIN/flintd"
cp "$HERE/flint-daemon" "$BIN/"
chmod +x "$BIN/flint-daemon"

# These beta builds are not notarized yet: clear the "downloaded from the internet" flag so
# macOS lets FL Studio load the plugin and the daemon run.
xattr -dr com.apple.quarantine "$PLUGINS/VST3/FLint.vst3" "$PLUGINS/Components/FLint.component" "$BIN" 2>/dev/null || true

# Start at login (writes the LaunchAgent), then start it now.
if "$BIN/flint-daemon" autostart enable; then
    launchctl bootstrap "gui/$(id -u)" "$HOME/Library/LaunchAgents/$LABEL.plist" 2>/dev/null || true
else
    echo
    echo "Note: FLint is installed, but starting it at login could not be set up."
    echo "The FLint plugin starts it when needed; you can turn on start at login later in"
    echo "the plugin's Settings."
fi

# Make Logic / FL Studio re-scan Audio Units.
killall -9 AudioComponentRegistrar 2>/dev/null || true

echo
echo "FLint is installed."
echo "Open FL Studio, then Options > Manage plugins > Find plugins, and add FLint to a mixer insert."
echo "To remove it later, run 'Uninstall FLint.command'."

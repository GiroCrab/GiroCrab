#!/bin/bash
# Starts run.sh at login and restarts it if it ends. Run on the Mac, as the runner user, without sudo.
#   install-agent.sh          install and start
#   install-agent.sh remove   stop and remove
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
name=local.ci-mac-runner
plist=$HOME/Library/LaunchAgents/$name.plist
domain=gui/$(id -u)

launchctl bootout "$domain/$name" 2>/dev/null || true
if [ "${1:-}" = remove ]; then rm -f "$plist"; echo removed; exit 0; fi

mkdir -p "$HOME/Library/LaunchAgents"
cat > "$plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>$name</string>
<key>ProgramArguments</key><array>
<string>/usr/bin/caffeinate</string><string>-i</string><string>/bin/bash</string><string>$here/run.sh</string>
</array>
<key>RunAtLoad</key><true/>
<key>KeepAlive</key><true/>
<key>ThrottleInterval</key><integer>60</integer>
<key>ExitTimeOut</key><integer>60</integer>
<key>StandardOutPath</key><string>$HOME/ci-runner.out</string>
<key>StandardErrorPath</key><string>$HOME/ci-runner.out</string>
</dict></plist>
P
plutil -lint "$plist" >/dev/null
launchctl bootstrap "$domain" "$plist"
echo "installed, output: $HOME/ci-runner.out"

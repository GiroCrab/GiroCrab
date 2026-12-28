#!/bin/sh
# Blocks CI VMs (bridge100) from reaching this Mac, except DNS and DHCP. Run with sudo.
set -eu
[ "$(id -u)" = 0 ] || { echo "run with sudo"; exit 1; }
cat > /etc/pf.anchors/ci-runner <<'R'
pass in quick on bridge100 proto { tcp udp } from any to (bridge100) port 53
pass in quick on bridge100 proto udp from any to (bridge100) port 67
block drop in quick on bridge100 proto { tcp udp } from any to (bridge100)
R
[ -f /etc/pf.conf.before-ci-runner ] || cp /etc/pf.conf /etc/pf.conf.before-ci-runner
grep -q 'anchor "ci-runner"' /etc/pf.conf || printf 'anchor "ci-runner"\nload anchor "ci-runner" from "/etc/pf.anchors/ci-runner"\n' >> /etc/pf.conf
pfctl -nf /etc/pf.conf
cat > /Library/LaunchDaemons/local.ci-runner.pf.plist <<'P'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>local.ci-runner.pf</string>
<key>ProgramArguments</key><array><string>/sbin/pfctl</string><string>-E</string><string>-f</string><string>/etc/pf.conf</string></array>
<key>RunAtLoad</key><true/>
</dict></plist>
P
chmod 644 /Library/LaunchDaemons/local.ci-runner.pf.plist
pfctl -E -f /etc/pf.conf
echo "== loaded"; pfctl -a ci-runner -sr

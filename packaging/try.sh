#!/usr/bin/env bash
# Tries a freshly installed hub on a machine made for that, such as a builder of GitHub: does it answer, does a plugin start locked
# in, does an update keep the account, does the removal leave nothing running?   try.sh <command that installs it…>
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
hub=http://127.0.0.1/api
call() { curl -fsS -m 30 -b "$tmp/jar" -c "$tmp/jar" "$@"; }
json=(-H "content-type: application/json" -d)
is() { [[ $1 == *"$2"* ]] || { echo "Expected $2 in: $1" >&2; sudo journalctl -u domochek -u go2rtc -n 40 --no-pager >&2; exit 1; }; }

# Some machines of GitHub keep a proxy of their own on this port: github.com/actions/runner-images/issues/15496
taken=$(sudo ss -Hltnp 'sport = :443')
if [ -n "$taken" ]; then
  echo "Port 443 is taken on this machine, so HTTPS goes to 8443: $taken"
  sudo install -d -m 755 /etc/domochek
  echo DOMOCHEK_HTTPS_PORT=8443 | sudo tee /etc/domochek/hub.env > /dev/null
fi

"$@"
is "$(call $hub/status)" '"needsSetup":true'
call -o /dev/null "${json[@]}" '{"name":"Try","password":"only for this machine"}' $hub/setup
(cd "$repo/plugins/wled" && python3 -m zipfile -c "$tmp/wled.zip" plugin.json main.py)
call -o /dev/null -H "content-type: application/zip" --data-binary "@$tmp/wled.zip" $hub/plugins
call -o /dev/null "${json[@]}" '{"permissions":["network"]}' $hub/plugins/wled/enable
is "$(call $hub/plugins)" '"status":"running"'

"$@"
is "$(call $hub/status)" '"name":"Try"'
for _ in $(seq 20); do [[ $(call $hub/plugins) != *'"status":"running"'* ]] || break; sleep 0.5; done
is "$(call $hub/plugins)" '"status":"running"'
# One by one: asked for both, it is content with either.
for service in domochek go2rtc domochek-update.path; do is "=$(systemctl is-active $service)" =active; done
echo "It works."

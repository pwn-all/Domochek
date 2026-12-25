#!/usr/bin/env bash
# Installs or updates Domochek on Raspberry Pi OS / Debian (64-bit). Run from the unpacked release:
#   sudo ./install.sh [--with-mqtt]
#   sudo ./install.sh --remove [--with-data]
# --with-mqtt also installs the Mosquitto broker, for Zigbee2MQTT, Z-Wave JS UI, ESPHome or Tasmota.
# --remove takes the services away; --with-data also deletes everything the hub knows about the home.
set -euo pipefail
cd "$(dirname "$0")"

GO2RTC_VERSION=v1.11.0
declare -A GO2RTC_SHA=(
  [arm64]=876cb62cd9140e8bb21db02b4539d44aed5b565bc24996cb94f8b9e87ea035f0
  [amd64]=1929e3f41bbb9dae76e0180a25271f019c66e291aef316e225fd044fbb51686c
)

[ "$(id -u)" = 0 ] || { echo "Run it with sudo." >&2; exit 1; }
if [ "${1:-}" = --remove ]; then
  systemctl disable --now --quiet domochek go2rtc 2>/dev/null || true
  rm -f /etc/systemd/system/{domochek,go2rtc}.service /usr/local/bin/{domochek,go2rtc}
  if [ -e /etc/apparmor.d/domochek ]; then apparmor_parser -R /etc/apparmor.d/domochek || true; rm /etc/apparmor.d/domochek; fi
  systemctl daemon-reload
  if [ "${2:-}" = --with-data ]; then
    rm -rf /var/lib/domochek /etc/domochek
    userdel domochek 2>/dev/null || true
    if [ -e /etc/mosquitto/conf.d/domochek.conf ]; then
      rm -f /etc/mosquitto/conf.d/domochek.conf /etc/mosquitto/domochek.passwd
      systemctl try-restart mosquitto || true
    fi
    echo "Domochek and its data are gone. Backups you have downloaded are still where you put them."
  else
    echo "Domochek is removed. Its data stays in /var/lib/domochek and /etc/domochek."
  fi
  exit 0
fi

[ -x ./domochek ] || { echo "The domochek program is not next to this script." >&2; exit 1; }
arch=$(dpkg --print-architecture)
[ -n "${GO2RTC_SHA[$arch]:-}" ] || { echo "Domochek needs a 64-bit system, this one is $arch." >&2; exit 1; }
# Releases are built on Debian 12. Older systems also have a bubblewrap that cannot lock plugins in properly.
glibc=$(ldd --version | sed -n '1s/.* //p') # not head: it hangs up on ldd, and pipefail then ends this script
dpkg --compare-versions "$glibc" ge 2.36 || { echo "Domochek needs Debian 12, Raspberry Pi OS 12, Ubuntu 24.04 or newer; this system is older (glibc $glibc)." >&2; exit 1; }

echo "Installing packages…"
packages=(bubblewrap ca-certificates curl ffmpeg python3) # ffmpeg: still pictures from cameras; python3: plugins
if compgen -G '/sys/class/bluetooth/*' > /dev/null; then packages+=(bluez); fi
[ "${1:-}" = --with-mqtt ] && packages+=(mosquitto)
apt-get update -qq
apt-get install -y -qq --no-install-recommends "${packages[@]}"

if [ "$(/usr/local/bin/go2rtc --version 2>&1 | grep -o "${GO2RTC_VERSION#v}" | head -1)" != "${GO2RTC_VERSION#v}" ]; then
  echo "Downloading go2rtc $GO2RTC_VERSION for live camera video…"
  tmp=$(mktemp)
  trap 'rm -f "$tmp"' EXIT
  curl -fsSL -o "$tmp" "https://github.com/AlexxIT/go2rtc/releases/download/$GO2RTC_VERSION/go2rtc_linux_$arch"
  echo "${GO2RTC_SHA[$arch]}  $tmp" | sha256sum -c --quiet
  install -m 755 "$tmp" /usr/local/bin/go2rtc
fi

id domochek >/dev/null 2>&1 || useradd --system --home-dir /var/lib/domochek --shell /usr/sbin/nologin domochek
# BlueZ answers only members of its group on some systems.
if getent group bluetooth >/dev/null; then usermod -aG bluetooth domochek; fi
# Installed under a new name first: a running program cannot be overwritten, but it can be replaced.
install -m 755 ./domochek /usr/local/bin/domochek.new
mv /usr/local/bin/domochek.new /usr/local/bin/domochek
install -d -m 755 /etc/domochek
secret() { od -An -N16 -tx1 /dev/urandom | tr -d ' \n'; }
value() { sed -n "s/^$1=//p" /etc/domochek/hub.env | tail -1; }
(umask 077; touch /etc/domochek/hub.env)
chmod 600 /etc/domochek/hub.env
grep -q '^DOMOCHEK_GO2RTC_PASSWORD=' /etc/domochek/hub.env || echo "DOMOCHEK_GO2RTC_PASSWORD=$(secret)" >> /etc/domochek/hub.env
password=$(value DOMOCHEK_GO2RTC_PASSWORD)
[ ! -e /etc/domochek/go2rtc.yaml ] || cp -p /etc/domochek/go2rtc.yaml /etc/domochek/go2rtc.yaml.old
(umask 077; sed "s/@PASSWORD@/$password/" go2rtc.yaml > /etc/domochek/go2rtc.yaml)

# Out of the box Mosquitto takes orders from every program on this machine, plugins with network access included.
if [ "${1:-}" = --with-mqtt ] && [ ! -e /etc/mosquitto/conf.d/domochek.conf ]; then
  mqtt=$(secret)
  (umask 077; mosquitto_passwd -c -b /etc/mosquitto/domochek.passwd domochek "$mqtt")
  chown root:mosquitto /etc/mosquitto/domochek.passwd
  chmod 640 /etc/mosquitto/domochek.passwd
  printf 'listener 1883 127.0.0.1\nallow_anonymous false\npassword_file /etc/mosquitto/domochek.passwd\n' > /etc/mosquitto/conf.d/domochek.conf
  systemctl restart mosquitto
fi
# Ubuntu lets only programs with a profile of their own make namespaces, and without them no plugin can be locked in.
if [ "$(cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns 2>/dev/null)" = 1 ]; then
  printf 'abi <abi/4.0>,\nprofile domochek /usr/local/bin/domochek flags=(unconfined) {\n  userns,\n}\n' > /etc/apparmor.d/domochek
  apparmor_parser -r /etc/apparmor.d/domochek
fi
install -m 644 domochek.service go2rtc.service /etc/systemd/system/
systemctl daemon-reload
systemctl enable --quiet go2rtc domochek
systemctl restart go2rtc domochek

port=$(value DOMOCHEK_HTTP_PORT) data=$(value DOMOCHEK_DATA)
[ "${port:-80}" = 80 ] && port= || port=:$port
for _ in $(seq 20); do
  # 426: its owner lets nobody in without encryption, so it is up as well.
  status=$(curl -s -w ' %{http_code}' "http://127.0.0.1$port/api/status") || true
  [[ $status != *' 200' && $status != *' 426' ]] || break
  sleep 0.5
done
if [[ $status == *' 200' || $status == *' 426' ]]; then
  echo "Ready. Open http://domochek.local$port or http://$(hostname -I | cut -d' ' -f1)$port"
  if [[ $status == *'"needsSetup":true'* ]]; then echo "Create your account right away: the first one owns the hub."; fi
  echo "Fingerprint of the hub's certificate, to compare on each device before you trust it:"
  openssl x509 -in "${data:-/var/lib/domochek}/ca.crt" -noout -fingerprint -sha256 | cut -d= -f2
  if [ -n "${mqtt:-}" ]; then
    echo "MQTT broker, for the hub (Settings → Connections) and for Zigbee2MQTT and the like: 127.0.0.1, user domochek, password $mqtt"
  fi
else
  echo "It did not start. See: journalctl -u domochek -n 50" >&2
  exit 1
fi

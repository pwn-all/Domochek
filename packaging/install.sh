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
# A setting of the owner as systemd gives it to the hub: without the blanks and the quotes round it and without the backslashes that only escape something.
value() {
  sed -n "/^[[:space:]]*$1[[:space:]]*=/ { s///; s/^[[:space:]]*//; s/[[:space:]]*\$//p }" /etc/domochek/hub.env | tail -1 |
    sed -E -e "s/^'(.*)'\$/\1/; t" -e '/^".*"$/! { s/\\(.)/\1/g; q }' -e 's/^"(.*)"$/\1/; s/\\(["\\`$])/\1/g'
}
# What this script gives a new Mosquitto. A file of the same name with anything else in it, or with more users, is the owner's.
broker=$'listener 1883 127.0.0.1\nallow_anonymous false\npassword_file /etc/mosquitto/domochek.passwd'
our_broker() { [ "$(cat /etc/mosquitto/conf.d/domochek.conf 2>/dev/null)" = "$broker" ] && ! grep -qsv '^domochek:' /etc/mosquitto/domochek.passwd; }
# A go2rtc that the owner has set up is left alone: only a unit with this line, as every release has had it, is Domochek's own.
units=(domochek.service)
if grep -qsxF LoadCredential=go2rtc.yaml:/etc/domochek/go2rtc.yaml /etc/systemd/system/go2rtc.service; then units+=(go2rtc.service); fi
if [ "${1:-}" = --remove ]; then
  systemctl disable --now --quiet "${units[@]}" 2>/dev/null || true
  systemctl disable --now --quiet domochek-update.path 2>/dev/null || true
  (cd /etc/systemd/system && rm -f "${units[@]}" domochek-update.path domochek-update.service)
  # Not /usr/local/bin/go2rtc: 0.1.0 also used one it found there, so nobody can tell whose it is.
  rm -f /usr/local/bin/domochek /usr/local/bin/domochek-go2rtc
  if [ -e /etc/apparmor.d/domochek ]; then apparmor_parser -R /etc/apparmor.d/domochek || true; rm /etc/apparmor.d/domochek; fi
  systemctl daemon-reload
  if [ "${2:-}" = --with-data ]; then
    elsewhere=$(value DOMOCHEK_DATA 2>/dev/null || true)
    rm -rf /var/lib/domochek /etc/domochek
    # Somebody may have had an account of this name before.
    [[ $(getent passwd domochek) != *:/var/lib/domochek:* ]] || userdel domochek || true
    if our_broker; then
      rm -f /etc/mosquitto/conf.d/domochek.conf /etc/mosquitto/domochek.passwd
      systemctl try-restart mosquitto || true
    elif [ -e /etc/mosquitto/conf.d/domochek.conf ]; then
      echo "The settings of Mosquitto in /etc/mosquitto/conf.d/domochek.conf are not as this script writes them. They stay, with their passwords."
    fi
    case "${elsewhere:-/var/lib/domochek}" in
      /var/lib/domochek | /var/lib/domochek/) echo "Domochek and its data are gone. Backups you have downloaded are still where you put them." ;;
      *) echo "Domochek is gone, but its data are still in $elsewhere, the folder chosen in hub.env. Delete it yourself if nothing else is kept there, and what you wrote about it in /etc/systemd/system/domochek.service.d." ;;
    esac
  else
    echo "Domochek is removed. Its data stays in /var/lib/domochek and /etc/domochek."
  fi
  exit 0
fi

[ -x ./domochek ] || { echo "The domochek program is not next to this script." >&2; exit 1; }
arch=$(dpkg --print-architecture)
# What the program was built for stands in its head. The wrong one would take the place of a hub that works.
case $arch in arm64) build=aarch64 machine=183 ;; amd64) build=x86_64 machine=62 ;; *) echo "Domochek needs a 64-bit system, this one is $arch." >&2; exit 1 ;; esac
[ "$(($(od -An -tu2 -j18 -N2 ./domochek)))" = $machine ] || { echo "This Domochek is for another processor. This system needs the archive that ends in $build.tar.gz." >&2; exit 1; }
# Releases are built on Debian 12. Older systems also have a bubblewrap that cannot lock plugins in properly.
glibc=$(ldd --version | sed -n '1s/.* //p') # not head: it hangs up on ldd, and pipefail then ends this script
dpkg --compare-versions "$glibc" ge 2.36 || { echo "Domochek needs Debian 12, Raspberry Pi OS 12, Ubuntu 24.04 or newer; this system is older (glibc $glibc)." >&2; exit 1; }

# Put there under a new name first: a program that runs cannot be overwritten, and half a copy must not take the place of one that works.
program() { install -m 755 "$1" "$2.new"; mv "$2.new" "$2"; }

echo "Installing packages…"
packages=(bubblewrap ca-certificates curl ffmpeg python3) # ffmpeg: still pictures from cameras; python3: plugins
if compgen -G '/sys/class/bluetooth/*' > /dev/null; then packages+=(bluez); fi
if [ "${1:-}" = --with-mqtt ]; then
  packages+=(mosquitto)
fi
apt-get update -qq
# One whose update was broken off is there all the same.
no_broker() { case "$(dpkg-query -W -f='${db:Status-Status}' mosquitto 2>/dev/null)" in '' | not-installed | config-files) ;; *) return 1 ;; esac; }
# One that was here before has programs that use it, and passwords that are left belong to its owner: a new file would wipe them out.
# The mark stays if this installation is broken off, but not without a broker: the next one may be the owner's.
if [ "${1:-}" = --with-mqtt ] && no_broker && [ ! -e /etc/mosquitto/domochek.passwd ]; then
  install -d -m 755 /etc/domochek
  touch /etc/domochek/new-broker
fi
apt-get install -y -qq --no-install-recommends "${packages[@]}" || { ! no_broker || rm -f /etc/domochek/new-broker; exit 1; }

if [ ${#units[@]} = 1 ]; then
  # Asked for in words: no answer does not mean that there is none.
  found=$(systemctl show -p LoadState --value go2rtc.service)
  if [ "$found" = not-found ]; then units+=(go2rtc.service); fi
fi
if [ ${#units[@]} = 1 ]; then
  echo "A go2rtc of your own is here already. It stays as it is, and cameras go through it: see Settings → Connections."
  echo "If it asks for a password, let its user be hub and put the password into /etc/domochek/hub.env as DOMOCHEK_GO2RTC_PASSWORD."
elif [ "$(/usr/local/bin/domochek-go2rtc --version 2>&1 | grep -o "${GO2RTC_VERSION#v}" | head -1)" != "${GO2RTC_VERSION#v}" ]; then
  echo "Downloading go2rtc $GO2RTC_VERSION for live camera video…"
  tmp=$(mktemp)
  trap 'rm -f "$tmp"' EXIT
  curl -fsSL -o "$tmp" "https://github.com/AlexxIT/go2rtc/releases/download/$GO2RTC_VERSION/go2rtc_linux_$arch"
  echo "${GO2RTC_SHA[$arch]}  $tmp" | sha256sum -c --quiet
  program "$tmp" /usr/local/bin/domochek-go2rtc
fi

id domochek >/dev/null 2>&1 || useradd --system --home-dir /var/lib/domochek --shell /usr/sbin/nologin domochek
# BlueZ answers only members of its group on some systems.
if getent group bluetooth >/dev/null; then usermod -aG bluetooth domochek; fi
old=/usr/local/bin/domochek.old
[ ! -e /usr/local/bin/domochek ] || cp -p /usr/local/bin/domochek "$old"
program ./domochek /usr/local/bin/domochek
install -d -m 755 /etc/domochek
secret() { od -An -N16 -tx1 /dev/urandom | tr -d ' \n'; }
(umask 077; touch /etc/domochek/hub.env)
chmod 600 /etc/domochek/hub.env
# Not for a go2rtc of the owner: the hub would send it a password that it does not know.
if [ ${#units[@]} = 2 ]; then
  if ! grep -q '^[[:space:]]*DOMOCHEK_GO2RTC_PASSWORD[[:space:]]*=' /etc/domochek/hub.env; then
    [ -z "$(tail -c1 /etc/domochek/hub.env)" ] || echo >> /etc/domochek/hub.env # the owner's last line may have no end
    echo "DOMOCHEK_GO2RTC_PASSWORD=$(secret)" >> /etc/domochek/hub.env
  fi
  password=$(value DOMOCHEK_GO2RTC_PASSWORD)
  [ ! -e /etc/domochek/go2rtc.yaml ] || cp -p /etc/domochek/go2rtc.yaml /etc/domochek/go2rtc.yaml.old
  password=${password//\\/\\\\} password=${password//\"/\\\"} # the owner may have chosen one with anything in it
  yaml=$(<go2rtc.yaml)
  (umask 077; printf '%s\n' "${yaml//@PASSWORD@/"$password"}" > /etc/domochek/go2rtc.yaml.new)
  mv /etc/domochek/go2rtc.yaml.new /etc/domochek/go2rtc.yaml
fi

# Out of the box Mosquitto takes orders from every program on this machine, plugins with network access included.
if [ "${1:-}" = --with-mqtt ] && ! our_broker; then
  if [ ! -e /etc/domochek/new-broker ] || compgen -G '/etc/mosquitto/conf.d/*.conf' > /dev/null || [[ $(dpkg --verify mosquitto) == */etc/mosquitto/mosquitto.conf* ]]; then
    echo "Mosquitto is set up on this machine already and stays as it is. In Settings → Connections enter 127.0.0.1, its port, and a user and password if it asks for them."
  else
    mqtt=$(secret)
    (umask 077; mosquitto_passwd -c -b /etc/mosquitto/domochek.passwd domochek "$mqtt")
    chown root:mosquitto /etc/mosquitto/domochek.passwd
    chmod 640 /etc/mosquitto/domochek.passwd
    # Right away: it is made only once, and whatever comes next may fail or be broken off.
    echo "MQTT broker, for the hub (Settings → Connections) and for Zigbee2MQTT and the like: 127.0.0.1, user domochek, password $mqtt"
    # Whole or not at all: half of it would pass for the owner's own the next time.
    echo "$broker" > /etc/mosquitto/conf.d/domochek.conf.new
    mv /etc/mosquitto/conf.d/domochek.conf.new /etc/mosquitto/conf.d/domochek.conf
    if systemctl restart mosquitto; then
      rm /etc/domochek/new-broker
    else
      rm -f /etc/mosquitto/conf.d/domochek.conf /etc/mosquitto/domochek.passwd
      systemctl restart mosquitto || true
      echo "Mosquitto does not start with these settings, so they are taken back. If another broker runs on port 1883, enter that one in Settings → Connections." >&2
    fi
  fi
elif [ "${1:-}" = --with-mqtt ] && [ -e /etc/domochek/new-broker ]; then
  # The last run was broken off before the broker had started with its settings.
  if systemctl restart mosquitto; then rm /etc/domochek/new-broker; else echo "Mosquitto does not start: see journalctl -u mosquitto" >&2; fi
fi
# Ubuntu lets only programs with a profile of their own make namespaces, and without them no plugin can be locked in.
if [ "$(cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns 2>/dev/null)" = 1 ]; then
  printf 'abi <abi/4.0>,\nprofile domochek /usr/local/bin/domochek flags=(unconfined) {\n  userns,\n}\n' > /etc/apparmor.d/domochek
  apparmor_parser -r /etc/apparmor.d/domochek
fi
install -m 644 "${units[@]}" domochek-update.path domochek-update.service /etc/systemd/system/
systemctl daemon-reload
systemctl enable --quiet --now domochek-update.path
systemctl enable --quiet "${units[@]}"
systemctl restart "${units[@]}"

port=$(value DOMOCHEK_HTTP_PORT) tls=$(value DOMOCHEK_HTTPS_PORT) host=$(value DOMOCHEK_HOST) data=$(value DOMOCHEK_DATA)
[ "${port:-80}" = 80 ] && port= || port=:$port
[ "${tls:-443}" = 443 ] && tls= || tls=:$tls
host=${host:-domochek.local}
up() {
  status=$(curl -s -m 3 -w ' %{http_code}' "http://127.0.0.1$port/api/status") || true
  # In its own words: another web server on this port may say 200 to everything. 426: its owner lets nobody in without encryption, so it is up as well.
  [[ $status == *'"needsSetup":'*' 200' || $status == *'open the hub over HTTPS'*' 426' ]] && systemctl is-active --quiet domochek
}
starts() {
  for _ in $(seq 60); do ! up || return 0; sleep 0.5; done
  return 1
}
if starts; then
  rm -f "$old"
  echo "Ready. Open http://$host$port or http://$(hostname -I | cut -d' ' -f1)$port"
  if [[ $status == *'"needsSetup":true'* ]]; then echo "Create your account right away: the first one owns the hub."; fi
  echo "Encrypted: https://$host$tls, once a device trusts the hub's certificate. Its fingerprint, to compare before that:"
  # A folder without a / in front counts from where the service runs.
  cd /
  openssl x509 -in "${data:-/var/lib/domochek}/ca.crt" -noout -fingerprint -sha256 | cut -d= -f2
else
  echo "It did not start. The end of its log (journalctl -u domochek):" >&2
  journalctl -u domochek -n 20 -o cat --no-pager >&2 || true
  if [ -e "$old" ]; then
    program "$old" /usr/local/bin/domochek
    systemctl restart domochek
    if starts; then
      echo "The version from before is back and runs." >&2
    else
      # shortcut: it cannot read a database that the new one has already changed; a copy from before the update would be needed for that.
      program ./domochek /usr/local/bin/domochek
      systemctl restart domochek
    fi
    rm -f "$old"
  fi
  exit 1
fi

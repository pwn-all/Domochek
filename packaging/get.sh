#!/usr/bin/env bash
# Downloads this release of Domochek, checks it against its SHA-256 and installs or updates it:
#   curl -fsSL https://github.com/pwn-all/Domochek/releases/latest/download/get.sh | sudo bash
# Options for the installer come after "-s --":  … | sudo bash -s -- --with-mqtt
set -euo pipefail

# A function: a script that arrives only in part must not start.
main() {
  local version=@VERSION@ arch name tmp
  [ "$(id -u)" = 0 ] || { echo "Run it with sudo." >&2; exit 1; }
  case $(dpkg --print-architecture 2>/dev/null) in
    arm64) arch=aarch64 ;;
    amd64) arch=x86_64 ;;
    *) echo "Domochek needs a 64-bit Raspberry Pi OS or Debian." >&2; exit 1 ;;
  esac
  name=domochek-$version-$arch
  tmp=$(mktemp -d)
  trap 'rm -rf "'"$tmp"'"' EXIT
  cd "$tmp"
  echo "Downloading Domochek $version…"
  for file in "$name.tar.gz" "$name.tar.gz.sha256"; do
    curl -fsSLO --proto '=https' "https://github.com/pwn-all/Domochek/releases/download/v$version/$file"
  done
  sha256sum -c --quiet "$name.tar.gz.sha256"
  tar -xzf "$name.tar.gz"
  # The rest of this script is still waiting on the standard input.
  "./$name/install.sh" "$@" < /dev/null
}
main "$@"

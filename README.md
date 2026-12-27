<div align="center">

<img src="web/public/icon.svg" width="84" alt="">

# Domochek

**Your home in 3D, run by your own hub.**

Draw your home, put every device where it really stands, and control it from a Raspberry Pi. Open source, local first, no cloud needed.

**English** · [Русский](README.ru.md) · [Español](README.es.md)

[![Licence: MIT or Apache-2.0](https://img.shields.io/badge/licence-MIT%20%7C%20Apache--2.0-ee7f4b)](#licence) [![Linux | Android](https://img.shields.io/badge/runs%20on-Linux%20%7C%20Android-2b2623)](#install-with-one-command) [![Everything stays at home](https://img.shields.io/badge/data-stay%20at%20home-3b7743)](docs/security.md)

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/floor.jpg"><img src="docs/images/home.jpg" alt="The house in 3D with its widgets"></picture>

<img src="docs/images/alarms.jpg" width="29%" alt="A leak and stale air shown in the rooms"> <img src="docs/images/editor.jpg" width="29%" alt="The plan editor"> <img src="docs/images/energy.jpg" width="29%" alt="A year of electricity"> <img src="docs/images/phone.jpg" width="8.4%" alt="The app on a phone">

</div>

## Install with one command

On a Raspberry Pi 4 or 5, an Orange Pi or any other 64-bit computer (ARM or x86) with Debian 12, Raspberry Pi OS 12, Ubuntu 24.04 or newer:

```sh
curl -fsSL https://github.com/pwn-all/Domochek/releases/latest/download/get.sh | sudo bash
```

Open **http://domochek.local**, create your account, then draw your home or look around in the demo house. Do it right away: whoever opens a new hub first owns it. Later, *Settings → Updates* or the same command brings new versions.

**On Android**, a phone, tablet or TV box nobody needs becomes the hub: install `domochek-…-android.apk` from the [releases](https://github.com/pwn-all/Domochek/releases/latest) and press *Switch on*. Android 10 or newer; [what is different there](docs/guide.md#a-hub-on-android).

Installing by hand, backups, removal and HTTPS: [guide](docs/guide.md). Building it yourself: [three commands](CONTRIBUTING.md#build-and-run).

## What it can do

- **A house instead of a list.** Draw floors, rooms, the roof and the yard, and the 3D model follows. Lamps light their rooms, doors open, the robot vacuum drives round, and it rains when it rains outside.
- **Works with what you have.** More than 100 connectors, among them Shelly, Hue, Bosch, LG, Samsung, Daikin and Tesla, plus Matter, Zigbee2MQTT, Bluetooth and Home Assistant.
- **Energy you can follow.** Sun, grid, battery and car as a live flow. Electricity, water and gas with their cost for years, and CSV export.
- **Security.** Live cameras and what they noticed, locks and gates, alarms for leaks, smoke and gas. A guard account only watches, and you see which recordings were opened.
- **Voice and chat.** “Kitchen lights to 40%”, “Is a window open?” The hub understands it by itself, without a cloud.
- **Automations, plugins, assistants.** Rules with conditions and scenes, sandboxed plugins in any language, and Claude or other assistants over MCP.
- **An app on every screen.** Phone, foldable, tablet and desktop, light and dark, in English and Russian. HTTPS that every device accepts.

The connectors were written from the makers' documents and tested against recorded answers and simulators, not on real appliances yet.

## Documentation

- [Guide](docs/guide.md): installation, HTTPS, accounts and every feature
- [Supported devices](docs/SUPPORTED.md): brands and how each of them connects
- [Security](docs/security.md): what is protected, the audit, the risks that remain; [report a problem](SECURITY.md)
- [Plugins](docs/plugins.md): write your own in ten minutes
- [Languages](docs/translating.md): translate the interface without code
- [Contributing](CONTRIBUTING.md): build, test, send a change

## Licence

Free and open source under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. It is not sold and comes without warranty. Makers' clouds have [terms of their own](docs/SUPPORTED.md#terms-of-the-makers); Domochek is not made, checked or endorsed by any of them.

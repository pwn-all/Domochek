# Guide

*На русском: [guide.ru.md](guide.ru.md)*

[Install](#install-update-remove) · [A hub on Android](#a-hub-on-android) · [HTTPS](#https) · [Accounts](#accounts) · [What it does](#what-it-does) · [Weather](#weather-data) · [Faces](#faces) · [Voice and chat](#voice-and-chat) · [Assistants over MCP](#claude-and-other-assistants-mcp)

## Install, update, remove

The line in the [README](../README.md) downloads the newest release, checks it against its SHA-256 and runs its installer. To update, run it again or press *Update* in *Settings → Updates*: the data stay. The hub looks for a newer version there when you ask it to, or once a day if you allow it. By hand it is the same in three steps:

```sh
sha256sum -c domochek-*.tar.gz.sha256   # and, with GitHub's program: gh attestation verify domochek-*.tar.gz --repo pwn-all/Domochek
tar xzf domochek-*.tar.gz
sudo ./domochek-*/install.sh            # --with-mqtt adds a Mosquitto broker with a password of its own
```

| Archive | For |
|---|---|
| `aarch64` | Raspberry Pi 4 and 5, Orange Pi, Rock Pi, ARM servers |
| `x86_64` | PC, mini PC, a NAS or server that runs one of the systems below |

On Linux it needs Debian 12, Raspberry Pi OS 12, Armbian of the same age, Ubuntu 24.04 or newer. Left out on purpose: 32-bit Linux devices, as too old, and older systems, which no longer get security updates or cannot lock plugins in properly. On Ubuntu the installer also adds an AppArmor profile, without which plugins could not be locked in. It adds `domochek` and [go2rtc](https://github.com/AlexxIT/go2rtc) (live camera video) as services; a go2rtc of your own that runs as a service already is left as it is and used instead. The program itself takes about 5 MB of memory without cameras; the 3D scene is drawn by the browser.

**Data** live in `/var/lib/domochek`. *Settings → Data* downloads a backup and restores it. A backup contains the passwords and tokens of devices and services, and face data, so keep it safe. `sudo ./install.sh --remove` takes the services away and leaves the data, `--remove --with-data` deletes them too.

**From outside** use a VPN and never forward the hub's port to the internet. A reverse proxy has to run on the hub itself, with its name in `DOMOCHEK_OTHER_HOSTS`.

The service reads its settings from `/etc/domochek/hub.env`:

| Variable | Meaning | Default |
|---|---|---|
| `DOMOCHEK_DATA` | data folder; the service may write to another one only after `sudo systemctl edit domochek` with `[Service]` and `ReadWritePaths=/that/folder` | `./data` (the service uses `/var/lib/domochek`) |
| `DOMOCHEK_HOST` | name announced in the network | `domochek.local` |
| `DOMOCHEK_HTTP_PORT`, `DOMOCHEK_HTTPS_PORT` | ports | `8080`, `8443` (the service uses 80 and 443) |
| `DOMOCHEK_OTHER_HOSTS` | extra names, for example behind a reverse proxy | |
| `DOMOCHEK_GO2RTC_PASSWORD` | password for go2rtc on the same machine | set by the installer |
| `DOMOCHEK_PLUGIN_SANDBOX` | `off` runs plugins without bubblewrap | on |

## A hub on Android

A phone, tablet or TV box that nobody needs any more can be the hub. One file, `domochek-…-android.apk` from the [releases](https://github.com/pwn-all/Domochek/releases/latest), fits all of them: `arm64-v8a`, `armeabi-v7a` and `x86_64`, Android 10 or newer. The better choice is a device whose maker still sends security updates.

1. Open the file on the device and allow the browser to install it. Compare it first if you like: `sha256sum -c domochek-…-android.apk.sha256`.
2. Press *Switch on*, allow the notification and *Allow it to work all the time*. If there are [Bluetooth sensors](SUPPORTED.md#bluetooth-sensors) in reach, press *Listen to Bluetooth sensors* too. Some makers stop apps in the background all the same; [dontkillmyapp.com](https://dontkillmyapp.com) shows the setting for each of them.
3. Open the address on the screen, such as `http://192.168.1.20:8080`, from your own phone or computer and create your account right away. `http://domochek.local:8080` works too, and HTTPS is on port 8443.

Leave the device on its charger, limit charging to 80% if it can, and take the SIM card out. After a restart the hub comes back by itself, but on a device with a PIN, a pattern or a password only once somebody has unlocked it: better have none on this one. To update, install the newer file over the old one: the data stay. Removing the app deletes them, so download a backup first (*Settings → Data*); it also moves the hub to a Raspberry Pi and back.

What Android does not allow, or the app does not have:

- **Plugins.** They need a sandbox that Android does not offer, so they stay off.
- **Bluetooth on Android 10 and 11.** There an app that looks for sensors has to know where the device is, all the time, and the hub does not ask for that. Android 12 or newer hears them without it, with three exceptions: ThermoPro thermometers and Eddystone beacons stay unheard, and Airthings monitors come [through the internet](SUPPORTED.md#bluetooth-sensors).
- **Arrivals noticed by a phone in the Wi-Fi.** Arrivals by a tap in the app and by face still work.
- **Pictures** from cameras that only send video: the program that cuts them out is missing. Live video and recordings work, and so do pictures from cameras that hand them out themselves.

## HTTPS

Browsers install apps, show notifications and give the microphone only to pages opened over HTTPS. No public authority signs names like `domochek.local`, so there are two ways:

- **A name of your own, accepted by every device.** *Settings → Access → A certificate every device accepts.* Take a free name at [DuckDNS](https://www.duckdns.org) or one of your own domain at Cloudflare, and give the hub the token. It points the name at its address at home, proves through DNS that the name is yours, gets a certificate from Let's Encrypt and renews it by itself. iPhone, Android, Mac, Windows and Linux accept it at once. The name and the hub's address at home can then be looked up by everybody; that does not make the hub reachable from the internet. Some routers hide names that lead into the home network (“DNS rebind protection”) and need an exception for it. When the internet is down, `domochek.local` still works.
- **The hub's own certificate.** *Settings → Install as an app* walks through trusting it once on each device. That authority can only vouch for `.local` names, the name in `DOMOCHEK_HOST` and private addresses; a new name outside `.local` makes a new one, to be trusted again. Compare its fingerprint with the one the installer has shown (again with `journalctl -u domochek | grep fingerprint`; on Android it is on the app's screen).

Until then devices come by plain HTTP, and anybody in your Wi-Fi may read along. Once all of them come over HTTPS, switch on *Settings → Access → Only over an encrypted connection*.

## Accounts

| | Sees | May |
|---|---|---|
| **Administrator** | everything, and the journal of who did what | change the plan, the devices, the settings and the accounts |
| **Member** | the whole house | use it: lamps, locks, automations |
| **Guard** | cameras, recordings, doors and sensors | nothing but watch |

A guard does not learn who is home, what the plan looks like or what else there is. Every recording a guard opens is a line in the journal, with the camera and its time: *Settings → Access → Journal*.

## What it does

![Six kinds of weather over the house](images/weather.jpg)

![Kitchen, bathroom and living room with the appliances at work](images/devices.jpg)

- **Plan editor.** Walls, doors, windows, stairs, furniture, rooms, floors, basement, attic, garage, annexes, solar panels, batteries and EV chargers, under a gable or a flat roof. A door opens towards the side of the wall you point at. The 3D model is built from the plan and follows every change.
- **A home screen of your own.** On a computer or tablet the house stands on the left and your widgets on the right: add, drag and remove them. On a phone the house is the first card, and swiping it goes from room to room.
- **The grounds.** A fence with gates, drawn by hand or put round everything at one tap, for cameras, lamps and sensors to hang on; ponds and pools drawn at their size, fountains that play, trees. Wooden gazebos and canopies: a canopy also covers walls that close no room (tap a wall, *Cover with a roof*), and solar panels lie on either.
- **Power you can see.** Panels lie along the roof or stand on a stand in the yard, and turn. While the sun shines, streams run from them to the house, the battery and the car; the grid and the battery fill in the rest. A car stands at its charger while it charges.
- **Day and night.** The page follows your device's light or dark theme as it changes. The house follows the sun; at night the windows of rooms with a lamp on glow.
- **Devices on the plan.** Choose outside or inside, tap a wall, the roof, the floor or the garden, choose the type, choose how it connects, pair. Lamps light their rooms, cameras show the area they cover, doors open when their sensors say so.
- **Up close.** Tap a device, a piece of furniture or anything in the yard and the camera goes up to it, from the side it can be seen from; turn it, zoom out. Tap a room and the camera stays in its middle, also while you add a device: turn all the way round, look from above or level, and the walls in between step aside. What you picked glows softly at its foot, and a camera shows the ground it watches. Things with a front never look into a wall.
- **Gates and garage doors.** Open, stop, close, and see how far they are: the leaf in the house moves with the real one. Through Home Assistant, MQTT/Zigbee2MQTT and Shelly.
- **What the cameras noticed.** A person, a vehicle, an animal or movement leaves a photo and a ten-second video on the hub: over the camera in the house, in the camera's panel, on the security page and in notifications. Kept as long as the history, up to 2 GB. The list loads as you scroll and is searched by camera, room, what was seen and day; it stays quick with 100,000 photos.
- **Notifications** say what happened, to which device and in which room. A tap takes you there in the house, from the message on a locked phone as well.
- **Household appliances that work before your eyes.** Locks, door and window sensors, blinds and garage doors; robot vacuums, washing machines, dryers and dishwashers; ovens, microwaves and coffee machines; heaters, air conditioners, heat pumps, water heaters, dehumidifiers and air fresheners; flower pots, pet feeders and pet toilets; TVs and speakers. The robot drives round its room, drums turn, blinds come down, warm and cold air can be seen. Each has the buttons it really has (start, pause, stop, to the dock, feed, water), and the hub tells you when a programme has finished or something needs refilling or emptying.
- **Water that shuts itself.** A smart valve on the main stands in the house with its lever: along the pipe while it is open, across it when it is shut, and what its meter counts runs through the pipe. One scenario, *leak → close the valve*, and the demo house has it ready.
- **Alarms you can see.** A leak spreads over the floor of its room, gas and smoke drift through theirs, and a room with more than 1200 ppm of CO₂ fills with haze. With the house closed the room shines through the walls. The demo house has a button that shows them all.
- **Settings of a device after pairing:** name, type, address and password, and what the device itself lets you tune.
- **Broken? Replace it.** *Replace device* on its card puts a new one in the place of the old, even of another brand: the name, the room, the automations, the charts and what was used stay. A virtual device gives way to a real one the same way.
- **Everything a sensor sends** is shown and recorded: 30-minute averages with minimum and maximum, plus every change of a door, lamp or motion sensor, for 14 days by default.
- **Energy.** Live flow between sun, grid, battery and house; cost by tariff zone; use per device and room; findings such as "the house uses 215 W while everyone sleeps".
- **Statistics for years.** Electricity, solar power, water and gas each have their own page: any day, month, year or five years, in units, in money and as the price of a unit, compared with the period before and the same month a year earlier. Every hour keeps the price it had. Hourly totals are never deleted, and any period downloads as CSV by hour, day or month.
- **Water and gas** from smart meters over MQTT, Bluetooth (BTHome) or Home Assistant, with their cost once you enter a price per m³.
- **Weather around the house.** Sun, clouds, rain, thunder, hail, snow and fog are drawn over the 3D house as they are outside. Your own station decides where it measures (rain, light, wind, temperature); the forecast adds the rest once you enter your town.
- **Climate and forecast** for seven days and the last two weeks, from your own station or, if you allow it, from Open-Meteo.
- **Who is home**, by phone, by hand, or by face at the door (see below). The phone itself tells the hub that it has arrived, from the app or from an automation of its own, so a random Wi-Fi address that changes does no harm.
- **Automations** with conditions, pauses that survive a restart, and scenes. One that is under way, also in a pause, is not started a second time: a lamp that is to stay on while somebody moves goes off by *no motion for 5 minutes*, not by a pause.
- **Voice and chat.** Tell the house what to do in your own words, typed or spoken, in English or Russian: [below](#voice-and-chat).
- **Claude and other assistants** see the home and control it over MCP, with a key that may only look, or also control, or also open doors: [below](#claude-and-other-assistants-mcp).
- **Plugins** in any language, each in its own sandbox with the permissions you grant: [plugins.md](plugins.md).
- **A real app.** Installs on phones, foldables, tablets and desktops, in English and Russian, light and dark. Another language is a file of sentences, no code: [translating.md](translating.md).
- **Known limit.** Lamps in 3D shine through walls within their short reach.

## Weather data

Forecasts come from [Open-Meteo](https://open-meteo.com/), without an account or a key, and only after you enter a place; it is sent rounded to about a kilometre. The data are [CC BY 4.0](https://open-meteo.com/en/licence), which is why the app shows a link beside them. The free service is for [non-commercial use](https://open-meteo.com/en/terms), which covers a private home. If you sell Domochek or run it for a business, you need their paid plan or another provider: the only place to change is `src/weather.rs`.

## Faces

Off by default. When you switch it on, the hub downloads two models from the OpenCV Zoo (39 MB, checked by SHA-256) and runs them itself. You choose which cameras look, whether they see people coming in or going out, and add photos only of people who agreed. Pictures are never stored; the hub keeps 128 numbers per enrolled photo until you delete them. Two sightings within 15 seconds count as an arrival or a departure.

It can be fooled by a photograph, so do not let it unlock doors. In many countries recognising faces needs the consent of everyone in view.

## Voice and chat

Off by default: *Settings → Voice and chat*. A button then appears in the bottom right corner of every page. “Kitchen lights to 40%”, “I am cold”, “A little brighter”, “What is on?”, “How much water this month?”, “I am leaving”, in English or Russian. What is missing it asks about; doors, gates and ovens wait for a “yes”.

It is a list of rules and not a language model: it needs no internet and next to no memory, never makes anything up, and does nothing that a tap in the app could not do. The page, the voice and MCP all give their commands to the same part of the hub.

For the voice, download a language there. The addresses of the models and their SHA-256 are written into the program, so another file is thrown away. The hub itself turns speech into words, in plain Rust and without a cloud; a recording is dropped as soon as its words are known. A model takes about 300 MB of memory while it is loaded and leaves when the hub needs the room. Browsers give the microphone only to pages opened over HTTPS (*Settings → Install as an app*).

## Claude and other assistants (MCP)

*Settings → MCP → New key.* The key is shown once, together with the line that adds the hub to Claude Code:

```sh
claude mcp add --transport http domochek https://domochek.local/mcp --header "Authorization: Bearer dmk_…"
```

Any program that speaks MCP over HTTP works the same way: the address is `/mcp`, the key goes into the `Authorization` header. It gets `get_home`, `get_history` and `get_energy`, and with a key that may control, `set_device` and `run_automation`. Every key says how far it goes: only look; control everything but locks, gates and the oven; or everything. All of it goes through the same checks as a tap in the app, and whatever opens a door is written into the journal under the name of the key.

- Under a name with [a certificate every device accepts](#https) nothing else is needed. Otherwise the hub signs its own; a program that does not accept that needs the file `https://domochek.local/ca.crt`; Claude Code reads its path from `NODE_EXTRA_CA_CERTS`.
- Assistants that live on the internet, such as claude.ai in a browser, cannot reach a hub at home, and the hub does not open itself to them. Programs on a computer in your network can.
- An assistant acts on what it reads, also when a web page or a letter tells it to do harm. Give it a key that only goes as far as you need.

## Licences of others

The release archive lists the licences of the bundled software in `THIRD-PARTY.txt` and its parts in `sbom.cdx.json`. The list of common passwords is from [SecLists](https://github.com/danielmiessler/SecLists) (MIT). Face models: YuNet (MIT) and SFace (Apache-2.0), downloaded when you switch the feature on. Speech models: listed with licence and source in *Settings → Voice and chat* and in `src/speech.rs`, downloaded on request. Weather: [Open-Meteo](https://open-meteo.com) (CC BY 4.0).

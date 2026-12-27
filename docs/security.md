# Security of Domochek

*На русском: [security.ru.md](security.ru.md)*

What the hub protects, how, and which risks remain. It can be used as evidence on the way to ISO/IEC 27001: [the last section](#iso-270012022) says what the code covers and what only the company can do. The times in [SECURITY.md](../SECURITY.md) are goals, not a contract.

## What is at stake

| What | Where it is | Who may see it |
|---|---|---|
| Doors, gates, alarms | commands through the hub | members and administrators; every command to a lock or gate is in the journal |
| Live pictures and recordings | go2rtc, `footage/`, deleted after the days the owner sets | everybody with an account; what a guard opens is in the journal |
| Who is home and when | `presence`, deleted after the days the owner sets | members and administrators |
| Faces: 128 numbers per photo, no pictures. Biometric data in the sense of Art. 9 GDPR | `faces`, until the owner deletes them | nobody; they never leave the hub |
| Passwords and tokens of devices, makers and the DNS service | database, readable for the service user only | nobody; the interface shows `••••••••` |
| Passwords of people | Argon2 hashes | nobody |
| Location of the home | settings | administrators; members get it rounded to a kilometre, like the weather service |
| The hub's certificate authority | `ca.key`, 0600 | nobody |

Who might want them: a guest or a hacked television in the Wi-Fi, a web page open in a browser at home, a member of the household who wants to do more than they may, a malicious plugin, a maker's cloud that was broken into, and whoever takes the SD card home. The hub is not made to be reached from the internet directly.

## Who may do what

Five groups, enforced in one place (`router` in `src/api.rs`), so that a new address cannot be forgotten. A test reads the routes out of the source, calls each of them as a stranger, with a made-up session, as a guard, as a member, as an administrator, and from a foreign web page, and compares them with this list.

### Open

Before any of them the hub checks that it was called by a name a home can have (against DNS rebinding) and that a change does not come from a foreign web page.

| Address | Protection |
|---|---|
| `GET /status` | says only whether the hub is set up; ports and version only to people who are signed in |
| `POST /setup` | only from the home network and only while there is no account |
| `POST /login` | brakes per address and per account, Argon2, the same answer for a wrong name and a wrong password |
| `GET /here/{key}`, `POST /here/{key}` | a 128-bit key and a phone in the hub's own network; says only that this person is home |
| `GET /ca.crt` | public by nature; compare its fingerprint |
| `GET /ocpp/{id}` | identity and password of one charger |
| `POST /mcp` | a 256-bit key made by an administrator, stored as a hash; it only looks, or also controls, or also opens doors; 120 calls a minute |

### Guard

Any account, and the only group open to the kind called *Guard*, meant for people who are paid to watch. They see the cameras, the recordings, and the state of doors, gates, motion, leak, smoke and gas sensors. They move nothing and do not learn who is home, what the plan looks like or what else there is; the live connection leaves that out too. Every recording they open is a line in the journal, with the camera and its time.

`GET /ws`, `POST /logout`, `POST /password`, `GET /confirm`, `POST /confirm`, `GET /sessions` and `DELETE /sessions/{id}` (one's own; an administrator's: all), `GET /devices/{id}/snapshot` and `POST /devices/{id}/webrtc` (for a guard only of cameras), `GET /footage`, `GET /footage/{file}`.

### Member

Everybody but guards. Sees the whole house and uses it, changes nothing that lasts.

`POST /devices/{id}/command`, `GET /devices/{id}/history`, `GET /energy`, `GET /energy.csv`, `GET /insights`, `GET /weather`, `GET /presence`, `POST /people/{id}/presence`, `POST /people/{id}/phone` and `DELETE /people/{id}/phone` (only for a phone linked from this account, or if none is linked), `POST /automations/{id}/run` (only if it is switched on), `POST /assistant`, `GET /speech`, `POST /speech` (a recording is turned into words and dropped) (only if it is switched on; the same commands as above), `GET /automations/log`, `GET /notifications`, `POST /notifications/read`, `PUT /widgets` (one's own).

### Administrator

Answers 403 to members, and the attempt is in the journal.

`PUT /home`, `PUT /settings`, `GET /geocode`, `POST /discovery`, `POST /devices`, `PATCH /devices/{id}`, `DELETE /devices/{id}`, `GET /devices/{id}/connection`, `POST /devices/{id}/replace`, `GET /makers`, `POST /makers/{maker}`, `POST /makers/{maker}/{link}`, `DELETE /makers/{maker}/{link}`, `POST /people`, `DELETE /people/{id}`, `POST /people/{id}/faces`, `DELETE /people/{id}/faces`, `GET /faces`, `POST /automations`, `DELETE /automations/{id}`, `GET /users`, `GET /speech/packs`, `POST /speech/packs/{id}`, `DELETE /speech/packs/{id}`, `GET /keys`, `DELETE /keys/{id}`, `GET /plugins`, `DELETE /plugins/{id}`, `POST /plugins/{id}/disable`, `PUT /plugins/{id}/settings`, `GET /updates`, `POST /updates`, `GET /certificate`, `GET /journal`.

### Administrator who has typed the password in the last ten minutes

What could give the whole house away. Otherwise the hub answers 428 and the page asks for the password.

`POST /users`, `POST /keys`, `DELETE /users/{id}`, `POST /plugins`, `POST /plugins/{id}/enable`, `PUT /certificate`, `DELETE /certificate`, `POST /updates/install`, `GET /backup`, `POST /restore`, and `PUT /settings` when the address of go2rtc changes, because the hub sends its password there.

## How it is protected

- **Sessions.** 256 random bits in an `HttpOnly`, `SameSite=Strict` cookie, stored only as a hash. A session counts only over the channel it was opened on: one from plain HTTP is worthless over HTTPS and the other way round. It ends after 30 days without use, with a new password, with the account, after a restore, or by hand in *Settings → Accounts*; an account has at most 50, the oldest goes first. Live connections end with it at once.
- **Passwords.** Argon2, at least 8 characters, not among the 5,000 most common ones. Two hashes at a time, so that guessing does not stop the hub.
- **Guessing.** Every address and every account has a brake that grows, chargers one of their own. Knowing an account's name does not lock its owner out at home.
- **Doors.** Every command is checked against what the device can do. A phone that is only seen in the Wi-Fi counts as home, but scenarios open locks and gates only once it has shown its key, at most ten minutes after that.
- **Certificates at home.** Devices sign their own certificates, so the hub remembers what it is shown in the first minute, some have several, and refuses any other later. It follows a device to a new address by itself only if the certificate proves it and the device answers there, or if there is nothing to lose: whatever has a password or a key and no certificate waits for the owner. Some old devices sign with keys no longer accepted; the hub then still notices another certificate, but cannot prove who holds it, and does not follow such a device.
- **A name every device accepts.** Let's Encrypt signs a name of the owner's; the proof goes through DNS, so nothing has to reach the hub from outside. The key and the DNS token stay in the hub's database. Under that name the hub answers only over HTTPS, and it takes no other foreign name. An address that belongs to something else, such as a website, is left alone.
- **Clouds.** Real certificates only, no redirects to other servers, live connections only to the maker's own names where these are documented.
- **Plugins.** Each in bubblewrap: no view of the hub's data, no network without permission, no namespaces of its own, limits on memory, processes, files, messages and log lines. Permissions are granted by hand and lost when the author changes; when a plugin gets other settings, such as another address, its passwords have to be typed again. On Ubuntu, which forbids sandboxes to programs it does not know, the installer adds an AppArmor profile that allows them for the hub alone. Android has no such sandbox, so there they do not start.
- **The Android app.** Its data are in the app's own closed folder and stay out of Android's backup. It never asks where the device is; Bluetooth is a permission of its own, asked for by a button and only from Android 12 on, and what is heard reaches the hub through a pipe, not a port. The hub is the same program with the same checks. Only the job that publishes a release has the signing key, and nothing is built there.
- **The assistant.** Off until an administrator switches it on. It knows a list of rules and no language model, acts with the rights of whoever speaks to it, and goes through the same checks as a tap. Opening a door or starting an oven waits for a “yes” in the same conversation. Sentences are not written down; doors are, in the journal.
- **Programs with a key (MCP).** A key is made by an administrator after typing the password, is shown once and stored as a hash. It only looks, or also controls, or also opens doors, and goes with the account of whoever made it. 120 calls a minute; doors are in the journal under its name.
- **The page.** A content security policy without any `unsafe`, no foreign scripts, fonts or addresses. The service worker keeps no answers of the hub.
- **The services.** Own users without rights, read-only system, filtered system calls. The camera program gets no capabilities at all.
- **Updates.** The hub has no right to change its own program. It can only ask a service of the system for an update, and that one always takes the latest release of the project over HTTPS, checked against its SHA-256: neither the hub nor a plugin can hand it anything else. If the new version does not start, the one from before comes back. Looking for new versions once a day is off until an administrator allows it; GitHub then sees the address of the internet connection.
- **The journal.** *Settings → Access.* Sign-ins, refusals, every change, locks and gates, with name, address and time; 20,000 lines, and what was refused can only push out other refusals. The same lines go to the system's log. It survives a restore. Nobody can change it through the hub.

## Audit

| | |
|---|---|
| Version | 0.1.3, December 2026 |
| Addresses checked against the access list | 81 of 81 |
| Automatic tests | 775 of the hub, 575 of the pages |
| Known holes in libraries | 0 reachable; exceptions with their reasons in [`.cargo/audit.toml`](../.cargo/audit.toml) |
| Covered | source, running hub, plugin sandbox, connectors against simulated devices, installer, dependencies |
| Not covered | real appliances and makers' accounts, Raspberry Pi, iPhones and Android phones, Safari, the kernel, the bundled SQLite, D-Bus, go2rtc and ffmpeg |
| Independent audit | none |

## Risks that remain

| # | Risk | Why, and what the owner can do |
|---|---|---|
| R1 | Plain HTTP is the way in on a new hub | No public authority signs `.local` names. Set up a name every device accepts, or let each device trust the hub once: [both ways](guide.md#https). Afterwards: *Only over an encrypted connection*. Until then assume that everybody in the Wi-Fi can read along |
| R2 | Members see all cameras and arrivals and can open every lock. Guards see all cameras, those inside the house included | The first is meant for a household, the second for people you have hired to watch. Give no account to people who should not |
| R3 | The first caller in the home network owns a new hub | Create the account at once |
| R4 | Everything on the SD card is readable for whoever takes it, backups too | A key on the same card would not help. Encrypt the data partition with LUKS, keep backups in a safe place |
| R5 | These cannot protect themselves in the network: KNX, ECHONET Lite, Modbus and SunSpec, Ecowitt, Yeelight, LIFX, Govee, Marstek, Atomberg, Bluetooth sensors (no sign-in); Lutron, Hubitat, SONOFF iHost, first-generation Loxone, Nanoleaf, sonnen, OpenSprinkler, Kodi, CCU, JUDO, OCPP 1.6, LG televisions of the years before encryption (password or key readable) | Nothing in the hub can repair a protocol. Put such devices into a network of their own, and let no scenario open a door because of one of them |
| R6 | Fibaro, BRAVIA, Loxone and LG webOS may fall back to an open connection while they are being connected | Some models speak nothing else. Connect them while no guests are in the network |
| R7 | The Matter server has no sign-in | Keep it on the hub itself (`127.0.0.1`) |
| R8 | A maker's cloud can see and switch what is connected through it | That is how these devices work. Prefer connections in the home network |
| R9 | A live picture that is already running may outlast the end of a session by moments | It runs between the browser and go2rtc |
| R10 | Plugins with “control other devices” can open doors | That is what the permission says. The journal names the plugin |
| R11 | Recognising faces can be fooled by a photograph | It opens no doors by itself; do not write a scenario that does |
| R12 | No second factor | By decision: the hub is not made to be reached from outside, where one would help. Come in through a VPN |
| R13 | An assistant with a key does what it reads, also when a web page tells it to do harm | No hub can tell the two apart. Give it a key that cannot open doors, and let it ask you before it acts |
| R14 | With a public name everybody can look up that name and the hub's address at home, and whoever steals the DNS token can point the name elsewhere and get a certificate for it | Take a name of its own and a token that is good for this domain only. Whoever wants neither uses the hub's own certificate |

## ISO 27001:2022

| Annex A | Here | For the company to do |
|---|---|---|
| 5.7, 8.8 threat intelligence, vulnerabilities | weekly check of all libraries, Dependabot, [SECURITY.md](../SECURITY.md) | read and answer reports within the times aimed for |
| 5.15, 5.18, 8.2, 8.3 access | the list above, one test for all routes, journal of refusals | two people with rights in the GitHub organisation, review of them twice a year |
| 5.17, 8.5 authentication | Argon2, brakes, password list, password again | hardware keys for everybody who can publish |
| 5.19–5.22, 8.30 suppliers | locked versions with checksums, list of components in every release | keep a list of suppliers: GitHub, Open-Meteo, the makers |
| 5.24–5.28 incidents | journal, system log | who decides, who writes to the owners, practised once a year |
| 5.31–5.34 law, personal data | everything stays at home, days of storage can be set, deletion of faces, people and recordings | record of processing, privacy notice for the website, position on the EU Cyber Resilience Act as the publisher of free software that is not sold |
| 7.10, 8.10, 8.13 media, deletion, backup | backup and restore, `install.sh --remove --with-data` | – |
| 8.6 capacity | limits for requests, devices, plugins, journal | – |
| 8.9 configuration | confined services, safe values from the start | – |
| 8.12, 8.24 leaks, cryptography | TLS, Argon2, masked secrets, private certificate authority | keep the key that signs the Android app off computers used every day, with a copy that cannot get lost |
| 8.15–8.17 logging, clock | journal, system log | – |
| 8.20–8.23 networks | `Host` and `Origin` checks, no foreign addresses in the page, sandbox without a network | – |
| 8.25–8.29, 8.31, 8.32 development | tests, linters and audits at every change, reproducible releases | branch protection, a second pair of eyes for every change, change log |
| 4–10 (the management system itself) | – | scope, risk assessment, statement of applicability, objectives, training, internal audit, management review |

## Repeating the checks

```sh
cargo test                                  # access list, brakes, sandbox, connectors
cargo audit && (cd web && npm audit)        # known holes
systemd-analyze security domochek go2rtc    # how confined the services are
journalctl -u domochek | grep fingerprint   # what to compare before trusting the hub
```

# Security of Domochek

*На русском: [security.ru.md](security.ru.md)*

What the hub protects, how, what the audit of 24 December 2026 and the [second review](#second-review-25-december-2026) before the first release have found and what remains. It is written so that it can be used as evidence on the way to ISO/IEC 27001; the standard certifies an organisation and its processes, not a program, so [the last section](#iso-270012022) says what the code covers and what only the company can do.

Domochek is a free open-source project and is not sold; the times in [SECURITY.md](../SECURITY.md) are goals, not a contract. Guard accounts and the certificate for a public name were added after the audit, on 25 December 2026, and are covered by the same tests.

The audit was made by the developers with tools and by hand, not by an independent body. It covered the source code, a running hub, the plugin sandbox, the connectors against simulated devices, the installer and the dependencies. **It did not cover** real appliances and makers' accounts, a Raspberry Pi, iPhones and Android phones, Safari, the kernel, or the bundled C and Go programs (SQLite, D-Bus, go2rtc, ffmpeg).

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

`PUT /home`, `PUT /settings`, `GET /geocode`, `POST /discovery`, `POST /devices`, `PATCH /devices/{id}`, `DELETE /devices/{id}`, `GET /devices/{id}/connection`, `POST /devices/{id}/replace`, `GET /makers`, `POST /makers/{maker}`, `POST /makers/{maker}/{link}`, `DELETE /makers/{maker}/{link}`, `POST /people`, `DELETE /people/{id}`, `POST /people/{id}/faces`, `DELETE /people/{id}/faces`, `GET /faces`, `POST /automations`, `DELETE /automations/{id}`, `GET /users`, `GET /speech/packs`, `POST /speech/packs/{id}`, `DELETE /speech/packs/{id}`, `GET /keys`, `DELETE /keys/{id}`, `GET /plugins`, `DELETE /plugins/{id}`, `POST /plugins/{id}/disable`, `PUT /plugins/{id}/settings`, `GET /certificate`, `GET /journal`.

### Administrator who has typed the password in the last ten minutes

What could give the whole house away. Otherwise the hub answers 428 and the page asks for the password.

`POST /users`, `POST /keys`, `DELETE /users/{id}`, `POST /plugins`, `POST /plugins/{id}/enable`, `PUT /certificate`, `DELETE /certificate`, `GET /backup`, `POST /restore`, and `PUT /settings` when the address of go2rtc changes, because the hub sends its password there.

## How it is protected

- **Sessions.** 256 random bits in an `HttpOnly`, `SameSite=Strict` cookie, stored only as a hash. A session counts only over the channel it was opened on: one from plain HTTP is worthless over HTTPS and the other way round. It ends after 30 days without use, with a new password, with the account, after a restore, or by hand in *Settings → Accounts*; an account has at most 50, the oldest goes first. Live connections end with it at once.
- **Passwords.** Argon2, at least 8 characters, not among the 5,000 most common ones. Two hashes at a time, so that guessing does not stop the hub.
- **Guessing.** Every address and every account has a brake that grows, chargers one of their own. Knowing an account's name does not lock its owner out at home.
- **Doors.** Every command is checked against what the device can do. A phone that is only seen in the Wi-Fi counts as home, but scenarios open locks and gates only once it has shown its key.
- **Certificates at home.** Devices sign their own certificates, so the hub remembers what it is shown in the first minute, some have several, and refuses any other later. It follows a device to a new address by itself only if the certificate proves it and the device answers there, or if there is nothing to lose: whatever has a password or a key and no certificate waits for the owner. Some old devices sign with keys no longer accepted; the hub then still notices another certificate, but cannot prove who holds it, and does not follow such a device.
- **A name every device accepts.** Let's Encrypt signs a name of the owner's; the proof goes through DNS, so nothing has to reach the hub from outside. The key and the DNS token stay in the hub's database. Under that name the hub answers only over HTTPS, and it takes no other foreign name. An address that belongs to something else, such as a website, is left alone.
- **Clouds.** Real certificates only, no redirects to other servers, live connections only to the maker's own names where these are documented.
- **Plugins.** Each in bubblewrap: no view of the hub's data, no network without permission, no namespaces of its own, limits on memory, processes, files, messages and log lines. Permissions are granted by hand and lost when the author changes; when a plugin gets other settings, such as another address, its passwords have to be typed again. On Ubuntu, which forbids sandboxes to programs it does not know, the installer adds an AppArmor profile that allows them for the hub alone. Android has no such sandbox, so there they do not start.
- **The Android app.** Its data are in the app's own closed folder and stay out of Android's backup. It never asks where the device is; Bluetooth is a permission of its own, asked for by a button and only from Android 12 on, and what is heard reaches the hub through a pipe, not a port. The hub is the same program with the same checks. Only the job that publishes a release has the signing key, and nothing is built there.
- **The assistant.** Off until an administrator switches it on. It knows a list of rules and no language model, acts with the rights of whoever speaks to it, and goes through the same checks as a tap. Opening a door or starting an oven waits for a “yes” in the same conversation. Sentences are not written down; doors are, in the journal.
- **Programs with a key (MCP).** A key is made by an administrator after typing the password, is shown once and stored as a hash. It only looks, or also controls, or also opens doors, and goes with the account of whoever made it. 120 calls a minute; doors are in the journal under its name.
- **The page.** A content security policy without any `unsafe`, no foreign scripts, fonts or addresses. The service worker keeps no answers of the hub.
- **The services.** Own users without rights, read-only system, filtered system calls. The camera program gets no capabilities at all.
- **The journal.** *Settings → Access.* Sign-ins, refusals, every change, locks and gates, with name, address and time; 20,000 lines, and what was refused can only push out other refusals. The same lines go to the system's log. It survives a restore. Nobody can change it through the hub.

## Findings

High, medium and low are our judgement for a hub in a home network. **All findings below are fixed in the source and covered by tests or a repeated attack unless the last column says otherwise.**

### Access and sessions

| # | Severity | Finding | Class | Fix |
|---|---|---|---|---|
| A1 | High | Over plain HTTP somebody in the Wi-Fi can take over an administrator's session | CWE-319, A02:2021, T1557 | separate sessions for HTTP and HTTPS, `__Host-` cookie, switch “only encrypted”. **Off by default**: see R1 |
| A2 | Medium | Any member could fetch the phone key of anybody and come home in their name | CWE-639, API1:2023, T1078 | only the account that linked a phone sees its key |
| A3 | Medium | A copied Wi-Fi address counted as a person coming home and could open doors | CWE-290, T1557.002 | doors wait for the phone's own key |
| A4 | Medium | A removed account kept the phone keys it had linked | CWE-613, T1078 | they go with the account |
| A5 | Medium | Guessing passwords could be spread over addresses, or the brake reset by one's own sign-in | CWE-307, T1110.001 | brakes per account and per address |
| A6 | Medium | Abandoned sign-ins filled the memory; a thousand silent connections stopped the hub | CWE-770, CWE-400, T1499 | what was begun is finished, 15 seconds to speak up, 65,536 connections |
| A7 | Medium | No log of sign-ins and changes | CWE-778, A09:2021 | the journal |
| A8 | Medium | A backup brought back ended sessions and could carry hidden triggers | CWE-613, CWE-502 | sessions are deleted, triggers and views refused, the journal is carried over |
| A9 | Medium | Accounts, plugins and backups were open to whoever found an unlocked administrator's tablet | CWE-306, A07:2021 | the password again |
| A10 | Medium | Members received the address and user of the broker and passwords inside camera addresses | CWE-200, CWE-522, API3:2023 | not sent, or veiled |
| A11 | Low | Programs on the hub could invent the address they came from | CWE-348 | believed only from a proxy that the owner has named |
| A12 | Low | Members could run scenarios an administrator had switched off | CWE-862, API5:2023 | refused |
| A13 | Low | A stranger could keep a charger from reconnecting | CWE-645 | counted by address, not by charger |
| A14 | Low | A new hub belonged to the first caller, also from the internet | CWE-1188, T1078.001 | only from the home network. See R3 |

### Devices and clouds

| # | Severity | Finding | Class | Fix |
|---|---|---|---|---|
| B1 | High | A device that went silent was followed to whoever used its name, and its password was sent there | CWE-290, CWE-522, T1557 | see “Certificates at home”; otherwise the owner is told and decides |
| B2 | High for bridges with locks, otherwise medium | Every certificate of a device at home was believed | CWE-295, T1557 | the first one is remembered |
| B3 | Medium | A cloud could redirect the hub into the home network, with keys | CWE-918, API7:2023 | redirects only within the same server |
| B4 | Medium | Addresses named by a cloud were called unchecked, twice with the token | CWE-918, API10:2023 | only encrypted, and only the maker's own names where they are documented |
| B5 | Medium | A device could fill the disk with states | CWE-770, T1499 | type and length checked, 120 stored changes a minute |
| B6 | Medium | The callback server for CCU read 8 MiB from anybody | CWE-770, CWE-306 | the sender is checked first, a random address, less and shorter |
| B7 | Medium | MQTT only without encryption | CWE-319 | TLS switch, and a warning without it |
| B8 | Medium | `--with-mqtt` installed a broker that takes orders from every program on the hub, plugins included | CWE-306, CWE-1188, T1210 | password, local only |
| B9 | Low | A foreign page could put another account in the place of the owner's | CWE-352 | `state` is compared |
| B10 | Low | One bridge could speak for the devices of another; fans could be forged; answers without a limit | CWE-345, CWE-770 | fixed one by one |

### Plugins, services, supply chain

| # | Severity | Finding | Class | Fix |
|---|---|---|---|---|
| C1 | Medium | A plugin could stop the hub by using up memory, again after every restart | CWE-770, T1499 | limits; the kernel takes the plugin first |
| C2 | Medium | A plugin could prevent its own removal | CWE-459, T1554 | it is forgotten first, then deleted, locked folders included |
| C3 | Medium | The services had more rights than they need, above all the one that reads camera streams | CWE-250, CIS | both confined |
| C4 | Low | The sandbox allowed namespaces of its own; log lines without a limit; messages that looked like the hub's; a package with the same name took over secrets | CWE-693, CWE-779, CWE-451, CWE-345 | fixed |
| C5 | Low | go2rtc asked Google and Cloudflare for the home's address at every live picture, and refused the hub's own clips | CWE-359 | no outside servers, clips work |
| C6 | Low | The hub's authority could also vouch for mail; the server certificate was renewed only at a restart | CWE-295 | web servers only; renewed by itself |
| C7 | Low | Twelve known holes in two libraries, none reachable | CWE-1395, A06:2021 | one updated. The other comes with the MQTT library, which uses only its type for errors; there is no newer one. Checked at every change and every week |
| C8 | Medium | Releases without proof of where they come from | CWE-347, T1195.002 | reproducible archives, list of components, signed proof from the build server |

### The page

| # | Severity | Finding | Class | Fix |
|---|---|---|---|---|
| D1 | Medium | The hub's certificate was handed out without anything to compare it with | CWE-494, T1553.004 | the installer shows the fingerprint |
| D2 | Medium | After signing out, the phone's key and messages stayed in the browser, and the next person came home in the name of the last | CWE-212 | cleared; a key belongs to one account |
| D3 | Medium | A device or reading called `constructor` crashed pages for everybody | CWE-1321, T1499 | such names are harmless |
| D4 | Low | Signing out without a connection looked successful | CWE-613 | it says that it failed |
| D5 | Low | The content security policy was looser than needed; HSTS could have locked people out of other services | CWE-693 | tightened; HSTS only with the switch and for 30 days |

### Second review, 25 December 2026

Before the first release two language models of other makers read the whole source in 29 parts and reported what they suspected. Every report, about 200 of them, was checked in the source before anything was changed; what was wrong, already known or harmless is not listed. Faults without a bearing on security were fixed as well. Not all of these fixes have a test of their own.

| # | Severity | Finding | Class | Fix |
|---|---|---|---|---|
| E1 | High | Whoever used the name of a silent device could have the hub save a wrong address for it, and get its password when the owner connected it again | CWE-290, CWE-345 | a new address is tried first and saved only if the device proves itself there; it never takes the certificates of another device |
| E2 | High | A lock that jammed or lost its position went on being shown as locked | CWE-754 | what is not known any more is not shown |
| E3 | Medium | A question or a “not” in a sentence could still start a scenario by its name | CWE-863 | such sentences start nothing |
| E4 | Medium | An administrator's open tablet was enough to send go2rtc's password to another address | CWE-522, CWE-306 | the password again |
| E5 | Medium | A television or panels with a key of their own, but without encryption, were followed like something without a password | CWE-522 | they wait for the owner |
| E6 | Medium | Two tasks could wait for each other for ever while totals were read | CWE-833 | one order for all locks |
| E7 | Medium | A broken or malicious bridge, camera or station could fill the memory: states of Loxone, nested camera messages, texts waiting to be recognised, Bluetooth on Android | CWE-770, CWE-674 | limits everywhere |
| E8 | Medium | Strangers' connections to the callback of CCU, although refused, were kept open | CWE-400 | hung up at once |
| E9 | Medium | A camera typed in with `https` could be answered without encryption | CWE-319 | stays encrypted |
| E10 | Medium | A plugin that was given another address kept the password of the old one | CWE-522 | typed again |
| E11 | Medium | A restore could be made from a file with traps in it before it was looked at, and left its parts behind | CWE-502, CWE-459 | checked first, tidied up |
| E12 | Low | The hub's authority could vouch for a foreign name set by hand; sessions without a limit; alarms of a fluttering sensor buried everything else; names from the network could point outside the home | CWE-295, CWE-770, CWE-941 | limits |
| E13 | Low | A bridge reported devices as reachable that were not, a charger with several mistakes locked the owner out, a microphone stayed on after an error | CWE-754, CWE-645 | fixed one by one |

## Risks that remain

| # | Risk | Why, and what the owner can do |
|---|---|---|
| R1 | Plain HTTP is the way in on a new hub | No public authority signs `.local` names. Set up a name every device accepts, or let each device trust the hub once: [both ways](guide.md#https). Afterwards: *Only over an encrypted connection*. Until then assume that everybody in the Wi-Fi can read along |
| R2 | Members see all cameras and arrivals and can open every lock. Guards see all cameras, those inside the house included | The first is meant for a household, the second for people you have hired to watch. Give no account to people who should not |
| R3 | The first caller in the home network owns a new hub | Create the account at once |
| R4 | Everything on the SD card is readable for whoever takes it, backups too | A key on the same card would not help. Encrypt the data partition with LUKS, keep backups in a safe place |
| R5 | These cannot protect themselves in the network: KNX, ECHONET Lite, Modbus and SunSpec, Ecowitt, Yeelight, LIFX, Govee, Marstek, Atomberg, Bluetooth sensors (no sign-in); Lutron, Hubitat, SONOFF iHost, first-generation Loxone, Nanoleaf, sonnen, OpenSprinkler, Kodi, CCU, OCPP 1.6, LG televisions of the years before encryption (password or key readable) | Nothing in the hub can repair a protocol. Put such devices into a network of their own, and let no scenario open a door because of one of them |
| R6 | Fibaro, BRAVIA, Loxone and LG webOS may fall back to an open connection while they are being connected | Some models speak nothing else. Connect them while no guests are in the network |
| R7 | The Matter server has no sign-in | Keep it on the hub itself (`127.0.0.1`) |
| R8 | A maker's cloud can see and switch what is connected through it | That is how these devices work. Prefer connections in the home network |
| R9 | A live picture that is already running may outlast the end of a session by moments | It runs between the browser and go2rtc |
| R10 | Plugins with “control other devices” can open doors | That is what the permission says. The journal names the plugin |
| R11 | Recognising faces can be fooled by a photograph | It opens no doors by itself; do not write a scenario that does |
| R12 | No second factor | Decided on 25 December 2026: the hub is not made to be reached from outside, where one would help. Come in through a VPN |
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

# Contributing

- Problems with security go to the address in [SECURITY.md](SECURITY.md), never into a public issue.
- For anything larger than a fix, open an issue first.
- Before you send a change: `cargo fmt && cargo clippy --all-targets && cargo test` and, in `web/`, `npm run build && npm test`.
- At least 90 % of the lines of the hub and of the web page are run by tests; GitHub refuses less. `.github/coverage.py` and `npm run test:pages` count them.
- A new address of the hub belongs in one of the groups of `router` in `src/api.rs` and into the list in [docs/security.md](docs/security.md); a test insists on both.
- New logic brings one small test. New libraries need a reason and a licence that goes with MIT and Apache-2.0.
- Never commit databases, keys, recordings, or a plan of a real home.
- What you send in is licensed like the rest: MIT or Apache-2.0, at the choice of whoever uses it.

## Build and run

On Linux it needs a C compiler (`sudo apt install build-essential git`), a current stable Rust from [rustup.rs](https://rustup.rs) (built with 1.100) and Node 22.12 or newer.

```sh
git clone https://github.com/pwn-all/Domochek && cd Domochek
(cd web && npm ci && npm run build)   # the server embeds web/dist
cargo run                             # http://localhost:8080
```

To install what you have built as a service on this machine, the way a release does it:

```sh
cargo build --release && cp target/release/domochek packaging/ && sudo packaging/install.sh
```

While you change things:

```sh
(cd web && npm run dev)               # live reload, talks to the server on 8080
cargo test && (cd web && npm test)    # the sandbox test needs bubblewrap
cargo build && (cd web && npm run test:pages)   # the pages in a browser with a hub behind them; CHROME=/usr/bin/chromium if it is not Chrome
./packaging/release.sh aarch64        # or x86_64: the archive of a release, on Debian 12 with gcc-aarch64-linux-gnu and the Rust target
```

| Where | What |
|---|---|
| `src/hub.rs` | devices, state, events: the centre everything talks to |
| `src/adapters/` | one file or folder per protocol, all behind the `Adapter` trait |
| `src/recorder.rs`, `src/stats.rs` | history, energy, findings |
| `src/automation.rs`, `src/presence.rs`, `src/faces.rs` | rules, people, faces |
| `src/assistant/` | understands sentences; `lang/*.json` is all it knows of a language |
| `src/speech/`, `src/mcp.rs` | speech recognition, the MCP server |
| `web/src/editor/` | the 2D plan editor (SVG) |
| `web/src/scene/` | the 3D house (three.js) |
| `plugins/wled/` | example plugin |
| `packaging/` | installer, release scripts, the Android app |

### The Android app

`./packaging/release.sh android` makes `dist/domochek-<version>-android.apk`. It needs `ANDROID_HOME` with `platforms;android-29`, `platforms;android-36`, `build-tools;37.0.0` and `ndk;30.0.16248370`, a JDK 21, Go, and `rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android`. The app itself is a few small files in `packaging/android/src`; the hub and go2rtc are the same programs as on Linux.

### Builds and releases on GitHub

`.github/workflows/release.yml` checks and builds both Linux archives and the app for a version tag, or by hand under *Actions → Build → Run workflow*; the files hang on the run. A tag such as `v0.1.0`, equal to the version in `Cargo.toml`, publishes them.

Android updates an app only if the new version carries the key of the first one. Whoever publishes makes that key once, keeps a copy where it cannot get lost, and never commits it:

```sh
keytool -genkeypair -keystore domochek.jks -alias domochek -keyalg RSA -keysize 4096 -validity 10950 -dname CN=Domochek
base64 -w0 domochek.jks                 # this goes into the secret ANDROID_KEYSTORE, the password into ANDROID_KEYSTORE_PASSWORD
```

The secrets are under *Settings → Secrets and variables → Actions*. Without them a tag publishes nothing and says so. Builds that are not releases carry a key made up on the spot: good for trials, but a release cannot be installed over them.

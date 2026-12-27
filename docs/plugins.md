# Write a Domochek plugin in ten minutes

A plugin is a program that reads requests on stdin and writes replies on stdout. Any language works. Start with the [Python 3 WLED plugin](../plugins/wled/main.py) to see discovery, HTTP commands and polling. It uses only the standard library. The [WLED JSON API](https://kno.wled.ge/interfaces/json-api/) documents the state and effects endpoints.

## First device

Create a folder called `desk-light`. Save this as `plugin.json` inside it.

```json
{
  "id": "desk-light", "name": "Desk light", "version": "1.0.0", "api": 1,
  "description": "A virtual switch for trying the plugin API.",
  "author": "Local developer", "homepage": "", "license": "MIT OR Apache-2.0",
  "command": ["python3", "-B", "main.py"],
  "permissions": [], "kinds": ["light"],
  "settings": [{"id": "name", "label": "Light name", "default": "Desk"}]
}
```

Save this as `main.py`. The virtual light keeps its state in memory until the plugin restarts.

```python
import json
import sys

def send(**fields):
    print(json.dumps({"jsonrpc": "2.0", **fields}), flush=True)

light = {"key": "desk", "name": "Desk", "kind": "light",
         "capabilities": [{"id": "on", "type": "bool", "writable": True}]}
on = False
for line in sys.stdin:
    request = json.loads(line)
    if "id" not in request:
        continue
    method = request["method"]
    p = request.get("params", {})
    result = None
    if method == "initialize":
        light["name"] = p["settings"]["name"]
    elif method == "discover" and p["kind"] in (None, "light"):
        send(method="candidate", params={"session": p["session"], "candidate": light})
    elif method == "pair":
        result = light
    elif method in ("command", "attach"):
        if method == "command":
            on = p["value"]
        send(method="state", params={"deviceId": p["device"]["id"], "values": {"on": on}})
    send(id=request["id"], result=result)
    if method == "shutdown":
        break
```

From inside the folder, run `python3 -m zipfile -c ../desk-light.zip plugin.json main.py`. Install the zip, approve the empty permission list and enable it. Search using `plugin:desk-light`, add Desk, and toggle it. Replace the in-memory switch with a real device by checking its connection during pairing, reading its state at attach, and reporting confirmed readings after writes.

## Package and settings

Put `plugin.json` at the zip root. Use relative paths without symlinks or parent components. Limits are 64 KiB for the manifest, 52 MiB for the upload, 50 MiB unpacked and 2,000 entries including directories. Package native executables for the hub architecture (Linux aarch64 on Pi 5) and preserve execute bits. A bare interpreter name resolves on the hub. A bundled executable takes precedence. The working directory is the package root. Arguments are passed individually without a shell.

Use all the manifest fields shown above. The ID must match `^[a-z0-9][a-z0-9-]{1,40}$` and stays stable through upgrades. API is the integer 1. List supported device kinds in `kinds`. Each setting has a unique `id`, a `label`, optional boolean `secret` and `optional` flags (both default false), and an optional scalar `default`. Keep credentials out of defaults, arguments and package files. The manager returns the schema in `settings` and current settings in `values`. A saved secret appears as `••••••••`. Resubmitting that mask retains the secret. An enabled plugin restarts after configuration changes.

New installations start disabled. Enabling requires the exact permission set. Upgrades replace the package atomically and retain compatible settings. Additional permissions require fresh approval. Disabling preserves devices and data. Uninstalling removes them, including device history.

| Permission | Access |
| --- | --- |
| `network` | Shares the host network, including localhost, LAN and internet when reachable. |
| `events` | Receives device state changes across the home and can list all public devices. |
| `control` | Can list all public devices and request commands on other adapters through the hub. |
| `notify` | Can create hub notifications. |

Without additional permissions a plugin can discover, maintain, list and command its own devices. Only their owning adapter can publish readings, connectivity or capabilities. Commands always go through hub validation.

## JSON-RPC 2.0 over pipes

Use one UTF-8 JSON object per line, up to 1 MiB. Only what lists all devices may be longer: `initialize` and the reply to `devices`. Flush every line. Reserve stdout for protocol messages. Write short diagnostics to stderr. Keep secrets out of all logs, errors, public names, state and notifications. Use string or number request IDs and echo them unchanged. Notifications omit the ID and receive no reply. Handle interleaved requests while waiting for replies, especially when controlling your own devices. Batches are unsupported.

Example exchange, in order from hub to plugin, plugin to hub, plugin to hub.

```json
{"jsonrpc":"2.0","id":"a1","method":"discover","params":{"session":"s1","kind":"light"}}
{"jsonrpc":"2.0","method":"candidate","params":{"session":"s1","candidate":{"key":"desk","name":"Desk","kind":"light","capabilities":[{"id":"on","type":"bool","writable":true}],"config":{"host":"desk.local"}}}}
{"jsonrpc":"2.0","id":"a1","result":null}
```

Reply with either `result` or `error`. The hub uses a generic user-facing error to protect private information.

```json
{"jsonrpc":"2.0","id":"a2","error":{"code":-32000,"message":"Check the controller address."}}
```

### Hub requests

The result is `null` except for `pair`. A private device has `id`, `key`, `name`, `kind` and `config`. Only its owner gets this representation.

| Method | Example params | Behavior |
| --- | --- | --- |
| `initialize` | `{"api":1,"lang":"en","settings":{"name":"Desk"},"dataDir":"/data","devices":[]}` | First request. Load settings and private devices. The hub then sends attach for each device. |
| `discover` | `{"session":"s1","kind":null}` | Send candidates before replying. Null means all kinds. Echo the session. |
| `pair` | `{"candidate":{"key":"desk","name":"Desk","kind":"light","capabilities":[],"config":{}},"answers":{"host":"desk.local"}}` | Check connectivity and return a complete candidate with a stable key, actual capabilities and private config. |
| `attach` | `{"device":{"id":"d1","key":"desk","name":"Desk","kind":"light","config":{}}}` | Begin reporting readings. Handle repeated attachment safely. |
| `detach` | `{"device":{"id":"d1","key":"desk","name":"Desk","kind":"light","config":{}}}` | Stop work for this device. |
| `command` | `{"device":{"id":"d1","key":"desk","name":"Desk","kind":"light","config":{}},"capability":"on","value":true}` | Write, then report actual state using a separate notification. |
| `shutdown` | `{}` | Flush data, reply and exit promptly. |

Candidates require `key`, `name`, `kind` and `capabilities`. Optional fields are `model`, `detail`, private `config` and `needs`, for example `[{"id":"password","label":"Password","secret":true,"optional":true}]`. Only `config` persists private pairing data. The hub supplies the adapter ID and resolves existing device IDs. A capability requires `id` and `type` (number, bool, text, enum, action or stream). Optional fields are `name`, `unit`, `writable`, `min`, `max`, `step`, `options` (enum and action strings) and `setting` (true for a device's own settings such as sensitivity, which the app keeps apart). An `action` is a row of buttons without a state: `{"id":"action","type":"action","writable":true,"options":["start","pause","stop"]}`; the pressed one arrives as the value of a command. A device with a `status` that works like an appliance (`idle`, `running`, `paused`, `done`, `error`) is animated, and the owner hears when it is done. Report `energy` in kWh, `water` and `gas` in m³, each as a counter that only grows, and `remaining` in minutes. A need may carry a `value` to start its field with. The hub keeps the answers and calls `pair` again when the owner changes them. Use the [shared identifiers](../web/src/lib/types.ts). API 1 has no plugin video transport.

With `events`, the hub also sends notifications like this. State contains only changed fields. A connectivity change may have an empty state.

```json
{"jsonrpc":"2.0","method":"event","params":{"type":"state","deviceId":"d1","state":{"on":true},"online":true,"ts":1780000000000}}
```

### Plugin notifications and requests

```json
{"jsonrpc":"2.0","method":"state","params":{"deviceId":"d1","values":{"on":true}}}
{"jsonrpc":"2.0","method":"online","params":{"deviceId":"d1","online":false}}
{"jsonrpc":"2.0","method":"capabilities","params":{"deviceId":"d1","capabilities":[{"id":"on","type":"bool","writable":true}]}}
{"jsonrpc":"2.0","method":"log","params":{"level":"info","message":"Connected"}}
{"jsonrpc":"2.0","id":1,"method":"devices","params":{}}
{"jsonrpc":"2.0","id":2,"method":"control","params":{"deviceId":"d1","capability":"on","value":true}}
{"jsonrpc":"2.0","id":3,"method":"notify","params":{"title":"Door","body":"Door opened","level":"info"}}
```

Use `candidate` as shown in the discovery exchange. A `state` message marks a device online. Send scalar values for declared capabilities; `null` says that a value is not known any more. The `capabilities` notification replaces the entire list. The manager retains 50 recent log lines and takes at most 600 a minute. The `devices` result is an array of public devices including state and capabilities, excluding keys and config. Successful `control` and `notify` requests return null. Notification levels are `info`, `warning` and `alarm`; the hub puts the name of the plugin before the title and shows at most 20 a minute.

## Reliability and isolation

Requests time out after eight seconds, pairing after twenty. Shutdown gets one second before forced termination. The hub bounds pending requests and outgoing messages at 32 each. It can drop events or discovery results under load. Resync through `devices`. A crash triggers retries after 1, 2, 4 and 8 seconds. Five crashes in ten minutes stop retries and create a warning. Fix the issue and enable the plugin again.

On Linux the hub checks bubblewrap before launch. The package is read-only at `/plugin`. Use the supplied `dataDir` for persistent files, backed by `plugins-data/<id>` in the hub data folder. The sandbox starts with a cleared environment, a fixed PATH and locale, private namespaces, temporary storage, a private proc filesystem and minimal devices. It exposes read-only system programs, libraries and selected certificate, resolver and timezone files. The hub database is outside these mounts under the normal data layout. Keep hub data outside shared system paths.

Only install code you trust. Packages are unsigned. A plugin runs with low priority, may write files of up to 256 MiB and start a limited number of processes, and is the first to be stopped when memory runs out; there is no quota for the CPU or for the disk as a whole. A package with the same id from another author or homepage starts from nothing: no settings, no permissions. An older version stays switched off until you switch it on. Network access can expose local services or send data off the hub. Plugins can disclose anything they receive. Secret masking protects the settings display, and credentials still exist in storage and plugin memory. Review updates even when permissions stay the same.

If bubblewrap or user namespaces are unavailable, startup fails. Setting `DOMOCHEK_PLUGIN_SANDBOX=off` on the hub explicitly disables isolation for **every** plugin. They then have the hub user's filesystem and network access regardless of grants, including possible access to the database. Use that override only for trusted local development.


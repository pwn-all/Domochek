"""Domochek API 1. WLED uses global power and brightness, and segment zero for color and effects."""
import http.client
import json
import re
import socket
import sys
import threading
import time

output = threading.Lock()
watchers = {}
interval = 5


def send(**fields):
    with output:
        print(json.dumps({"jsonrpc": "2.0", **fields}, allow_nan=False), flush=True)


def wled(host, change=None):
    if not re.fullmatch(r"[a-zA-Z0-9._-]{1,253}(:[0-9]{1,5})?", host):
        raise ValueError("Enter a host name or IPv4 address, optionally with a port.")
    conn = http.client.HTTPConnection(host, timeout=2)
    try:
        if change is not None:
            conn.request("POST", "/json/state", json.dumps(change), {"Content-Type": "application/json"})
        else:
            conn.request("GET", "/json/state")
        response = conn.getresponse()
        data = response.read(262145)
        if response.status != 200 or len(data) > 262144:
            raise ValueError("Check the controller address.")
        return json.loads(data)
    finally:
        conn.close()


def effects(host):
    conn = http.client.HTTPConnection(host, timeout=2)
    try:
        conn.request("GET", "/json/eff")
        response = conn.getresponse()
        names = json.loads(response.read(65537))
        if response.status != 200 or not isinstance(names, list) or not 1 <= len(names) <= 256:
            raise ValueError("Check the WLED effects list.")
        if any(not isinstance(n, str) or len(n) > 100 for n in names):
            raise ValueError("Invalid effect name.")
        return names
    finally:
        conn.close()


def discover(params):
    if params.get("kind") not in (None, "light"):
        return

    def found(host):
        candidate = {"key": "wled:" + (host or "manual"), "name": "WLED " + host,
                     "kind": "light", "capabilities": [], "config": {"host": host}}
        if not host:
            candidate["needs"] = [{"id": "host", "label": "Controller host or IP address"}]
        send(method="candidate", params={"session": params["session"], "candidate": candidate})

    found("")
    # A legacy unicast mDNS PTR query. Treat the responding address as a hint and verify at pair time.
    service = b"\x05_wled\x04_tcp\x05local\x00"
    query = b"\x00\x00\x00\x00\x00\x01" + bytes(6) + service + b"\x00\x0c\x00\x01"
    seen = set()
    try:
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
            sock.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_TTL, 255)
            sock.sendto(query, ("224.0.0.251", 5353))
            end = time.monotonic() + 0.6
            while time.monotonic() < end and len(seen) < 32:
                sock.settimeout(max(0.001, end - time.monotonic()))
                data, (host, port) = sock.recvfrom(4096)
                if port == 5353 and service in data.lower() and host not in seen:
                    found(host)
                    seen.add(host)
    except OSError:
        pass


def pair(params):
    candidate = params["candidate"]
    host = candidate["config"]["host"] or params["answers"]["host"].lower().strip()
    state = wled(host)
    if not isinstance(state["on"], bool) or not state["seg"]:
        raise ValueError("Check the controller.")
    names = effects(host)
    return {
        "key": "wled:" + host, "name": "WLED " + host, "kind": "light",
        "config": {"host": host, "effects": names},
        "capabilities": [
            {"id": "on", "type": "bool", "writable": True},
            {"id": "brightness", "type": "number", "unit": "%", "min": 1, "max": 100, "writable": True},
            {"id": "color", "type": "text", "writable": True},
            {"id": "effect", "type": "enum", "name": "Effect", "writable": True,
             "options": [n for n in names if n not in ("RSVD", "-", "")]},
        ],
    }


def refresh(device, change=None):
    config = device["config"]
    if change is not None:
        wled(config["host"], change)
    state = wled(config["host"])
    seg = state["seg"][0]
    rgb = bytes(seg["col"][0][:3]).hex()
    values = {"on": state["on"], "brightness": max(1, round(state["bri"] * 100 / 255)),
              "color": "#" + rgb, "effect": config["effects"][seg["fx"]]}
    send(method="state", params={"deviceId": device["id"], "values": values})


def poll(device, stop):
    while not stop.wait(interval):
        try:
            refresh(device)
        except Exception:
            send(method="online", params={"deviceId": device["id"], "online": False})


def dispatch(method, params):
    global interval
    if method == "initialize":
        interval = max(1, min(300, int(params["settings"].get("interval") or 5)))
    elif method == "discover":
        discover(params)
    elif method == "pair":
        return pair(params)
    elif method in ("attach", "detach"):
        device = params["device"]
        old = watchers.pop(device["id"], None)
        if old:
            old.set()
        if method == "attach":
            stop = watchers[device["id"]] = threading.Event()
            try:
                refresh(device)
            except Exception:
                send(method="online", params={"deviceId": device["id"], "online": False})
            threading.Thread(target=poll, args=(device, stop), daemon=True).start()
    elif method == "command":
        device, key, value = params["device"], params["capability"], params["value"]
        if key == "on":
            change = {"on": value}
        elif key == "brightness":
            change = {"bri": round(value * 255 / 100)}
        elif key == "color" and re.fullmatch(r"#[a-fA-F0-9]{6}", value):
            change = {"seg": [{"id": 0, "col": [list(bytes.fromhex(value[1:]))]}]}
        elif key == "effect":
            change = {"seg": [{"id": 0, "fx": device["config"]["effects"].index(value)}]}
        else:
            raise ValueError("Check the light setting.")
        refresh(device, change)
    elif method != "shutdown":
        raise ValueError("Unknown request.")


for line in sys.stdin:
    request = json.loads(line)
    if "id" not in request:
        continue
    try:
        result = dispatch(request["method"], request.get("params", {}))
        send(id=request["id"], result=result)
    except Exception:
        send(id=request["id"], error={"code": -32000, "message": "Check the WLED address and settings."})
    if request["method"] == "shutdown":
        break

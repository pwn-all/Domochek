"""Domochek API 1. WLED uses global power and brightness, and one segment for color and effects."""
import http.client
import json
import queue
import re
import socket
import sys
import threading
import time

output = threading.Lock()
lights = {}
# The segment that each light shows now, by the id of the light.
segments = {}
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
                     "kind": "light", "capabilities": [], "config": {"host": host},
                     # Asked of one that was found too, or nobody could tell it a new address later.
                     "needs": [{"id": "host", "label": "Controller host or IP address", "value": host}]}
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
    # A light that is connected again comes with its old address: the one typed in now is meant.
    host = (params["answers"].get("host") or candidate["config"]["host"]).lower().strip()
    state = wled(host)
    if not isinstance(state["on"], bool) or not state["seg"]:
        raise ValueError("Check the controller.")
    names = effects(host)
    return {
        "key": "wled:" + host, "name": "WLED " + host, "kind": "light",
        "config": {"host": host, "effects": names, "segment": state["seg"][0].get("id", 0)},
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
    # A preset may have taken the segment away that was there when the light was added: then the first one is shown, and told.
    seg = next((s for s in state["seg"] if s.get("id", 0) == config.get("segment", 0)), state["seg"][0])
    segments[device["id"]] = seg.get("id", 0)
    # A strip with white diodes may shine with those alone.
    red, green, blue, white = (seg["col"][0] + [0])[:4]
    rgb = bytes(min(255, c + white) for c in (red, green, blue)).hex()
    # An update of WLED may have brought effects that were not there when the light was added: None takes the old one off.
    effect = config["effects"][seg["fx"]] if 0 <= seg["fx"] < len(config["effects"]) else None
    values = {"on": state["on"], "brightness": max(1, round(state["bri"] * 100 / 255)), "color": "#" + rgb, "effect": effect}
    send(method="state", params={"deviceId": device["id"], "values": values})


def follow(device, away=0):
    """Says that it is away, and again only every five minutes: the hub hears only so much in a minute, and may have missed it.
    Returns when it was said, or 0 while the light answers."""
    try:
        refresh(device)
        return 0
    except Exception:
        if away and time.monotonic() - away < 300:
            return away
        send(method="online", params={"deviceId": device["id"], "online": False})
        return time.monotonic()


def answer(request, run):
    try:
        send(id=request["id"], result=run(request.get("params", {})))
        return True
    except Exception:
        send(id=request["id"], error={"code": -32000, "message": "Check the WLED address and settings."})


def attend(jobs):
    """One thread for each light: it is asked and told one thing after another, and one that is away keeps no other waiting."""
    device, due, away = None, 0, 0
    while True:
        try:
            since, request = jobs.get(timeout=max(0, due - time.monotonic()) if device else None)
        except queue.Empty:
            away = follow(device, away)
            # The hub hears 1200 states a minute from a plugin, and orders have to be answered as well.
            due = time.monotonic() + max(interval, len(segments) / 15)
            continue
        if request["method"] == "command":
            if not answer(request, lambda params: command(params, since)):
                # Perhaps it is away: that is to be seen now, and not when it is asked the next time.
                due = 0
            else:
                away = 0
            continue
        if request["method"] == "attach":
            # It is asked right after this answer, for which the hub waits only a few seconds.
            device, due, away = request["params"]["device"], 0, 0
        # It may be another controller now.
        segments.pop(request["params"]["device"]["id"], None)
        send(id=request["id"], result=None)
        if request["method"] == "detach":
            return


def command(params, since):
    # The hub starts a plugin anew that is silent for eight seconds, and so much comes together when a light is away.
    if time.monotonic() - since > 4:
        raise TimeoutError
    device, key, value = params["device"], params["capability"], params["value"]
    segment = segments.get(device["id"], device["config"].get("segment", 0))
    if key == "on":
        change = {"on": value}
    elif key == "brightness":
        change = {"bri": round(value * 255 / 100)}
    elif key == "color" and re.fullmatch(r"#[a-fA-F0-9]{6}", value):
        change = {"seg": [{"id": segment, "col": [list(bytes.fromhex(value[1:]))]}]}
    elif key == "effect":
        change = {"seg": [{"id": segment, "fx": device["config"]["effects"].index(value)}]}
    else:
        raise ValueError("Check the light setting.")
    refresh(device, change)


def dispatch(method, params):
    global interval
    if method == "initialize":
        # Somebody typed it: "1,5", or only a space.
        try:
            interval = max(1, min(300, float(str(params["settings"].get("interval") or 5).replace(",", "."))))
        except ValueError:
            interval = 5
    elif method == "discover":
        discover(params)
    elif method == "pair":
        return pair(params)
    elif method != "shutdown":
        raise ValueError("Unknown request.")


for line in sys.stdin:
    request = json.loads(line)
    if "id" not in request:
        continue
    if request["method"] in ("attach", "detach", "command"):
        light = request["params"]["device"]["id"]
        if light not in lights:
            lights[light] = queue.Queue()
            threading.Thread(target=attend, args=(lights[light],), daemon=True).start()
        lights[light].put((time.monotonic(), request))
        # Its thread ends with this request. Should the light come back, it gets a new one.
        if request["method"] == "detach":
            del lights[light]
    else:
        answer(request, lambda params: dispatch(request["method"], params))
    if request["method"] == "shutdown":
        break

//! Netatmo weather stations, thermostats and valves, and what Legrand and BTicino sell as “with Netatmo” (lights, sockets,
//! shutters, meters, Smarther thermostats), in the maker's cloud: https://dev.netatmo.com/apidocumentation/weather, …/energy
//! and …/control. The envelopes, names and ids of the answers come from the OpenAPI files behind those pages.
//! A user may ask 500 times an hour; stations send something new only about every ten minutes.
use super::*;

pub struct Netatmo {
    /// Both the interface and the sign-in.
    api: String,
}
impl Default for Netatmo {
    fn default() -> Self {
        Self { api: "https://api.netatmo.com".into() }
    }
}

/// A link made before the last six were added goes on working without them.
const SCOPE: &str = "read_station read_thermostat write_thermostat read_magellan write_magellan read_smarther write_smarther read_mhs1 write_mhs1";
const MODES: [(&str, &str); 7] =
    [("schedule", "auto"), ("home", "auto"), ("manual", "heat"), ("max", "boost"), ("off", "off"), ("away", "away"), ("hg", "frost_guard")];

/// A station or one of its modules.
fn station(m: &Value) -> Option<Thing> {
    let of = m["type"].as_str().unwrap_or_default();
    let kind = if matches!(of, "NAModule1" | "NAModule2" | "NAModule3") { "weather" } else { "climate_sensor" };
    let name = [&m["module_name"], &m["home_name"]].into_iter().find_map(Value::as_str).unwrap_or("Netatmo");
    let mut t = Thing::new(m["_id"].as_str()?, name, kind);
    t.model = Some("Netatmo".into());
    t.online = m["reachable"] != false;
    let d = &m["dashboard_data"];
    let n = Capability::number;
    for (id, unit, field) in [
        ("temperature", "°C", "Temperature"),
        ("humidity", "%", "Humidity"),
        ("co2", "ppm", "CO2"),
        ("noise", "dB", "Noise"),
        ("pressure", "hPa", "Pressure"),
        ("wind_direction", "°", "WindAngle"),
        ("rain", "mm", "sum_rain_24"),
    ] {
        t.says(n(id, unit), d[field].clone());
    }
    // What came down in the last five minutes; the sum of an hour would let it rain long after the shower.
    t.says(n("rain_rate", "mm/h"), json!(d["Rain"].as_f64().map(|mm| (mm * 120.).round() / 10.)));
    for (id, field) in [("wind_speed", "WindStrength"), ("wind_gust", "GustStrength")] {
        t.says(n(id, "m/s"), json!(d[field].as_f64().map(|kmh| (kmh / 0.36).round() / 10.)));
    }
    t.says(n("battery", "%"), m["battery_percent"].clone());
    Some(t)
}

fn text(id: &Value) -> Option<String> {
    id.as_str().map(String::from).or_else(|| id.as_u64().map(|n| n.to_string()))
}

/// A room with a thermostat or a valve in it.
fn room(home: &str, name: &str, r: &Value) -> Option<Thing> {
    let id = text(&r["id"])?;
    let mode = r["therm_setpoint_mode"].as_str()?;
    let mut t = Thing::new(format!("room:{id}"), name, "thermostat");
    t.model = Some("Netatmo".into());
    t.online = r["reachable"] != false;
    let word = MODES.iter().find(|m| m.0 == mode).map_or(mode, |m| m.1);
    // “Away” and frost protection are for the whole home and belong to the maker's app.
    t.says(Capability::list("mode", "enum", &["auto", "heat", "boost"]).writable(), word);
    let target = Capability { step: Some(0.5), ..Capability::number("target_temperature", "°C").writable().range(7., 30.) };
    t.says(target, r["therm_setpoint_temperature"].clone());
    t.says(Capability::number("temperature", "°C"), r["therm_measured_temperature"].clone());
    t.says(Capability::number("humidity", "%"), r["humidity"].clone());
    t.says(Capability { name: Some("Heating power".into()), ..Capability::number("heating_power", "%") }, r["heating_power_request"].clone());
    t.config.extend([("home".into(), json!(home)), ("room".into(), json!(id))]);
    Some(t)
}

/// A light, a socket, a shutter or a meter. `named` is the same module in the list of the home, which knows its name.
fn module(home: &str, m: &Value, named: &Value) -> Option<Thing> {
    let id = m["id"].as_str()?;
    let closes = m.get("target_position").is_some();
    let kind = match m["type"].as_str().or(named["type"].as_str())? {
        // Gateways and remotes have nothing to show, thermostats and valves are shown as rooms.
        "NLG" | "NLGS" | "BNMH" | "NLT" | "BNS" | "BNTH" | "OTH" | "OTM" | "NRV" | "NAPlug" | "NATherm1" => return None,
        "NLP" | "NLPM" | "NLC" | "BNCS" | "BNTR" => "plug",
        "NLF" | "NLL" | "NLM" | "NLPT" | "BNIL" | "BNLD" | "BN3L" => "light",
        "NLPC" | "NLE" | "NLPS" | "BNXM" => "meter",
        _ if closes => "cover",
        _ if m.get("on").is_some() => "switch",
        _ => "other",
    };
    let kind = if named["appliance_type"] == "light" && !closes { "light" } else { kind };
    let mut t = Thing::new(format!("module:{id}"), named["name"].as_str().unwrap_or("Legrand"), kind);
    t.model = Some("Legrand / BTicino".into());
    t.online = m["reachable"] != false;
    if closes {
        let at = m["current_position"].as_u64();
        crate::adapters::driven(true).into_iter().for_each(|c| t.can(c));
        t.state.insert("status".into(), json!(at.map(|p| if p == 0 { "closed" } else { "open" })));
        // A step of 100 is a shutter that only knows its two ends.
        if m["target_position:step"] != 100 {
            t.says(Capability::number("position", "%").writable().range(0., 100.), json!(at));
        }
    } else {
        t.says(Capability::bool("on").writable(), json!(m["on"].as_bool()));
        t.says(Capability::number("brightness", "%").writable().range(1., 100.), json!(m["brightness"].as_u64()));
    }
    t.says(Capability::number("power", "W"), json!(m["power"].as_f64()));
    let low = m["battery_state"].as_str().map(|w| matches!(w, "very_low" | "low"));
    t.says(Capability { name: Some("Battery is low".into()), ..Capability::bool("battery_low") }, json!(low));
    t.config.extend([("home".into(), json!(home)), ("module".into(), json!(id)), ("bridge".into(), m["bridge"].clone())]);
    (!t.caps.is_empty()).then_some(t)
}

/// What to tell a module, or a room with a Smarther thermostat, whose boost needs an end: the shortest there is, 30 minutes.
fn told(d: &Device, cap: &str, value: &Value) -> Result<Value> {
    let c = &d.config;
    let (list, id, set) = if c["module"].is_string() {
        let set = match (cap, value.as_str().unwrap_or_default()) {
            ("action", "open") => json!({"target_position": 100}),
            ("action", "close") => json!({"target_position": 0}),
            ("action", "stop") => json!({"target_position": -1}),
            ("position", _) => json!({"target_position": value.as_f64().context(GONE)?.clamp(0., 100.).round()  as i64}),
            ("on", _) => json!({"on": value == true}),
            ("brightness", _) => json!({"brightness": value.as_f64().context(GONE)?.clamp(1., 100.).round() as i64}),
            _ => bail!(GONE),
        };
        ("modules", &c["module"], set)
    } else {
        let mut set = Map::new();
        for (k, v) in change(d, cap, value)? {
            match k {
                "mode" => set.insert("therm_setpoint_mode".into(), json!(v)),
                _ => set.insert("therm_setpoint_temperature".into(), json!(v.parse::<f64>()?)),
            };
            if v == "max" {
                set.insert("therm_setpoint_end_time".into(), json!(now_ms() / 1000 + 1800));
            }
        }
        ("rooms", &c["room"], Value::Object(set))
    };
    let mut one = Map::from_iter([("id".into(), id.clone())]);
    if c["bridge"].is_string() {
        one.insert("bridge".into(), c["bridge"].clone());
    }
    one.extend(set.as_object().cloned().unwrap_or_default());
    Ok(json!({"home": {"id": c["home"], list: [one]}}))
}

/// What to tell a room; a temperature holds for as long as the owner chose in the app.
fn change(d: &Device, cap: &str, value: &Value) -> Result<Vec<(&'static str, String)>> {
    let temperature = |v: Option<&Value>| ("temp", v.and_then(Value::as_f64).unwrap_or(20.).to_string());
    Ok(match (cap, value.as_str().unwrap_or_default()) {
        ("mode", "auto") => vec![("mode", "home".into())],
        ("mode", "boost") => vec![("mode", "max".into())],
        ("mode", "heat") => vec![("mode", "manual".into()), temperature(d.state.get("target_temperature"))],
        ("target_temperature", _) => vec![("mode", "manual".into()), temperature(Some(value))],
        _ => bail!(GONE),
    })
}

fn status(home: &str, now: &Value, all: &Value) -> Vec<Thing> {
    let named = |list: &str, id: &Value| all[list].as_array().into_iter().flatten().find(|n| text(&n["id"]) == text(id)).unwrap_or(&Value::Null);
    let mut out = vec![];
    for r in now["rooms"].as_array().into_iter().flatten().take(100) {
        let known = named("rooms", &r["id"]);
        let relay = if known["therm_relay"].is_string() { &named("modules", &known["therm_relay"])["type"] } else { &Value::Null };
        // A radiator on a cable outlet has no thermostat; the outlet can be switched.
        if relay != "NLC"
            && let Some(mut t) = room(home, known["name"].as_str().unwrap_or("Netatmo"), r)
        {
            if relay == "BNS" || relay == "BNTH" {
                t.config.insert("smarther".into(), json!(true));
            }
            out.push(t);
        }
    }
    out.extend(now["modules"].as_array().into_iter().flatten().take(300).filter_map(|m| module(home, m, named("modules", &m["id"]))));
    out
}

impl Netatmo {
    async fn get(&self, http: &Client, link: &Link, what: &str, query: &[(&str, &str)]) -> Result<Value> {
        Ok(json(http.get(format!("{}/api/{what}", self.api)).query(query).bearer_auth(link.get("access"))).await?["body"].clone())
    }
    async fn stations(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let said = self.get(http, link, "getstationsdata", &[]).await?;
        let all = said["devices"].as_array().into_iter().flatten().flat_map(|s| [s].into_iter().chain(s["modules"].as_array().into_iter().flatten()));
        Ok(all.take(200).filter_map(station).collect())
    }
    /// The rooms and the modules of a home. Their names are not in the answer about the state but in `all`, the list of it.
    async fn home(&self, http: &Client, link: &Link, home: &str, all: &Value) -> Result<Vec<Thing>> {
        Ok(status(home, &self.get(http, link, "homestatus", &[("home_id", home)]).await?["home"], all))
    }
    async fn token(&self, http: &Client, link: &Link, form: &[(&str, &str)]) -> Result<Option<Map<String, Value>>> {
        let me = [("client_id", link.get("client")), ("client_secret", link.get("secret"))];
        granted(http.post(format!("{}/oauth2/token", self.api)).form(&[&me, form].concat())).await
    }
}

#[async_trait]
impl Maker for Netatmo {
    fn about(&self) -> About {
        let needs = vec![ask("client", "Client ID"), secret("secret", "Client Secret"), ask("redirect", "Return address")];
        About { id: "netatmo", name: "Netatmo / Legrand", cloud: true, kind: "climate_sensor", needs, mdns: None }
    }
    async fn connect(&self, _: &Client, link: &Link) -> Result<Step> {
        let query = [
            ("client_id", link.get("client")),
            ("redirect_uri", link.get("redirect")),
            ("scope", SCOPE),
            ("state", &link.id),
            ("response_type", "code"),
        ];
        let url = reqwest::Url::parse_with_params(&format!("{}/oauth2/authorize", self.api), query)?;
        Ok(Step::Agree { url: url.into(), code: None, keys: Map::new() })
    }
    async fn finish(&self, http: &Client, link: &Link, code: &str) -> Result<Option<Map<String, Value>>> {
        let form = [("grant_type", "authorization_code"), ("code", code), ("redirect_uri", link.get("redirect")), ("scope", SCOPE)];
        self.token(http, link, &form).await
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        self.token(http, link, &[("grant_type", "refresh_token"), ("refresh_token", link.get("refresh"))]).await?.context(SIGN_IN)
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let (stations, homes) = (self.stations(http, link).await, self.get(http, link, "homesdata", &[]).await);
        // Few people have both, and nobody should lose one because of the other.
        if let (Err(e), Err(_)) = (&stations, &homes) {
            bail!("{e:#}");
        }
        let mut out = stations.unwrap_or_default();
        for h in homes.unwrap_or_default()["homes"].as_array().into_iter().flatten().take(10) {
            if let (Some(id), Some(_)) = (h["id"].as_str(), h["modules"].get(0)) {
                out.extend(self.home(http, link, id, h).await.unwrap_or_default());
            }
        }
        Ok(out)
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let mut homes: Vec<&str> = devices.iter().filter_map(|d| d.config["home"].as_str()).collect();
        homes.sort();
        homes.dedup();
        let mut out = if devices.iter().any(|d| d.config["home"].is_null()) { self.stations(http, link).await? } else { vec![] };
        for home in homes {
            match self.home(http, link, home, &Value::Null).await {
                // Their servers stumble now and then, which says nothing about this home.
                Err(e) if e.to_string() == BUSY || e.to_string().contains("error: 5") => {
                    out.extend(devices.iter().filter(|d| d.config["home"] == home).map(Thing::skipped))
                }
                // One home that is not reachable does not silence the others.
                other => out.extend(lacking(other)?),
            }
        }
        Ok(out)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        if d.config["module"].is_string() || d.config["smarther"] == true {
            let request = http.post(format!("{}/api/setstate", self.api)).bearer_auth(link.get("access"));
            let said = json(request.json(&told(d, cap, value)?)).await?;
            ensure!(said["body"]["errors"].as_array().is_none_or(Vec::is_empty), "The device did not answer the gateway. Try again.");
            return Ok(());
        }
        let text = |k: &str| d.config[k].as_str().map(String::from).context(GONE);
        let query = [vec![("home_id", text("home")?), ("room_id", text("room")?)], change(d, cap, value)?].concat();
        bytes(http.post(format!("{}/api/setroomthermpoint", self.api)).query(&query).bearer_auth(link.get("access"))).await.map(drop)
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_station_and_its_modules() {
        let main = json!({"_id": "70:ee:50:22:a3:00", "type": "NAMain", "module_name": "Indoor", "home_name": "Home", "reachable": true,
            "dashboard_data": {"time_utc": 1555677739, "Temperature": 23.7, "CO2": 967, "Humidity": 41, "Noise": 42, "Pressure": 997.6}});
        let t = station(&main).unwrap();
        assert_eq!((t.name.as_str(), t.kind.as_str()), ("Indoor", "climate_sensor"));
        assert_eq!(Value::Object(t.state), json!({"temperature": 23.7, "humidity": 41, "co2": 967, "noise": 42, "pressure": 997.6}));
        let wind = json!({"_id": "06:00", "type": "NAModule2", "module_name": "Wind Module", "reachable": true, "battery_percent": 58,
            "dashboard_data": {"WindStrength": 18, "WindAngle": 75, "GustStrength": 36, "GustAngle": 75}});
        assert_eq!(Value::Object(station(&wind).unwrap().state), json!({"wind_direction": 75, "wind_speed": 5.0, "wind_gust": 10.0, "battery": 58}));
        assert!(!station(&json!({"_id": "06:01", "type": "NAModule1", "reachable": false})).unwrap().online && station(&json!({})).is_none());
    }

    #[test]
    fn a_room_follows_its_schedule_or_the_owner() {
        let r = json!({"id": "2016185224", "reachable": true, "heating_power_request": 50, "therm_measured_temperature": 19.8,
            "therm_setpoint_temperature": 21, "therm_setpoint_mode": "schedule", "open_windows": false});
        let t = room("5954e7f249c75f97428b7b23", "Kitchen", &r).unwrap();
        assert_eq!(Value::Object(t.state.clone()), json!({"mode": "auto", "target_temperature": 21, "temperature": 19.8, "heating_power": 50}));
        assert!(room("h", "Attic", &json!({"id": 3})).is_none());
        let d: Device =
            serde_json::from_value(json!({"id": "d", "name": "", "kind": "thermostat", "adapter": "netatmo", "state": t.state, "capabilities": []}))
                .unwrap();
        let of = |cap: &str, v: Value| change(&d, cap, &v).unwrap().into_iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
        assert_eq!(of("mode", json!("heat")), "mode=manual&temp=21");
        assert_eq!(of("target_temperature", json!(19.5)), "mode=manual&temp=19.5");
        assert_eq!(of("mode", json!("auto")), "mode=home");
    }

    #[test]
    fn a_home_with_legrand_in_the_walls() {
        let all = json!({"rooms": [{"id": "7", "name": "Hall", "therm_relay": "b:1"}, {"id": "8", "name": "Bath", "therm_relay": "c:1"}],
            "modules": [{"id": "b:1", "type": "BNS"}, {"id": "c:1", "type": "NLC", "name": "Heated rail"}, {"id": "l:1", "type": "NLF", "name": "Lamp"},
                {"id": "p:1", "type": "NLP", "name": "Reading lamp", "appliance_type": "light"}, {"id": "s:1", "type": "NLV", "name": "Blind"}]});
        let now = json!({"rooms": [
                {"id": "7", "reachable": true, "therm_measured_temperature": 20.5, "therm_setpoint_temperature": 21, "therm_setpoint_mode": "home", "humidity": 45},
                {"id": "8", "therm_setpoint_mode": "manual"}],
            "modules": [{"id": "b:1", "type": "BNS"}, {"id": "g:1", "type": "NLG"},
                {"id": "c:1", "type": "NLC", "on": true, "power": 700, "bridge": "g:1", "reachable": true},
                {"id": "l:1", "type": "NLF", "on": true, "brightness": 40, "bridge": "g:1"}, {"id": "p:1", "type": "NLP", "on": false, "power": 0},
                {"id": "s:1", "type": "NLV", "current_position": 0, "target_position": 0, "target_position:step": 100, "bridge": "g:1", "reachable": false},
                {"id": "x:1", "type": "NLXX", "battery_state": "low"}, {"id": "y:1", "type": "NLYY"}]});
        let found = status("h", &now, &all);
        let short: Vec<_> = found.iter().map(|t| (t.name.as_str(), t.kind.as_str(), Value::Object(t.state.clone()))).collect();
        assert_eq!(
            short,
            [
                ("Hall", "thermostat", json!({"mode": "auto", "target_temperature": 21, "temperature": 20.5, "humidity": 45})),
                ("Heated rail", "plug", json!({"on": true, "power": 700.0})),
                ("Lamp", "light", json!({"on": true, "brightness": 40})),
                ("Reading lamp", "light", json!({"on": false, "power": 0.0})),
                ("Blind", "cover", json!({"status": "closed"})),
                ("Legrand", "other", json!({"battery_low": true})),
            ]
        );
        assert!(!found[4].online);
        let of = |i: usize, cap: &str, v: Value| told(&super::super::lifx::tests::added(&found[i]), cap, &v).unwrap()["home"].take();
        assert_eq!(of(2, "brightness", json!(55.4)), json!({"id": "h", "modules": [{"id": "l:1", "bridge": "g:1", "brightness": 55}]}));
        assert_eq!(of(4, "action", json!("stop")), json!({"id": "h", "modules": [{"id": "s:1", "bridge": "g:1", "target_position": -1}]}));
        let warm = json!({"id": "h", "rooms": [{"id": "7", "therm_setpoint_mode": "manual", "therm_setpoint_temperature": 22.5}]});
        assert_eq!(of(0, "target_temperature", json!(22.5)), warm);
        assert!(of(0, "mode", json!("boost"))["rooms"][0]["therm_setpoint_end_time"].as_i64() > Some(now_ms() / 1000 + 1700));
    }

    #[tokio::test]
    async fn from_the_return_address_to_a_warm_room() {
        use crate::adapters::makers::tests::{added, maker, since};
        let (at, asked) = maker(|h, q| match q {
            q if q.contains("grant_type=refresh_token&refresh_token=old") => json!({"error": "invalid_grant"}),
            q if q.starts_with("POST /oauth2/token") => json!({"access_token": "a", "refresh_token": "r", "expires_in": 10800}),
            _ if h["authorization"] != "Bearer a" => json!(403),
            q if q.contains("getstationsdata") => json!({"body": {"devices": [{"_id": "s", "type": "NAMain", "home_name": "Home", "modules": [{"_id": "s1", "type": "NAModule3", "dashboard_data": {"sum_rain_24": 1.5, "sum_rain_1": 1.5, "Rain": 0}}]}]}}),
            q if q.contains("homesdata") => json!({"body": {"homes": [{"id": "h1", "rooms": [{"id": "7", "name": "Hall"}], "modules": [{"id": "m1", "type": "NLV", "name": "Blind"}]}, {"id": "h2", "modules": [{}]}, {"id": "h3"}]}}),
            q if q.contains("home_id=h2") => json!(500),
            q if q.contains("homestatus") => json!({"body": {"home": {"rooms": [{"id": "7", "therm_setpoint_mode": "away"}],
                "modules": [{"id": "m1", "current_position": 30, "target_position": 30, "target_position:step": 1, "type": "NLV"}, {"id": "m2", "type": "NLPC", "power": 45}]}}}),
            q if q.contains("\"on\"") => json!({"status": "ok", "body": {"errors": [{"code": 6}]}}),
            _ => json!({"status": "ok"}),
        })
        .await;
        let (netatmo, http) = (Netatmo { api: at.clone() }, Client::new());
        let mut link = super::super::lifx::tests::link("", &[("client", "me"), ("secret", "s"), ("redirect", "https://domochek.local/agreed")]);
        link.id = "l1".into();
        let Step::Agree { url, .. } = netatmo.connect(&http, &link).await.unwrap() else { panic!() };
        assert!(
            url.starts_with(&format!("{at}/oauth2/authorize?client_id=me&redirect_uri=https%3A%2F%2Fdomochek.local%2Fagreed&scope=read_station+"))
                && url.ends_with("&state=l1&response_type=code")
        );
        link.keys.extend(netatmo.finish(&http, &link, "c0de").await.unwrap().unwrap());
        netatmo.renew(&http, &link).await.unwrap();
        assert!(
            since(&asked)[0].starts_with("POST /oauth2/token client_id=me&client_secret=s&grant_type=authorization_code&code=c0de&redirect_uri=")
        );
        let found = netatmo.list(&http, &link).await.unwrap();
        let short: Vec<_> = found.iter().map(|t| (t.name.as_str(), t.kind.as_str(), Value::Object(t.state.clone()))).collect();
        assert_eq!(
            short,
            [
                ("Home", "climate_sensor", json!({})),
                ("Netatmo", "weather", json!({"rain": 1.5, "rain_rate": 0.0})),
                ("Hall", "thermostat", json!({"mode": "away"})),
                ("Blind", "cover", json!({"status": "open", "position": 30})),
                ("Legrand", "meter", json!({"power": 45.0})),
            ],
            "a home that does not answer hides no other"
        );
        let d: Vec<Device> = found.iter().map(added).collect();
        since(&asked);
        assert_eq!(netatmo.read(&http, &link, &d[2..]).await.unwrap().len(), 3);
        assert_eq!(since(&asked), ["GET /api/homestatus?home_id=h1"], "without a station nobody asks for one");
        assert_eq!(netatmo.read(&http, &link, &d).await.unwrap().len(), 5);
        since(&asked);
        let body = |set: Value| {
            let mut one = json!({"id": "m1"});
            one.as_object_mut().unwrap().extend(set.as_object().cloned().unwrap());
            format!("POST /api/setstate {}", json!({"home": {"id": "h1", "modules": [one]}}))
        };
        for (i, cap, v, sent) in [
            (3, "action", json!("open"), body(json!({"target_position": 100}))),
            (3, "action", json!("close"), body(json!({"target_position": 0}))),
            (3, "position", json!(44.6), body(json!({"target_position": 45}))),
            (2, "target_temperature", json!(21.5), "POST /api/setroomthermpoint?home_id=h1&room_id=7&mode=manual&temp=21.5".into()),
            (2, "mode", json!("boost"), "POST /api/setroomthermpoint?home_id=h1&room_id=7&mode=max".into()),
        ] {
            netatmo.command(&http, &link, &d[i], cap, &v).await.unwrap();
            assert_eq!(since(&asked), [sent]);
        }
        assert!(netatmo.command(&http, &link, &d[3], "on", &json!(true)).await.unwrap_err().to_string().starts_with("The device did not answer"));
        assert!(
            netatmo.command(&http, &link, &d[3], "dance", &json!(true)).await.is_err()
                && netatmo.command(&http, &link, &d[2], "dance", &json!(true)).await.is_err()
        );
        link.keys.insert("refresh".into(), json!("old"));
        assert_eq!(netatmo.renew(&http, &link).await.unwrap_err().to_string(), SIGN_IN);
        link.keys.insert("access".into(), json!("old"));
        assert_eq!(netatmo.list(&http, &link).await.unwrap_err().to_string(), SIGN_IN);
    }
}

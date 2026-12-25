//! Home Connect (Bosch, Siemens, Gaggenau, Neff): https://api-docs.home-connect.com
//! An account may ask 1000 times a day, so changes come from the event stream and questions are rare.
use super::*;

const API: &str = "https://api.home-connect.com";
const ACCEPT: &str = "application/vnd.bsh.sdk.v1+json";

pub struct HomeConnect {
    pub api: String,
}
impl Default for HomeConnect {
    fn default() -> Self {
        Self { api: API.into() }
    }
}

/// `…OperationState.Run` → `Run`
fn last(v: &Value) -> &str {
    v.as_str().unwrap_or_default().rsplit('.').next().unwrap_or_default()
}

fn kind(of: &str) -> &'static str {
    match of {
        "Dishwasher" => "dishwasher",
        "Washer" | "WasherDryer" => "washer",
        "Dryer" => "dryer",
        "Oven" | "Hob" | "Cooktop" => "stove",
        "Microwave" => "microwave",
        "CoffeeMaker" => "coffee_machine",
        "CleaningRobot" => "vacuum",
        "AirConditioner" => "ac",
        _ => "appliance",
    }
}

const FRIDGE: &str = "Refrigeration.FridgeFreezer.Setting.SetpointTemperatureRefrigerator";
const FREEZER: &str = "Refrigeration.FridgeFreezer.Setting.SetpointTemperatureFreezer";

/// One `{key, value}` pair, whether it was asked for or came as an event.
fn read(t: &mut Thing, item: &Value) {
    let (key, v) = (item["key"].as_str().unwrap_or_default(), &item["value"]);
    let bool = Capability::bool;
    let n = Capability::number;
    let there = || json!(last(v) == "Present");
    match key {
        "BSH.Common.Status.OperationState" => {
            let word = match last(v) {
                "Run" | "Aborting" => "running",
                "Pause" | "ActionRequired" => "paused",
                "Finished" => "done",
                "Error" => "error",
                "DelayedStart" => "delayed",
                _ => "idle",
            };
            t.says(Capability::list("status", "enum", &["idle", "delayed", "running", "paused", "done", "error"]), word);
            if word == "idle" || word == "done" {
                t.state.insert("remaining".into(), json!(0));
            }
        }
        "BSH.Common.Status.DoorState" => t.says(bool("contact"), last(v) == "Open"),
        "BSH.Common.Setting.PowerState" => t.says(bool("on").writable(), last(v) == "On"),
        "BSH.Common.Setting.ChildLock" => t.says(Capability { setting: true, ..bool("child_lock").writable() }, v.clone()),
        "BSH.Common.Option.ProgramProgress" => t.says(n("progress", "%"), v.clone()),
        "BSH.Common.Option.RemainingProgramTime" => t.says(n("remaining", "min"), json!(v.as_f64().map(|s| (s / 60.).ceil()))),
        "Cooking.Oven.Status.CurrentCavityTemperature" => t.says(n("oven_temperature", "°C"), v.clone()),
        FRIDGE => t.says(n("target_temperature", "°C").writable().range(2., 8.), v.clone()),
        FREEZER => t.says(Capability { name: Some("Freezer".into()), ..n("freezer_temperature", "°C").writable().range(-24., -16.) }, v.clone()),
        "BSH.Common.Root.SelectedProgram" | "BSH.Common.Root.ActiveProgram" if v.is_string() => {
            t.state.insert("program".into(), json!(last(v)));
        }
        "ConsumerProducts.CoffeeMaker.Event.WaterTankEmpty" => {
            t.says(Capability { name: Some("Water tank is empty".into()), ..bool("water_empty") }, there())
        }
        "ConsumerProducts.CoffeeMaker.Event.BeanContainerEmpty" => {
            t.says(Capability { name: Some("Beans are empty".into()), ..bool("beans_empty") }, there())
        }
        "ConsumerProducts.CoffeeMaker.Event.DripTrayFull" => {
            t.says(Capability { name: Some("Drip tray is full".into()), ..bool("tray_full") }, there())
        }
        "Dishcare.Dishwasher.Event.SaltNearlyEmpty" => t.says(Capability { name: Some("Salt is running out".into()), ..bool("salt_low") }, there()),
        "Dishcare.Dishwasher.Event.RinseAidNearlyEmpty" => {
            t.says(Capability { name: Some("Rinse aid is running out".into()), ..bool("rinse_low") }, there())
        }
        _ => {}
    }
}

impl HomeConnect {
    async fn ask(&self, http: &Client, link: &Link, path: &str) -> Result<Value> {
        json(http.get(format!("{}/api/homeappliances{path}", self.api)).bearer_auth(link.get("access")).header("accept", ACCEPT)).await
    }

    async fn appliance(&self, http: &Client, link: &Link, a: &Value, programs: bool) -> Thing {
        let id = a["haId"].as_str().unwrap_or_default();
        let of = a["type"].as_str().unwrap_or_default();
        let mut t = Thing::new(id, a["name"].as_str().unwrap_or("Home Connect"), kind(of));
        t.model = Some(format!("{} {}", a["brand"].as_str().unwrap_or_default(), a["vib"].as_str().unwrap_or_default()).trim().into());
        t.online = a["connected"] == true;
        t.config.insert("type".into(), json!(of));
        // One that is not connected answers nothing but errors, and those count too.
        if !t.online {
            t.can(Capability::list("status", "enum", &["idle", "delayed", "running", "paused", "done", "error"]));
            return t;
        }
        for (path, list) in [("status", "status"), ("settings", "settings")] {
            if let Ok(v) = self.ask(http, link, &format!("/{id}/{path}")).await {
                v["data"][list].as_array().into_iter().flatten().for_each(|i| read(&mut t, i));
            }
        }
        // The others only say that they are on.
        if !matches!(
            of,
            "AirConditioner"
                | "Oven"
                | "WarmingDrawer"
                | "Dishwasher"
                | "Microwave"
                | "CoffeeMaker"
                | "Hob"
                | "Cooktop"
                | "Hood"
                | "CleaningRobot"
                | "CookProcessor"
        ) {
            t.caps.iter_mut().filter(|c| c.id == "on").for_each(|c| c.writable = false);
        }
        let works = t.caps.iter().any(|c| c.id == "status");
        if programs
            && works
            && let Ok(v) = self.ask(http, link, &format!("/{id}/programs/available")).await
        {
            let list: Vec<&Value> = v["data"]["programs"].as_array().into_iter().flatten().map(|p| &p["key"]).collect();
            if !list.is_empty() {
                let words: Vec<&str> = list.iter().map(|k| last(k)).collect();
                t.can(Capability::list("program", "enum", &words).writable());
                t.can(Capability::list("action", "action", &["start", "pause", "stop"]).writable());
                t.can(Capability::number("progress", "%"));
                t.can(Capability::number("remaining", "min"));
                t.config.insert("programs".into(), list.iter().map(|k| (last(k).to_string(), (*k).clone())).collect());
            }
        }
        if works
            && matches!(t.state["status"].as_str(), Some("running" | "paused" | "delayed"))
            && let Ok(v) = self.ask(http, link, &format!("/{id}/programs/active")).await
        {
            read(&mut t, &json!({"key": "BSH.Common.Root.ActiveProgram", "value": v["data"]["key"]}));
            v["data"]["options"].as_array().into_iter().flatten().for_each(|i| read(&mut t, i));
        }
        t
    }
}

/// Method, path below the appliance, and body.
fn request(d: &Device, cap: &str, value: &Value) -> Result<(reqwest::Method, String, Value)> {
    use reqwest::Method;
    let set = |key: &str, value: Value| (Method::PUT, format!("settings/{key}"), json!({"data": {"key": key, "value": value}}));
    let program = |word: &Value| d.config["programs"].get(word.as_str().unwrap_or_default()).cloned();
    Ok(match (cap, value.as_str().unwrap_or_default()) {
        ("on", _) => {
            // Some can be switched off entirely, the others only go to sleep.
            let off = if matches!(d.config["type"].as_str(), Some("Dishwasher" | "Hood" | "Hob" | "Cooktop")) { "Off" } else { "Standby" };
            set("BSH.Common.Setting.PowerState", json!(format!("BSH.Common.EnumType.PowerState.{}", if value == true { "On" } else { off })))
        }
        ("child_lock", _) => set("BSH.Common.Setting.ChildLock", value.clone()),
        ("target_temperature", _) => set(FRIDGE, value.clone()),
        ("freezer_temperature", _) => set(FREEZER, value.clone()),
        ("program", _) => (Method::PUT, "programs/selected".into(), json!({"data": {"key": program(value).context("Choose a programme.")?}})),
        ("action", "start") if d.state.get("status").is_some_and(|s| s == "paused") => {
            let key = "BSH.Common.Command.ResumeProgram";
            (Method::PUT, format!("commands/{key}"), json!({"data": {"key": key, "value": true}}))
        }
        ("action", "start") => {
            let key = d.state.get("program").and_then(program).context("Choose a programme.")?;
            (Method::PUT, "programs/active".into(), json!({"data": {"key": key}}))
        }
        ("action", "pause") => {
            let key = "BSH.Common.Command.PauseProgram";
            (Method::PUT, format!("commands/{key}"), json!({"data": {"key": key, "value": true}}))
        }
        ("action", "stop") => (Method::DELETE, "programs/active".into(), Value::Null),
        _ => bail!(GONE),
    })
}

#[async_trait]
impl Maker for HomeConnect {
    fn about(&self) -> About {
        let needs = vec![ask("client", "Client ID"), secret("secret", "Client Secret")];
        About { id: "homeconnect", name: "Home Connect", cloud: true, kind: "appliance", needs, mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let form = [("client_id", link.get("client")), ("scope", "IdentifyAppliance Monitor Settings Control")];
        let v = json(http.post(format!("{}/security/oauth/device_authorization", self.api)).form(&form)).await?;
        let text = |k: &str| v[k].as_str().map(String::from);
        let url = text("verification_uri_complete").or(text("verification_uri")).context("Check the Client ID.")?;
        Ok(Step::Agree { url, code: text("user_code"), keys: Map::from_iter([("device".into(), v["device_code"].clone())]) })
    }
    async fn finish(&self, http: &Client, link: &Link, _: &str) -> Result<Option<Map<String, Value>>> {
        let form = [
            ("grant_type", "device_code"),
            ("device_code", link.get("device")),
            ("client_id", link.get("client")),
            ("client_secret", link.get("secret")),
        ];
        granted(http.post(format!("{}/security/oauth/token", self.api)).form(&form)).await
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        let form = [("grant_type", "refresh_token"), ("refresh_token", link.get("refresh")), ("client_secret", link.get("secret"))];
        renewed(http.post(format!("{}/security/oauth/token", self.api)).form(&form)).await
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = self.ask(http, link, "").await?;
        let mut out = vec![];
        for a in all["data"]["homeappliances"].as_array().into_iter().flatten() {
            out.push(self.appliance(http, link, a, true).await);
        }
        Ok(out)
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let all = self.ask(http, link, "").await?;
        let mut out = vec![];
        for a in all["data"]["homeappliances"].as_array().into_iter().flatten() {
            if let Some(d) = devices.iter().find(|d| a["haId"] == d.key.as_str()) {
                // Added while it was switched off: its programmes are not known yet.
                out.push(self.appliance(http, link, a, d.config["programs"].is_null()).await);
            }
        }
        Ok(out)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let (method, path, body) = request(d, cap, value)?;
        let mut r = http
            .request(method, format!("{}/api/homeappliances/{}/{path}", self.api, d.key))
            .bearer_auth(link.get("access"))
            .header("accept", ACCEPT);
        if !body.is_null() {
            r = r.header("content-type", ACCEPT).body(body.to_string());
        }
        match bytes(r).await {
            Err(e) if e.to_string().ends_with(": 409") => bail!("The appliance refused. Allow remote start on it and close its door."),
            r => r.map(drop),
        }
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(6 * 3600)
    }
    async fn listen(&self, http: &Client, link: &Link, tx: Sender<Change>) -> Result<()> {
        let request = http.get(format!("{}/api/homeappliances/events", self.api)).bearer_auth(link.get("access"));
        // A sign of life comes every 55 seconds.
        stream(request, Duration::from_secs(150), &tx, heard).await
    }
}

fn heard(said: Said) -> Vec<Change> {
    match said.event.as_str() {
        "STATUS" | "NOTIFY" | "EVENT" => {
            let data: Value = serde_json::from_str(&said.data).unwrap_or_default();
            let mut t = Thing::new(said.id, "", "other");
            data["items"].as_array().into_iter().flatten().for_each(|i| read(&mut t, i));
            if t.state.is_empty() { vec![] } else { vec![Change::Says { key: t.key, state: t.state }] }
        }
        "CONNECTED" | "DISCONNECTED" => vec![Change::Look],
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use axum::{
        Router,
        extract::Path,
        routing::{get, post},
    };

    #[test]
    fn events_become_readings() {
        let said = |event: &str, data: &str| Said { event: event.into(), id: "BOSCH-1".into(), data: data.into() };
        let of = |event, key: &str, value: Value| match heard(said(event, &json!({"items": [{"key": key, "value": value}]}).to_string())).pop() {
            Some(Change::Says { key, state }) => (key, Value::Object(state)),
            _ => Default::default(),
        };
        assert_eq!(of("NOTIFY", "BSH.Common.Option.RemainingProgramTime", json!(3541)), ("BOSCH-1".into(), json!({"remaining": 60.0})));
        assert_eq!(of("STATUS", "BSH.Common.Status.OperationState", json!("BSH.Common.EnumType.OperationState.Run")).1, json!({"status": "running"}));
        assert_eq!(
            of("EVENT", "ConsumerProducts.CoffeeMaker.Event.DripTrayFull", json!("BSH.Common.EnumType.EventPresentState.Present")).1,
            json!({"tray_full": true})
        );
        assert!(heard(said("KEEP-ALIVE", "")).is_empty() && matches!(heard(said("DISCONNECTED", ""))[..], [Change::Look]));
    }

    /// Answers as in the maker's documentation: sign-in with a code, one washing machine, a start.
    #[tokio::test]
    async fn from_the_code_to_a_running_programme() {
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        let (polls, puts) = (asked.clone(), asked.clone());
        let app = Router::new()
            .route("/security/oauth/device_authorization", post(|| async {
                axum::Json(json!({"device_code": "dev", "user_code": "ABCD-1234", "verification_uri": "https://hc/verify", "verification_uri_complete": "https://hc/verify?user_code=ABCD-1234", "expires_in": 300, "interval": 5}))
            }))
            .route("/security/oauth/token", post(move |body: String| async move {
                polls.lock().unwrap().push(body);
                match polls.lock().unwrap().len() {
                    1 => (axum::http::StatusCode::BAD_REQUEST, axum::Json(json!({"error": "authorization_pending"}))),
                    _ => (axum::http::StatusCode::OK, axum::Json(json!({"access_token": "a", "refresh_token": "r", "expires_in": 86400}))),
                }
            }))
            .route("/api/homeappliances", get(|| async {
                axum::Json(json!({"data": {"homeappliances": [{"name": "Washer", "brand": "SIEMENS", "vib": "HCS03WCH1", "connected": true, "type": "Washer", "enumber": "HCS03WCH1/03", "haId": "SIEMENS-HCS03WCH1-1"}]}}))
            }))
            .route("/api/homeappliances/{id}/{*what}", get(|Path((_, what)): Path<(String, String)>| async move {
                axum::Json(match what.as_str() {
                    "status" => json!({"data": {"status": [{"key": "BSH.Common.Status.OperationState", "value": "BSH.Common.EnumType.OperationState.Ready"}, {"key": "BSH.Common.Status.DoorState", "value": "BSH.Common.EnumType.DoorState.Closed"}]}}),
                    "settings" => json!({"data": {"settings": [{"key": "BSH.Common.Setting.PowerState", "value": "BSH.Common.EnumType.PowerState.On"}]}}),
                    _ => json!({"data": {"programs": [{"key": "LaundryCare.Washer.Program.Cotton"}, {"key": "LaundryCare.Washer.Program.Wool"}]}}),
                })
            }).put(move |Path((_, what)): Path<(String, String)>, body: String| async move {
                puts.lock().unwrap().push(format!("{what} {body}"));
                axum::http::StatusCode::NO_CONTENT
            }));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = format!("http://{}", server.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(server, app).await });

        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let made = Made::new(&hub, Box::new(HomeConnect { api })).unwrap();
        hub.add_adapter(made.clone());
        let answers = Map::from_iter([("client".into(), json!("me")), ("secret".into(), json!("s"))]);
        let step = made.connect(&hub, None, answers).await.unwrap();
        assert_eq!(step["code"], "ABCD-1234");
        let id = step["id"].as_str().unwrap();
        assert_eq!(made.finish(&hub, id, "").await.unwrap()["waiting"], true);
        assert_eq!(made.finish(&hub, id, "").await.unwrap()["found"], 1);
        assert!(asked.lock().unwrap()[0].starts_with("grant_type=device_code&device_code=dev&client_id=me"));

        let mut events = hub.events.subscribe();
        hub.discover("session-1".into(), "homeconnect", None).unwrap();
        while !matches!(events.recv().await.unwrap(), crate::hub::Event::DiscoveryDone { .. }) {}
        let d = hub.add_device("session-1", "SIEMENS-HCS03WCH1-1", None, None, Map::new()).await.unwrap();
        assert_eq!(d.kind, "washer");
        while hub.device(&d.id).unwrap().state.get("status") != Some(&json!("idle")) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        hub.report(&d.id, Map::from_iter([("program".into(), json!("Wool"))]));
        hub.command(&d.id, "action", json!("start")).await.unwrap();
        assert_eq!(asked.lock().unwrap().last().unwrap(), r#"programs/active {"data":{"key":"LaundryCare.Washer.Program.Wool"}}"#);
    }
}

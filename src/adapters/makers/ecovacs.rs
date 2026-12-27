//! Ecovacs open platform, with the owner's service key: https://github.com/ecovacs-ai/ecovacs-mcp
//! It tells no battery, rooms or errors. A robot is known only by the name its owner gave it, so a renamed one is new.
use super::*;

const KEY: &str = "The service key is not valid. Make a new one on the Ecovacs page.";
const REFUSED: &str = "The robot refused. Try again when it is online.";

pub struct Ecovacs {
    /// For the whole world, and for mainland China.
    pub apis: [String; 2],
    /// Links and robots that were added when the name alone was the key. They keep it, or they would be found a second time.
    bare: Mutex<HashSet<(String, String)>>,
}
impl Default for Ecovacs {
    fn default() -> Self {
        Self { apis: ["https://open.ecovacs.com".into(), "https://open.ecovacs.cn".into()], bare: Mutex::default() }
    }
}

/// Every answer is a 200; the number inside tells, and the documentation has two names for it.
fn data(mut v: Value) -> Result<Value> {
    if v["code"].as_i64().or(v["status"].as_i64()) != Some(0) {
        bail!(if v["msg"].as_str().is_some_and(|m| m.starts_with("ak ")) { KEY } else { REFUSED });
    }
    Ok(v["data"].take())
}

/// Documented as objects, seen as plain names.
fn names(list: &Value) -> Vec<&str> {
    list.as_array().into_iter().flatten().filter_map(|r| r.as_str().or(r["nickname"].as_str())).filter(|n| !n.is_empty()).take(50).collect()
}

fn status(s: &Value) -> Option<&'static str> {
    Some(match (s["cleanSt"].as_str()?, s["chargeSt"].as_str().unwrap_or_default()) {
        (_, "g") => "returning",
        (_, "gp") | ("p" | "gopositionpause" | "findpetpause" | "cruisepause" | "buildmappause", _) => "paused",
        ("s" | "goposition" | "findpet" | "cruise" | "buildmap", _) => "cleaning",
        ("h", "sc" | "wc" | "charging") => "charging",
        ("h", _) => "idle",
        _ => return None,
    })
}

/// `cmd` and `act`.
fn order(value: &Value, paused: bool) -> Result<(&'static str, &'static str)> {
    Ok(match value.as_str().unwrap_or_default() {
        "start" if paused => ("Clean", "r"),
        "start" => ("Clean", "s"),
        "pause" => ("Clean", "p"),
        "stop" => ("Clean", "h"),
        "dock" => ("Charge", "go-start"),
        _ => bail!(GONE),
    })
}

fn name(d: &Device) -> &str {
    d.config["name"].as_str().unwrap_or(&d.key)
}

impl Ecovacs {
    async fn names(&self, http: &Client, link: &Link, api: &str) -> Result<Value> {
        data(json(http.get(format!("{api}/robot/deviceList")).query(&[("ak", link.get("key"))])).await?)
    }
    async fn tell(&self, http: &Client, link: &Link, name: &str, (cmd, act): (&str, &str)) -> Result<Value> {
        let body = json!({"nickName": name, "cmd": cmd, "act": act, "ak": link.get("key")});
        let v = data(json(http.post(format!("{}/robot/ctl", link.get("api"))).json(&body)).await?)?;
        let said = v["ctl"]["data"].clone();
        ensure!(said["ret"].is_null() || said["ret"] == "ok", REFUSED);
        Ok(said)
    }
    async fn robot(&self, http: &Client, link: &Link, key: &str, name: &str) -> Result<Thing> {
        let mut t = Thing::new(key, name, "vacuum");
        t.config.insert("name".into(), json!(name));
        let said = match self.tell(http, link, name, ("GetWorkState", "")).await {
            Err(e) if e.to_string() == REFUSED => Value::Null,
            r => r?,
        };
        t.online = said["cleanSt"].is_string();
        t.can(Capability::list("status", "enum", &["cleaning", "paused", "returning", "charging", "idle"]));
        t.state.extend(status(&said).map(|word| ("status".into(), json!(word))));
        t.can(Capability::list("action", "action", &["start", "pause", "stop", "dock"]).writable());
        Ok(t)
    }
}

#[async_trait]
impl Maker for Ecovacs {
    fn about(&self) -> About {
        About { id: "ecovacs", name: "Ecovacs", cloud: true, kind: "vacuum", needs: vec![secret("key", "Service key (AK)")], mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let [world, china] = &self.apis;
        let api = match self.names(http, link, world).await {
            Ok(_) => world,
            // A key works only in the part of the world it was made in.
            Err(e) => self.names(http, link, china).await.map(|_| china).map_err(|_| e)?,
        };
        Ok(Step::Done(Map::from_iter([("api".into(), json!(api))])))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let list = self.names(http, link, link.get("api")).await?;
        let mut out = vec![];
        for name in names(&list) {
            // Two accounts may each have a robot of the same name.
            let known = self.bare.lock().unwrap().contains(&(link.id.clone(), name.into()));
            let key = if known { name.into() } else { format!("{}:{name}", link.id) };
            out.push(self.robot(http, link, &key, name).await?);
        }
        Ok(out)
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let mut out = vec![];
        for d in devices {
            if d.key == name(d) {
                self.bare.lock().unwrap().insert((link.id.clone(), d.key.clone()));
            }
            out.push(self.robot(http, link, &d.key, name(d)).await?);
        }
        Ok(out)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, _: &str, value: &Value) -> Result<()> {
        let paused = d.state.get("status").is_some_and(|s| s == "paused");
        self.tell(http, link, name(d), order(value, paused)?).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_as_the_documentation_and_the_server_write_them() {
        assert_eq!(names(&data(json!({"status": 0, "message": "success", "data": [{"nickname": "Robbie"}]})).unwrap()), ["Robbie"]);
        assert_eq!(names(&data(json!({"code": 0, "msg": "OK", "data": ["Robbie", ""]})).unwrap()), ["Robbie"]);
        assert_eq!(data(json!({"msg": "ak is not available.", "code": -1})).unwrap_err().to_string(), KEY);
        assert_eq!(data(json!("?")).unwrap_err().to_string(), REFUSED);

        let of = |clean: &str, charge: &str| status(&json!({"ret": "ok", "cleanSt": clean, "chargeSt": charge, "stationSt": "i"}));
        assert_eq!(of("h", "charging"), Some("charging"));
        assert_eq!((of("s", "i"), of("p", "i"), of("h", "g"), of("h", "i")), (Some("cleaning"), Some("paused"), Some("returning"), Some("idle")));
        assert_eq!((of("new", "i"), status(&Value::Null)), (None, None));

        assert_eq!(order(&json!("start"), true).unwrap(), ("Clean", "r"));
        assert_eq!(order(&json!("dock"), false).unwrap(), ("Charge", "go-start"));
    }

    #[tokio::test]
    async fn a_key_made_in_china_and_the_robots_behind_it() {
        use crate::adapters::makers::tests::{added, maker, since, state};
        let (world, _) = maker(|_, _| json!({"code": -1, "msg": "ak is not available."})).await;
        let (china, asked) = maker(|_, q| match q {
            "GET /robot/deviceList?ak=k" => json!({"code": 0, "data": [{"nickname": "Robbie"}, "Asleep", "Odd"]}),
            q if q.contains("deviceList") => json!({"code": -1, "msg": "ak is not available."}),
            q if q.contains("Asleep") => json!({"code": 500, "msg": "offline"}),
            q if q.contains("Odd") => json!({"code": 0, "data": "?"}),
            q if q.contains("GetWorkState") => json!({"code": 0, "data": {"ctl": {"data": {"ret": "ok", "cleanSt": "p", "chargeSt": "i"}}}}),
            q if q.contains("\"act\":\"p\"") => json!({"code": 0, "data": {"ctl": {"data": {"ret": "fail"}}}}),
            _ => json!({"code": 0, "data": {"ctl": {"data": {"ret": "ok"}}}}),
        })
        .await;
        let (ecovacs, http) = (Ecovacs { apis: [world.clone(), china.clone()], ..Default::default() }, Client::new());
        let mut link = super::super::lifx::tests::link("", &[("key", "k")]);
        let Step::Done(keys) = ecovacs.connect(&http, &link).await.unwrap() else { panic!() };
        assert_eq!(keys["api"], json!(china));
        link.keys.extend(keys);
        let all = ecovacs.list(&http, &link).await.unwrap();
        let short: Vec<_> = all.iter().map(|t| (t.name.as_str(), t.online, state(t))).collect();
        assert_eq!(short, [("Robbie", true, json!({"status": "paused"})), ("Asleep", false, json!({})), ("Odd", false, json!({}))]);
        let d = added(&all[0]);
        let other = Link { id: "other".into(), ..link.clone() };
        let keys = async |link: &Link| ecovacs.list(&http, link).await.unwrap().into_iter().map(|t| t.key).collect::<Vec<_>>();
        assert_ne!(keys(&other).await[0], d.key, "another account may have a Robbie too");
        // One that is on the hub since its name was its key.
        let old = Device { key: "Robbie".into(), config: json!({}), ..d.clone() };
        assert_eq!(ecovacs.read(&http, &link, std::slice::from_ref(&old)).await.unwrap()[0].key, "Robbie");
        assert_eq!((&keys(&link).await[0], &keys(&other).await[0]), (&"Robbie".to_string(), &"other:Robbie".to_string()));
        assert_eq!(ecovacs.read(&http, &link, std::slice::from_ref(&d)).await.unwrap()[0].state["status"], "paused");
        since(&asked);
        let mut idle = d.clone();
        idle.state.insert("status".into(), json!("idle"));
        for (d, v, cmd, act) in [
            (&d, "start", "Clean", "r"),
            (&old, "stop", "Clean", "h"),
            (&idle, "start", "Clean", "s"),
            (&d, "stop", "Clean", "h"),
            (&d, "dock", "Charge", "go-start"),
        ] {
            ecovacs.command(&http, &link, d, "action", &json!(v)).await.unwrap();
            assert_eq!(since(&asked), [format!(r#"POST /robot/ctl {{"act":"{act}","ak":"k","cmd":"{cmd}","nickName":"Robbie"}}"#)]);
        }
        assert_eq!(ecovacs.command(&http, &link, &d, "action", &json!("pause")).await.unwrap_err().to_string(), REFUSED);
        assert!(ecovacs.command(&http, &link, &d, "action", &json!("dance")).await.is_err());
        link.keys.insert("key".into(), json!("wrong"));
        assert_eq!(ecovacs.connect(&http, &link).await.err().unwrap().to_string(), KEY);
    }
}

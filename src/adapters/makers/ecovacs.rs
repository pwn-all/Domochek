//! Ecovacs open platform, with the owner's service key: https://github.com/ecovacs-ai/ecovacs-mcp
//! It tells no battery, rooms or errors. A robot is known only by the name its owner gave it, so a renamed one is new.
use super::*;

const KEY: &str = "The service key is not valid. Make a new one on the Ecovacs page.";
const REFUSED: &str = "The robot refused. Try again when it is online.";

pub struct Ecovacs {
    /// For the whole world, and for mainland China.
    pub apis: [String; 2],
}
impl Default for Ecovacs {
    fn default() -> Self {
        Self { apis: ["https://open.ecovacs.com".into(), "https://open.ecovacs.cn".into()] }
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

impl Ecovacs {
    async fn names(&self, http: &Client, link: &Link, api: &str) -> Result<Value> {
        data(json(http.get(format!("{api}/robot/deviceList")).query(&[("ak", link.get("key"))])).await?)
    }
    async fn tell(&self, http: &Client, link: &Link, name: &str, (cmd, act): (&str, &str)) -> Result<Value> {
        let body = json!({"nickName": name, "cmd": cmd, "act": act, "ak": link.get("key")});
        let mut v = data(json(http.post(format!("{}/robot/ctl", link.get("api"))).json(&body)).await?)?;
        let said = v["ctl"]["data"].take();
        ensure!(said["ret"].is_null() || said["ret"] == "ok", REFUSED);
        Ok(said)
    }
    async fn robot(&self, http: &Client, link: &Link, name: &str) -> Result<Thing> {
        let mut t = Thing::new(name, name, "vacuum");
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
            out.push(self.robot(http, link, name).await?);
        }
        Ok(out)
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let mut out = vec![];
        for d in devices {
            out.push(self.robot(http, link, &d.key).await?);
        }
        Ok(out)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, _: &str, value: &Value) -> Result<()> {
        let paused = d.state.get("status").is_some_and(|s| s == "paused");
        self.tell(http, link, &d.key, order(value, paused)?).await.map(drop)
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
}

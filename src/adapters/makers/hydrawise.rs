//! Hunter Hydrawise watering controllers through the maker's cloud: "Hydrawise REST API" 1.3 by Hydrawise. That a running
//! zone says "Now" and counts down in `run` comes from the test data of https://github.com/dknowles2/pydrawise (Apache-2.0).
//! A user may ask 30 times in 5 minutes and start or stop three zones in 30 seconds.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub struct Hydrawise {
    api: String,
    many: AtomicU64,
}
impl Default for Hydrawise {
    fn default() -> Self {
        Self { api: "https://app.hydrawise.com/api/v1".into(), many: AtomicU64::new(1) }
    }
}

fn things(controller: &str, status: &Value) -> Vec<Thing> {
    let running = |id: i64| status["running"].as_array().into_iter().flatten().find(|r| r["relay_id"].as_i64() == Some(id));
    let zone = |z: &Value| {
        let id = z["relay_id"].as_i64()?;
        let on = z["timestr"] == "Now" || running(id).is_some();
        let left = running(id).map_or(&z["run"], |r| &r["time_left"]).as_f64();
        let mut t = sprinkler(id.to_string(), z["name"].as_str().unwrap_or("Hydrawise"), Some(on), left, 180.);
        t.model = Some("Hunter Hydrawise".into());
        t.config.extend([("controller".into(), json!(controller)), ("zone".into(), json!(id))]);
        Some(t)
    };
    status["relays"].as_array().into_iter().flatten().take(100).filter_map(zone).collect()
}

fn order(d: &Device, value: &Value) -> Result<Vec<(&'static str, String)>> {
    let zone = ("relay_id", d.config["zone"].as_i64().context(GONE)?.to_string());
    Ok(match value == true {
        true => vec![("action", "run".into()), zone, ("period_id", "999".into()), ("custom", lasting(d).to_string())],
        false => vec![("action", "stop".into()), zone],
    })
}

impl Hydrawise {
    async fn ask(&self, http: &Client, link: &Link, page: &str, rest: &[(&str, String)]) -> Result<Value> {
        let key = [("api_key", link.get("key").to_string())];
        let answer = json(http.get(format!("{}/{page}.php", self.api)).query(&[&key, rest].concat())).await?;
        ensure!(answer["error_message"].is_null(), "Check the API key.");
        ensure!(answer["message_type"] != "error", "The controller refused. Look into the Hydrawise app for the reason.");
        Ok(answer)
    }
    async fn zones(&self, http: &Client, link: &Link, controllers: HashSet<String>) -> Result<Vec<Thing>> {
        let mut out = vec![];
        self.many.store(controllers.len() as u64, Relaxed);
        // shortcut: 25 controllers, which is what the limit allows at once
        for id in controllers.into_iter().take(25) {
            let status = self.ask(http, link, "statusschedule", &[("controller_id", id.clone())]).await?;
            out.extend(things(&id, &status));
        }
        Ok(out)
    }
}

#[async_trait]
impl Maker for Hydrawise {
    fn about(&self) -> About {
        About { id: "hydrawise", name: "Hunter Hydrawise", cloud: true, kind: "sprinkler", needs: vec![secret("key", "API key")], mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = self.ask(http, link, "customerdetails", &[("type", "controllers".into())]).await?;
        let ids = all["controllers"].as_array().into_iter().flatten().filter_map(|c| Some(c["controller_id"].as_i64()?.to_string()));
        self.zones(http, link, ids.collect()).await
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let ids = devices.iter().filter_map(|d| d.config["controller"].as_str().map(String::from));
        self.zones(http, link, ids.collect()).await
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        ensure!(cap == "on", GONE);
        self.ask(http, link, "setzone", &order(d, value)?).await.map(drop)
    }
    /// One question a minute for each controller, five controllers a minute.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(60 * self.many.load(Relaxed).div_ceil(5).clamp(1, 5))
    }
    fn keeps(&self) -> Option<&'static str> {
        Some("duration")
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::added, *};

    #[test]
    fn a_zone_that_waters_counts_down() {
        let mut status = json!({"relays": [
            {"relay_id": 71, "relay": 1, "name": "Hedge", "time": 1, "timestr": "Now", "run": 270},
            {"relay_id": 72, "relay": 2, "name": "Lawn", "time": 4000, "timestr": "Mon", "run": 900},
            {"name": "no number"}]});
        let of = |status: &Value| {
            things("5", status).iter().map(|t| (t.key.clone(), t.state["on"] == true, t.state["remaining"].clone())).collect::<Vec<_>>()
        };
        assert_eq!(of(&status), [("71".into(), true, json!(5.)), ("72".into(), false, json!(0.))]);
        // An older answer lists what runs separately.
        status["running"] = json!([{"relay_id": 72, "time_left": 61}]);
        assert_eq!(of(&status)[1], ("72".into(), true, json!(2.)));
        assert!(of(&json!({"relays": null})).is_empty());

        let lawn = added(&things("5", &status)[1]);
        let text = |v: bool| order(&lawn, &json!(v)).unwrap().iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
        assert_eq!((text(true).as_str(), text(false).as_str()), ("action=run&relay_id=72&period_id=999&custom=600", "action=stop&relay_id=72"));
    }
}

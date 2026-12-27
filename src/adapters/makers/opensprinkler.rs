//! OpenSprinkler, the open watering computer, in the home network. Facts from its API document for firmware 2.2.1 (4):
//! https://opensprinklershop.github.io/2.2.1/221_4_api/
use super::*;
use md5::Md5;

pub struct OpenSprinkler;

/// A bit for each zone, eight in a number, the first zone in the lowest bit.
fn bit(fields: &Value, i: usize) -> bool {
    fields[i / 8].as_u64().unwrap_or(0) >> (i % 8) & 1 == 1
}

fn things(all: &Value, link: &str) -> Vec<Thing> {
    let (now, options, stations) = (&all["settings"], &all["options"], &all["stations"]);
    // Old firmware does not tell its MAC address.
    let key = now["mac"].as_str().filter(|m| !m.is_empty()).unwrap_or(link);
    let master = |i: usize| ["mas", "mas2"].iter().any(|m| options[m].as_u64() == Some(i as u64 + 1));
    let zones = stations["snames"].as_array().into_iter().flatten().take(200).enumerate();
    // A master valve opens together with its zones and never alone.
    let zones = zones.filter(|(i, _)| !bit(&stations["stn_dis"], *i) && !master(*i));
    let zone = |(i, name): (usize, &Value)| {
        let on = bit(&now["sbits"], i);
        let mut t = sprinkler(format!("{key}:{i}"), name.as_str().unwrap_or("OpenSprinkler"), Some(on), now["ps"][i][1].as_f64(), 1080.);
        t.model = Some("OpenSprinkler".into());
        t.config.insert("zone".into(), json!(i));
        t
    };
    zones.map(zone).collect()
}

fn order(d: &Device, value: &Value) -> Result<String> {
    let zone = d.config["zone"].as_u64().context(GONE)?;
    Ok(if value == true { format!("&sid={zone}&en=1&t={}", lasting(d)) } else { format!("&sid={zone}&en=0") })
}

async fn ask_it(http: &Client, link: &Link, command: &str, rest: &str) -> Result<Value> {
    let password = hex::encode(Md5::digest(link.get("password")));
    let answer = json(http.get(link.url("http", &format!("/{command}?pw={password}{rest}"))?)).await?;
    match answer["result"].as_i64() {
        None | Some(1) => Ok(answer),
        Some(2) => bail!("Check the password."),
        Some(48) => bail!("This zone cannot be switched now. It may be waiting for its turn already."),
        Some(code) => bail!("The answer was an error: {code}"),
    }
}

#[async_trait]
impl Maker for OpenSprinkler {
    fn about(&self) -> About {
        let needs = vec![host(), secret("password", "Password")];
        About { id: "opensprinkler", name: "OpenSprinkler", cloud: false, kind: "sprinkler", needs, mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        Ok(things(&ask_it(http, link, "ja", "").await?, &link.id))
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        ensure!(cap == "on", GONE);
        // It refuses to open what is open.
        if *value == true && d.state.get("on") == Some(value) {
            return Ok(());
        }
        ask_it(http, link, "cm", &order(d, value)?).await.map(drop)
    }
    fn keeps(&self) -> Option<&'static str> {
        Some("duration")
    }
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(10)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::added, *};
    use axum::{Json, Router, extract::RawQuery, routing::get};

    fn all() -> Value {
        json!({
            "settings": {"mac": "02:00:00:00:00:01", "sbits": [4, 0], "ps": [[0, 0, 0, 0], [0, 0, 0, 0], [99, 130, 1, 0], [1, 60, 9, 0]]},
            "options": {"fwv": 221, "mas": 1, "mas2": 0},
            "stations": {"snames": ["Pump", "Unused", "Lawn", "Roses"], "stn_dis": [2]},
        })
    }

    #[test]
    fn a_zone_waters_and_the_next_one_waits() {
        let zones = things(&all(), "l");
        let short: Vec<_> = zones.iter().map(|t| (t.key.as_str(), t.name.as_str(), Value::Object(t.state.clone()))).collect();
        let lawn = json!({"on": true, "remaining": 3., "duration": 10});
        let roses = json!({"on": false, "remaining": 0., "duration": 10});
        assert_eq!(short, [("02:00:00:00:00:01:2", "Lawn", lawn), ("02:00:00:00:00:01:3", "Roses", roses)]);
        assert!(things(&json!({"stations": {"snames": 5}}), "l").is_empty());
    }

    #[tokio::test]
    async fn water_for_as_long_as_the_owner_likes() {
        let asked = Arc::new(Mutex::new(vec![]));
        let heard = asked.clone();
        let app = Router::new().route("/ja", get(|| async { Json(json!({"result": 2})) })).route(
            "/cm",
            get(move |RawQuery(q): RawQuery| async move {
                heard.lock().unwrap().push(q.unwrap());
                Json(json!({"result": 1}))
            }),
        );
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let answers = [("host", server.local_addr().unwrap().to_string()), ("password", "opendoor".into())].map(|(k, v)| (k.into(), json!(v)));
        tokio::spawn(async move { axum::serve(server, app).await });
        let (link, http) = (Link { answers: Map::from_iter(answers), ..Default::default() }, Client::new());
        assert_eq!(OpenSprinkler.list(&http, &link).await.unwrap_err().to_string(), "Check the password.");
        let mut roses = added(&things(&all(), "l")[1]);
        roses.state.insert("duration".into(), json!(25));
        for on in [true, false] {
            OpenSprinkler.command(&http, &link, &roses, "on", &json!(on)).await.unwrap();
        }
        let pw = "pw=a6d82bced638de3def1e9bbb4983225c";
        assert_eq!(*asked.lock().unwrap(), [format!("{pw}&sid=3&en=1&t=1500"), format!("{pw}&sid=3&en=0")]);
    }

    #[tokio::test]
    async fn a_zone_that_cannot_be_switched() {
        for (code, says) in [(48, "This zone cannot be switched now."), (17, "The answer was an error: 17")] {
            let (at, _) = super::super::tests::maker(move |_, _| json!({"result": code})).await;
            let link = super::super::lifx::tests::link(at.trim_start_matches("http://"), &[]);
            let roses = added(&things(&all(), "l")[1]);
            assert!(OpenSprinkler.command(&Client::new(), &link, &roses, "on", &json!(true)).await.unwrap_err().to_string().starts_with(says));
            // It refuses to open what is open, so it is not asked.
            OpenSprinkler.command(&Client::new(), &link, &added(&things(&all(), "l")[0]), "on", &json!(true)).await.unwrap();
        }
        assert_eq!(OpenSprinkler.keeps(), Some("duration"));
    }
}

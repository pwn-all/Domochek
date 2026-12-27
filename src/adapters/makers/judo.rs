//! JUDO appliances that shut off the water of a house: “JUDO REST-API”, https://www.judo.eu/produkte-loesungen/judo-smart-home with
//! the list of commands, JUDO_REST_API_JUDO_Kommandos.xlsx. Numbers go over the wire in hex, amounts with the lowest byte first.
//! The same number of a command means something else in another type, so nothing is sent before the type is known.
use super::*;
use tokio::time::{Instant, sleep_until};

pub struct Judo {
    /// At most one command in two seconds, and never two at once.
    pause: Duration,
    last: tokio::sync::Mutex<Option<Instant>>,
}
impl Default for Judo {
    fn default() -> Self {
        Self { pause: Duration::from_secs(2), last: Default::default() }
    }
}

const TYPES: [(u8, &str); 6] = [
    (0x58, "i-soft PRO"),
    (0x4b, "i-soft PRO"),
    (0x4c, "i-soft PRO L"),
    (0x6e, "i-soft PRO XL 70"),
    (0x69, "i-soft PRO XL 140"),
    (ZEWA, "ZEWA i-SAFE"),
];
const ZEWA: u8 = 0x44;

fn number(b: &[u8]) -> f64 {
    b.iter().rev().fold(0., |sum, b| sum * 256. + *b as f64)
}

/// The answers to 69 and 28; an old software refuses the first.
fn thing(serial: &str, of: u8, status: &[u8], litres: &[u8]) -> Thing {
    let name = TYPES.iter().find(|t| t.0 == of).map_or("JUDO", |t| t.1);
    let mut t = Thing::new(serial, format!("JUDO {name}"), "valve");
    let n = Capability::number;
    let on = Capability::bool("on").writable();
    t.can(on.clone());
    match status {
        [a, b, ..] if of == ZEWA => {
            let bit = |n: u8| u16::from_le_bytes([*a, *b]) >> n & 1 == 1;
            t.knows(on, json!(if bit(14) { Some(true) } else { bit(15).then_some(false) }));
            // Too much, too fast, too long, a leak, and a small one, closed or only reported.
            t.says(Capability::bool("leak"), [3, 4, 5, 6, 8, 9].into_iter().any(bit));
        }
        [_, _, guards, why, rest @ ..] if rest.len() >= 8 => {
            // Small leaks (0x20, 0x40) only close it where it was told so (0x10); of a message from another sensor nobody knows.
            let closed = why & 0x1f != 0 || why & 0x60 != 0 && guards & 0x10 != 0;
            t.knows(on, json!((closed || why & 0x80 == 0).then_some(!closed)));
            t.says(Capability::bool("leak"), why & !0x10 != 0);
            t.says(n("flow", "L/min"), (number(&rest[..2]) / 6.).round() / 10.);
            t.says(n("water_temperature", "°C"), number(&rest[6..8]));
        }
        // It counts on, but where its valve is it has not said.
        _ => {
            t.knows(on, Value::Null);
            t.knows(Capability::bool("leak"), Value::Null);
        }
    }
    if litres.len() == 4 {
        t.says(n("water", "m³"), number(litres) / 1000.);
    }
    t
}

impl Judo {
    async fn ask(&self, http: &Client, link: &Link, command: &str) -> Result<Vec<u8>> {
        let request = http.get(link.url("http", &format!("/api/rest/{command}"))?).basic_auth(link.get("user"), Some(link.get("password")));
        let mut last = self.last.lock().await;
        if let Some(at) = *last {
            sleep_until(at + self.pause).await;
        }
        let said = bytes(request).await;
        *last = Some(Instant::now());
        // An order has nothing to answer.
        let said: Value = serde_json::from_slice(&said?).unwrap_or_default();
        Ok(hex::decode(said["data"].as_str().unwrap_or_default()).unwrap_or_default())
    }
}

#[async_trait]
impl Maker for Judo {
    fn about(&self) -> About {
        let user = Need { value: Some("admin".into()), ..ask("user", "User name") };
        About { id: "judo", name: "JUDO", cloud: false, kind: "valve", needs: vec![host(), user, secret("password", "Password")], mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let of = self.ask(http, link, "FF00").await?.first().copied().context("The answer makes no sense. Is this the right address?")?;
        ensure!(TYPES.iter().any(|t| t.0 == of), "This JUDO appliance has no tap that the hub can close.");
        let serial = hex::encode(self.ask(http, link, "0600").await?);
        Ok(Step::Done(Map::from_iter([("type".into(), json!(of.to_string())), ("serial".into(), json!(serial))])))
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let status = lacking(self.ask(http, link, "6900").await)?;
        let litres = lacking(self.ask(http, link, "2800").await)?;
        ensure!(status.len() + litres.len() > 0, SILENT);
        Ok(vec![thing(link.get("serial"), link.get("type").parse().unwrap_or_default(), &status, &litres)])
    }
    async fn command(&self, http: &Client, link: &Link, _: &Device, cap: &str, value: &Value) -> Result<()> {
        ensure!(cap == "on", GONE);
        let of: u8 = link.get("type").parse().ok().context(GONE)?;
        let [close, open] = if of == ZEWA { ["5100", "5200"] } else { ["3C00", "3D00"] };
        self.ask(http, link, if value == true { open } else { close }).await.map(drop)
    }
    fn every(&self, _: usize) -> Duration {
        // In one place the maker asks for no more than two commands a minute, and a reading is two.
        Duration::from_secs(60)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::tests::{added, served},
        *,
    };
    use axum::{
        Json, Router,
        http::{HeaderMap, Uri},
        response::IntoResponse,
    };

    fn state(of: u8, status: &str) -> Value {
        Value::Object(thing("1", of, &hex::decode(status).unwrap(), &[]).state)
    }

    /// The examples of the maker's list, and what it says about the single bits.
    #[test]
    fn what_the_bytes_mean() {
        // The list has this one without its first byte.
        assert_eq!(state(0x4b, "00000700000040000000190000000000"), json!({"on": true, "leak": false, "flow": 0.0, "water_temperature": 25.0}));
        assert_eq!(state(0x69, "000000003804060012001900BA010C00"), json!({"on": true, "leak": false, "flow": 18.0, "water_temperature": 25.0}));
        let why = |guards: u8, why: u8| {
            let s = thing("1", 0x4b, &[0, 0, guards, why, 0, 0, 0, 0, 0, 0, 0, 0], &[]).state;
            (s.get("on").cloned(), s["leak"].clone())
        };
        assert_eq!(why(7, 0x10), (Some(json!(false)), json!(false)));
        assert_eq!(why(7, 0x08), (Some(json!(false)), json!(true)));
        assert_eq!([why(0x07, 0x40), why(0x17, 0x40)], [(Some(json!(true)), json!(true)), (Some(json!(false)), json!(true))]);
        assert_eq!(why(7, 0x80), (Some(Value::Null), json!(true)), "nobody may go on believing that it is shut");
        assert_eq!(state(ZEWA, "04400000"), json!({"on": true, "leak": false}));
        assert_eq!([state(ZEWA, "40800000"), state(ZEWA, "00100000")], [json!({"on": false, "leak": true}), json!({"on": null, "leak": false})]);
        assert_eq!(state(ZEWA, ""), json!({"on": null, "leak": null}), "nor when it says nothing about it");
        assert_eq!(number(&hex::decode("EC221000").unwrap()) / 1000., 1057.516);
    }

    #[tokio::test]
    async fn from_the_address_to_a_closed_tap() {
        let asked = Arc::new(Mutex::new(vec![]));
        let appliance = async |code: &'static str| {
            let asked = asked.clone();
            let app = Router::new().fallback(async move |uri: Uri, head: HeaderMap| {
                if head["authorization"] != "Basic YWRtaW46Q29ubmVjdGl2aXR5" {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                asked.lock().unwrap().push(uri.path().to_string());
                let data = match uri.path().trim_start_matches("/api/rest/") {
                    "FF00" => code,
                    "0600" => "10D36F28",
                    "6900" => "04400000",
                    "2800" => "EC221000",
                    _ => return StatusCode::OK.into_response(),
                };
                Json(json!({"data": data})).into_response()
            });
            served(app).await.replace("http://", "")
        };
        let (judo, http) = (Judo { pause: Duration::from_millis(1), ..Default::default() }, Client::new());
        let link = |host: &str, password: &str| Link {
            answers: Map::from_iter([("host", host), ("user", "admin"), ("password", password)].map(|(k, v)| (k.into(), json!(v)))),
            ..Default::default()
        };
        // A softener, where 51 is the hardness it was set to.
        let softener = judo.connect(&http, &link(&appliance("33").await, "Connectivity")).await;
        assert!(softener.err().unwrap().to_string().contains("no tap"));
        assert_eq!(asked.lock().unwrap().split_off(0), ["/api/rest/FF00"]);
        let zewa = appliance("44").await;
        assert_eq!(judo.connect(&http, &link(&zewa, "wrong")).await.err().unwrap().to_string(), SIGN_IN);
        let mut link = link(&zewa, "Connectivity");
        let Step::Done(keys) = judo.connect(&http, &link).await.unwrap() else { panic!() };
        link.keys = keys;
        let t = judo.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((t.key.as_str(), t.name.as_str(), t.kind.as_str()), ("10d36f28", "JUDO ZEWA i-SAFE", "valve"));
        assert_eq!(Value::Object(t.state.clone()), json!({"on": true, "leak": false, "water": 1057.516}));
        judo.command(&http, &link, &added(&t), "on", &json!(false)).await.unwrap();
        assert_eq!(asked.lock().unwrap().last().unwrap(), "/api/rest/5100");
        // The same order for another type is another number.
        link.keys.insert("type".into(), json!("75"));
        judo.command(&http, &link, &added(&t), "on", &json!(true)).await.unwrap();
        assert_eq!(asked.lock().unwrap().last().unwrap(), "/api/rest/3D00");
    }
}

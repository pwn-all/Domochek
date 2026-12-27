//! Ambient Weather stations through the maker's cloud, with the owner's two keys: https://github.com/ambient-weather/api-docs
//! The news come over Socket.IO at most once a minute, no sooner than a question a minute brings them.
use super::*;

pub struct Ambient {
    api: String,
}
impl Default for Ambient {
    fn default() -> Self {
        Self { api: "https://rt.ambientweather.net/v1".into() }
    }
}

fn tenth(v: &Value, by: f64) -> Value {
    json!(v.as_f64().map(|v| (v * by * 10.).round() / 10.))
}

/// The station, the room, and every sensor with a channel of its own.
fn things(d: &Value, now: i64) -> Vec<Thing> {
    let Some(mac) = d["macAddress"].as_str().filter(|m| !m.is_empty()) else { return vec![] };
    let last = &d["lastData"];
    // A station that lost its Wi-Fi keeps its last readings in the cloud.
    let online = last["dateutc"].as_i64().is_some_and(|at| now - at < 3_600_000);
    let n = Capability::number;
    let raw = |field: String| json!(last[field].as_f64());
    let warmth = |field: String| json!(celsius(&last[field], "F"));
    let pm10 = || Capability { name: Some("PM10".into()), ..n("pm10", "µg/m³") };
    // Not every sensor has a battery that the station watches; 0 is a low one.
    let low = |field: String| {
        let cap = Capability { name: Some("Battery is low".into()), ..Capability::bool("battery_low") };
        (cap, json!(last[field].as_i64().map(|v| v == 0)))
    };

    let mut out = vec![];
    let mut add = |key: String, name: String, kind: &str, list: Vec<(Capability, Value)>, battery: Option<String>| {
        let mut t = Thing::new(format!("{mac}{key}"), name, kind);
        t.online = online;
        list.into_iter().for_each(|(cap, value)| t.knows(cap, value));
        if !t.silent() {
            if let Some((cap, value)) = battery.map(low) {
                t.says(cap, value);
            }
            out.push(t);
        }
    };
    add(
        "".into(),
        // Whatever else is in `info` tells where the owner lives.
        d["info"]["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Weather station").into(),
        "weather",
        vec![
            (n("temperature", "°C"), warmth("tempf".into())),
            (n("humidity", "%"), raw("humidity".into())),
            (n("pressure", "hPa"), tenth(&last["baromrelin"], 33.8639)),
            (n("wind_speed", "m/s"), tenth(&last["windspeedmph"], 0.44704)),
            (n("wind_gust", "m/s"), tenth(&last["windgustmph"], 0.44704)),
            (n("wind_direction", "°"), raw("winddir".into())),
            (n("rain", "mm"), tenth(&last["dailyrainin"], 25.4)),
            (n("rain_rate", "mm/h"), tenth(&last["hourlyrainin"], 25.4)),
            (n("uv_index", ""), raw("uv".into())),
            (n("pm25", "µg/m³"), raw("pm25".into())),
            (n("co2", "ppm"), raw("co2".into())),
        ],
        Some("battout".into()),
    );
    add(
        ":in".into(),
        "Weather station, indoors".into(),
        "climate_sensor",
        vec![
            (n("temperature", "°C"), warmth("tempinf".into())),
            (n("humidity", "%"), raw("humidityin".into())),
            (n("pm25", "µg/m³"), raw("pm25_in".into())),
        ],
        Some("battin".into()),
    );
    add(
        ":aqin".into(),
        "Air quality monitor".into(),
        "climate_sensor",
        vec![
            (n("temperature", "°C"), warmth("pm_in_temp_aqin".into())),
            (n("humidity", "%"), raw("pm_in_humidity_aqin".into())),
            (n("co2", "ppm"), raw("co2_in_aqin".into())),
            (n("pm25", "µg/m³"), raw("pm25_in_aqin".into())),
            (pm10(), raw("pm10_in_aqin".into())),
        ],
        None,
    );
    for i in 1..=10 {
        let list = vec![(n("temperature", "°C"), warmth(format!("temp{i}f"))), (n("humidity", "%"), raw(format!("humidity{i}")))];
        add(format!(":ch{i}"), format!("Sensor {i}"), "climate_sensor", list, Some(format!("batt{i}")));
        let list = vec![(n("soil_moisture", "%"), raw(format!("soilhum{i}"))), (n("temperature", "°C"), warmth(format!("soiltemp{i}f")))];
        add(format!(":soil{i}"), format!("Soil sensor {i}"), "planter", list, None);
        // 2: the sensor is not heard.
        let leak = last[format!("leak{i}")].as_i64().filter(|v| (0..2).contains(v));
        add(format!(":leak{i}"), format!("Leak sensor {i}"), "leak", vec![(Capability::bool("leak"), json!(leak.map(|v| v == 1)))], None);
    }
    out
}

#[async_trait]
impl Maker for Ambient {
    fn about(&self) -> About {
        let needs = vec![secret("key", "API key"), secret("app", "Application key")];
        About { id: "ambient", name: "Ambient Weather", cloud: true, kind: "weather", needs, mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let keys = [("apiKey", link.get("key")), ("applicationKey", link.get("app"))];
        let all = json(http.get(format!("{}/devices", self.api)).query(&keys)).await.map_err(|e| match e.to_string().as_str() {
            SIGN_IN => anyhow::anyhow!("Ambient Weather does not accept these keys. Compare both with your account page."),
            _ => e,
        })?;
        let all = all.as_array().context("The answer makes no sense. Is this the right address?")?;
        Ok(all.iter().take(50).flat_map(|d| things(d, now_ms())).collect())
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::added, *};

    #[test]
    fn a_station_and_its_sensors() {
        let d = json!({"macAddress": "02:00:00:00:00:01", "info": {"name": "Garden", "location": "secret"}, "lastData": {
            "dateutc": 10_000_000, "tempf": 50, "humidity": 60, "baromrelin": 30, "windspeedmph": 10, "windgustmph": 20.1, "winddir": 90, "dailyrainin": 0.1,
            "hourlyrainin": 0, "uv": 3, "battout": 0, "tempinf": 68, "humidityin": 41, "temp2f": 41, "batt2": 1, "soilhum1": 33, "soiltemp1f": 50, "leak1": 1, "leak2": 2, "pm25": "?"}});
        let all = things(&d, 10_060_000);
        let known = |t: &Thing| Value::Object(t.state.clone().into_iter().filter(|(_, v)| !v.is_null()).collect());
        let said: Vec<_> = all.iter().map(|t| (t.key.as_str(), t.kind.as_str(), known(t))).collect();
        let station = json!({"temperature": 10.0, "humidity": 60.0, "pressure": 1015.9, "wind_speed": 4.5, "wind_gust": 9.0, "wind_direction": 90.0,
            "rain": 2.5, "rain_rate": 0.0, "uv_index": 3.0, "battery_low": true});
        assert_eq!(
            said,
            [
                ("02:00:00:00:00:01", "weather", station),
                ("02:00:00:00:00:01:in", "climate_sensor", json!({"temperature": 20.0, "humidity": 41.0})),
                ("02:00:00:00:00:01:soil1", "planter", json!({"soil_moisture": 33.0, "temperature": 10.0})),
                ("02:00:00:00:00:01:leak1", "leak", json!({"leak": true})),
                ("02:00:00:00:00:01:ch2", "climate_sensor", json!({"temperature": 5.0, "battery_low": false})),
            ]
        );
        assert!(all[0].online && all[0].name == "Garden" && !serde_json::to_string(&added(&all[0])).unwrap().contains("secret"));
        // The part in the garden has gone, and the one in the house goes on.
        let left = things(&json!({"macAddress": "M", "lastData": {"dateutc": 1, "baromrelin": 30}}), 2);
        assert_eq!((left.len(), &left[0].state["temperature"], &left[0].state["pressure"]), (1, &Value::Null, &json!(1015.9)));
        assert!(!things(&d, 20_000_000)[0].online && things(&json!({"lastData": 1}), 0).is_empty());
    }

    #[tokio::test]
    async fn an_account_and_keys_that_are_wrong() {
        use super::super::tests::maker;
        let (at, _) = maker(|_, q| match q {
            "GET /devices?apiKey=k&applicationKey=a" => json!([{"macAddress": "M", "lastData": {"dateutc": 1, "tempf": 50}}, 7]),
            "GET /devices?apiKey=busy&applicationKey=a" => json!(429),
            _ => json!(401),
        })
        .await;
        let (ambient, http) = (Ambient { api: at }, Client::new());
        let link = |key: &str| super::super::lifx::tests::link("", &[("key", key), ("app", "a")]);
        let all = ambient.list(&http, &link("k")).await.unwrap();
        assert_eq!((all.len(), all[0].key.as_str(), all[0].online), (1, "M", false));
        assert!(ambient.command(&http, &link("k"), &added(&all[0]), "rain", &json!(1)).await.is_err());
        assert!(ambient.list(&http, &link("x")).await.unwrap_err().to_string().starts_with("Ambient Weather does not accept these keys."));
        assert_eq!(ambient.list(&http, &link("busy")).await.unwrap_err().to_string(), BUSY);
    }
}

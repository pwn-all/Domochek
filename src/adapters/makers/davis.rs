//! Davis WeatherLink Live, the box that hears the sensors of a Vantage station, in the home network:
//! https://weatherlink.github.io/weatherlink-live-local-api/
use super::*;

pub struct Davis;

const STRANGE: &str = "The answer makes no sense. Is this the right address?";

fn tenth(v: Option<f64>, by: f64) -> Value {
    json!(v.map(|v| (v * by * 10.).round() / 10.))
}

/// Every transmitter is a station or a set of soil sensors; the box itself measures the room and the pressure.
fn things(data: &Value) -> Result<Vec<Thing>> {
    let did = data["did"].as_str().filter(|did| !did.is_empty()).context(STRANGE)?;
    let all: Vec<&Value> = data["conditions"].as_array().into_iter().flatten().take(64).collect();
    let of = |kind: i64| all.iter().filter(move |c| c["data_structure_type"] == kind);
    let n = Capability::number;
    let mut out = vec![];
    let mut add = |key: String, name: String, kind: &str, from: &Value, list: Vec<(Capability, Value)>| {
        let mut t = Thing::new(format!("{did}{key}"), name, kind);
        t.model = Some("WeatherLink Live".into());
        // 2: the transmitter has not been heard for long.
        t.online = from["rx_state"] != 2;
        list.into_iter().for_each(|(cap, value)| t.knows(cap, value));
        if !t.silent() || !t.online {
            let low = Capability { name: Some("Battery is low".into()), ..Capability::bool("battery_low") };
            t.says(low, json!(from["trans_battery_flag"].as_i64().map(|v| v != 0)));
            out.push(t);
        }
    };
    let several = of(1).count() > 1;
    for c in of(1) {
        let Some(tx) = c["txid"].as_i64() else { continue };
        // What one tip of the bucket stands for, in millimetres.
        let tip = match c["rain_size"].as_i64() {
            Some(1) => Some(0.254),
            Some(2) => Some(0.2),
            Some(3) => Some(0.1),
            Some(4) => Some(0.0254),
            _ => None,
        };
        let wind = |field: &str| tenth(c[field].as_f64(), 0.44704);
        let rain = |field: &str| tenth(c[field].as_f64().zip(tip).map(|(tips, mm)| tips * mm), 1.);
        let name = if several { format!("Weather station {tx}") } else { "Weather station".into() };
        let list = vec![
            (n("temperature", "°C"), json!(celsius(&c["temp"], "F"))),
            (n("humidity", "%"), json!(c["hum"].as_f64())),
            (n("wind_speed", "m/s"), wind("wind_speed_last")),
            (n("wind_gust", "m/s"), wind("wind_speed_hi_last_10_min")),
            (n("wind_direction", "°"), json!(c["wind_dir_last"].as_f64())),
            (n("rain", "mm"), rain("rainfall_daily")),
            (n("rain_rate", "mm/h"), rain("rain_rate_last")),
            (n("uv_index", ""), json!(c["uv_index"].as_f64())),
        ];
        add(format!(":{tx}"), name, "weather", c, list);
    }
    if let Some(c) = of(4).next() {
        let list = vec![(n("temperature", "°C"), json!(celsius(&c["temp_in"], "F"))), (n("humidity", "%"), json!(c["hum_in"].as_f64()))];
        add(":in".into(), "Weather station, indoors".into(), "climate_sensor", c, list);
    }
    for c in of(2) {
        let Some(tx) = c["txid"].as_i64() else { continue };
        for i in 1..=4 {
            let dry = Capability { name: Some("Soil dryness".into()), ..n("soil_tension", "cb") };
            let list =
                vec![(dry, json!(c[format!("moist_soil_{i}")].as_f64())), (n("temperature", "°C"), json!(celsius(&c[format!("temp_{i}")], "F")))];
            add(format!(":{tx}:soil{i}"), format!("Soil sensor {i}"), "planter", c, list);
        }
    }
    // The barometer is in the box, but its reading belongs to the weather, where there is a station.
    if let Some(t) = out.first_mut().filter(|t| t.kind != "planter") {
        t.says(n("pressure", "hPa"), tenth(of(3).find_map(|c| c["bar_sea_level"].as_f64()), 33.8639));
    }
    Ok(out)
}

#[async_trait]
impl Maker for Davis {
    fn about(&self) -> About {
        let mdns = Some("_weatherlinklive._tcp.local.");
        About { id: "davis", name: "Davis WeatherLink Live", cloud: false, kind: "weather", needs: vec![host()], mdns }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        things(&json(http.get(link.url("http", "/v1/current_conditions")?)).await?["data"])
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
    /// It wants ten seconds between questions.
    fn every(&self, _: usize) -> Duration {
        Duration::from_secs(30)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_station_the_room_and_the_soil() {
        let data = json!({"did": "001D0A000001", "ts": 1, "conditions": [
            {"data_structure_type": 1, "txid": 1, "temp": 50.0, "hum": 60.5, "wind_speed_last": 10.0, "wind_dir_last": 270, "wind_speed_hi_last_10_min": 20,
             "rain_size": 2, "rain_rate_last": 5, "rainfall_daily": 12, "uv_index": null, "rx_state": 0, "trans_battery_flag": 1},
            {"data_structure_type": 2, "txid": 3, "temp_1": 41.0, "moist_soil_1": 25, "moist_soil_2": null, "rx_state": 0},
            {"data_structure_type": 4, "temp_in": 68.0, "hum_in": 41.1},
            {"data_structure_type": 3, "bar_sea_level": 30.0},
            {"data_structure_type": 99}
        ]});
        let all = things(&data).unwrap();
        let said: Vec<_> = all.iter().map(|t| (t.key.as_str(), t.name.as_str(), Value::Object(t.state.clone()))).collect();
        let station = json!({"temperature": 10.0, "humidity": 60.5, "wind_speed": 4.5, "wind_gust": 8.9, "wind_direction": 270.0, "rain": 2.4,
            "rain_rate": 1.0, "uv_index": null, "battery_low": true, "pressure": 1015.9});
        assert_eq!(
            said,
            [
                ("001D0A000001:1", "Weather station", station),
                ("001D0A000001:in", "Weather station, indoors", json!({"temperature": 20.0, "humidity": 41.1})),
                ("001D0A000001:3:soil1", "Soil sensor 1", json!({"soil_tension": 25.0, "temperature": 5.0})),
            ]
        );
        assert!(things(&json!({"error": {"code": 409}})).is_err());
    }

    #[tokio::test]
    async fn every_bucket_and_two_stations() {
        use super::super::tests::{added, maker, state};
        let station = |tx: i64, size: i64| json!({"data_structure_type": 1, "txid": tx, "rain_size": size, "rainfall_daily": 10, "rx_state": 0});
        let all: Vec<Value> = (1..=5).map(|n| station(n, n)).collect();
        let (at, _) = maker(move |_, _| json!({"data": {"did": "D", "conditions": all}})).await;
        let link = super::super::lifx::tests::link(at.trim_start_matches("http://"), &[]);
        let all = Davis.list(&Client::new(), &link).await.unwrap();
        let rain: Vec<_> = all.iter().map(|t| state(t)["rain"].clone()).collect();
        assert_eq!(rain, [json!(2.5), json!(2.0), json!(1.0), json!(0.3)], "a bucket of an unknown size says nothing");
        assert_eq!((all[1].name.as_str(), all[1].key.as_str()), ("Weather station 2", "D:2"));
        assert!(Davis.command(&Client::new(), &link, &added(&all[0]), "rain", &json!(1)).await.is_err());
    }
}

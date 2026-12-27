//! Forecast and the last 14 days for the home's location, from Open-Meteo. Used only when the owner turns it on.

use crate::hub::{Hub, steady_ms};
use anyhow::{Result, anyhow, bail};
use serde_json::Value;
use tokio::sync::Mutex;

const GONE: &str = "the weather service cannot be reached";
static CACHE: Mutex<Option<(i64, String, Value)>> = Mutex::const_new(None);

/// Null when forecasts are off. A stale answer is better than none while the internet is down.
pub async fn forecast(hub: &Hub) -> Result<Value> {
    forecast_from(hub, "https://api.open-meteo.com").await
}
async fn forecast_from(hub: &Hub, service: &str) -> Result<Value> {
    let s = hub.settings();
    let (true, Some(place)) = (s.forecast, &s.location) else { return Ok(Value::Null) };
    // Two decimals are about a kilometre: enough for weather, and the exact address stays at home.
    let query = format!("latitude={:.2}&longitude={:.2}", place.lat, place.lon);
    let mut cache = CACHE.lock().await;
    if let Some((t, q, v)) = &*cache
        && *q == query
        && steady_ms() - t < 30 * 60_000
    {
        return brought_up(v.clone(), crate::hub::now_ms() / 1000).ok_or(anyhow!(GONE));
    }
    let url = format!(
        "{service}/v1/forecast?{query}&timezone=auto&timeformat=unixtime&wind_speed_unit=ms&past_days=14&forecast_days=7\
         &current=temperature_2m,relative_humidity_2m,weather_code,wind_speed_10m,wind_direction_10m,is_day\
         &hourly=temperature_2m,relative_humidity_2m,precipitation,wind_speed_10m,uv_index,surface_pressure,weather_code,wind_direction_10m,is_day\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_sum,sunrise,sunset,shortwave_radiation_sum"
    );
    // Sooner than those who ask give up: what is remembered still has to reach them.
    let ask = hub.http.get(url).timeout(std::time::Duration::from_secs(6));
    let fetch = async { anyhow::Ok(ask.send().await?.error_for_status()?.json::<Value>().await?) };
    match (fetch.await, &*cache) {
        (Ok(v), _) => {
            *cache = Some((steady_ms(), query, v.clone()));
            Ok(v)
        }
        // Without the cause: it has the address with the place of the home in it.
        (Err(_), Some((_, q, v))) if *q == query => {
            let v = v.clone();
            // Those who wait for their turn need not find out for themselves: it is tried again in a minute.
            *cache = Some((steady_ms() - 29 * 60_000, query, v.clone()));
            brought_up(v, crate::hub::now_ms() / 1000).ok_or(anyhow!(GONE))
        }
        (Err(_), _) => {
            *cache = Some((steady_ms() - 29 * 60_000, query, Value::Null));
            bail!(GONE)
        }
    }
}

/// What was measured in the morning is not how it is now, but what was then foretold for this hour is close.
fn brought_up(mut sky: Value, now: i64) -> Option<Value> {
    if sky.is_null() {
        return None;
    }
    if sky["current"]["time"].as_i64().is_none_or(|t| now - t < 3600) {
        return Some(sky);
    }
    let hour = sky["hourly"]["time"].as_array()?.iter().position(|t| t.as_i64().is_some_and(|t| (0..3600).contains(&(now - t))))?;
    let hourly = std::mem::take(&mut sky["hourly"]);
    for (key, v) in sky["current"].as_object_mut()? {
        if let Some(then) = hourly[key].get(hour).filter(|v| !v.is_null()) {
            *v = then.clone();
        }
    }
    sky["hourly"] = hourly;
    Some(sky)
}

/// Finds a town by name. Runs only when the owner presses "Find".
pub async fn geocode(hub: &Hub, query: &str) -> Result<Value> {
    geocode_from(hub, "https://geocoding-api.open-meteo.com", query).await
}
async fn geocode_from(hub: &Hub, service: &str, query: &str) -> Result<Value> {
    let lang = hub.settings().lang.clone();
    let url = reqwest::Url::parse_with_params(&format!("{service}/v1/search"), [("name", query), ("count", "6"), ("language", &lang)])?;
    let res = async { anyhow::Ok(hub.http.get(url).send().await?.error_for_status()?.json::<Value>().await?) };
    res.await.map_err(|_| anyhow!(GONE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        db::Db,
        settings::{Location, Settings},
    };
    use axum::{Json, Router, http::StatusCode, http::Uri};
    use serde_json::json;
    use std::sync::{Arc, Mutex as Now};

    #[test]
    fn without_the_internet_now_is_what_was_foretold_for_now() {
        let sky = json!({
            "current": { "time": 7_200, "interval": 900, "temperature_2m": 5.0, "weather_code": 71 },
            "hourly": { "time": [7_200, 10_800, 14_400], "temperature_2m": [5.0, 7.5, 9.0], "weather_code": [71, 3, null] },
        });
        assert_eq!(brought_up(sky.clone(), 9_000), Some(sky.clone()));
        let later = |now: i64| brought_up(sky.clone(), now).map(|s| (s["current"]["temperature_2m"].clone(), s["current"]["weather_code"].clone()));
        assert_eq!(later(11_000), Some((json!(7.5), json!(3))));
        assert_eq!(later(14_400), Some((json!(9.0), json!(71))));
        assert_eq!(later(90_000), None, "it says nothing about that day");
    }

    #[tokio::test]
    async fn the_forecast_is_asked_for_seldom_and_never_with_the_exact_place() {
        let asked: Arc<Now<Vec<String>>> = Default::default();
        let log = asked.clone();
        let answer = move |uri: Uri| async move {
            let mut all = log.lock().unwrap();
            all.push(uri.to_string());
            // After the first forecast and the first search the internet is down.
            if all.len() < 3 { Ok(Json(json!({ "said": all.len() }))) } else { Err(StatusCode::BAD_GATEWAY) }
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let service = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, Router::new().fallback(answer)).await });
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let live_at = |lat: f64, forecast: bool| {
            let location = Some(Location { lat, lon: 13.39998, name: "Home".into() });
            hub.save_settings(Settings { location, forecast, lang: "ru".into(), ..Default::default() }).unwrap();
        };
        live_at(52.52512, false);
        assert_eq!(forecast_from(&hub, &service).await.unwrap(), Value::Null, "nobody has allowed it");
        live_at(52.52512, true);
        for _ in 0..2 {
            assert_eq!(forecast_from(&hub, &service).await.unwrap()["said"], 1);
        }
        assert_eq!(geocode_from(&hub, &service, "Bad Homburg").await.unwrap()["said"], 2);
        let requests = asked.lock().unwrap().clone();
        assert!(requests[0].starts_with("/v1/forecast?latitude=52.53&longitude=13.40&"), "{requests:?}");
        assert_eq!(requests[1..], ["/v1/search?name=Bad+Homburg&count=6&language=ru"], "the second forecast was still fresh");

        // Half an hour later, by a clock that nobody can set.
        let mut held = CACHE.lock().await;
        let got = &mut held.as_mut().unwrap().0;
        assert!(*got <= steady_ms());
        *got -= 31 * 60_000;
        drop(held);
        assert_eq!(forecast_from(&hub, &service).await.unwrap()["said"], 1, "an old answer is better than none");
        assert_eq!(forecast_from(&hub, &service).await.unwrap()["said"], 1);
        assert_eq!(asked.lock().unwrap().len(), 3, "the next one does not try at once again");
        live_at(48.1, true);
        let whole = |e: anyhow::Error| format!("{e:#}");
        assert_eq!(whole(forecast_from(&hub, &service).await.unwrap_err()), GONE, "but not the one of another place");
        let tried = asked.lock().unwrap().len();
        assert_eq!(whole(forecast_from(&hub, &service).await.unwrap_err()), GONE);
        assert_eq!(asked.lock().unwrap().len(), tried, "nor does the next one try that at once again");
        assert_eq!(whole(geocode_from(&hub, &service, "Rome").await.unwrap_err()), GONE);
    }
}

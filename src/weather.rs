//! Forecast and the last 14 days for the home's location, from Open-Meteo. Used only when the owner turns it on.

use crate::hub::{Hub, now_ms};
use anyhow::{Context, Result};
use serde_json::Value;
use tokio::sync::Mutex;

static CACHE: Mutex<Option<(i64, String, Value)>> = Mutex::const_new(None);

/// Null when forecasts are off. A stale answer is better than none while the internet is down.
pub async fn forecast(hub: &Hub) -> Result<Value> {
    let s = hub.settings();
    let (true, Some(place)) = (s.forecast, &s.location) else { return Ok(Value::Null) };
    // Two decimals are about a kilometre: enough for weather, and the exact address stays at home.
    let query = format!("latitude={:.2}&longitude={:.2}", place.lat, place.lon);
    let mut cache = CACHE.lock().await;
    if let Some((t, q, v)) = &*cache
        && *q == query
        && now_ms() - t < 30 * 60_000
    {
        return Ok(v.clone());
    }
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?{query}&timezone=auto&timeformat=unixtime&wind_speed_unit=ms&past_days=14&forecast_days=7\
         &current=temperature_2m,relative_humidity_2m,weather_code,wind_speed_10m,wind_direction_10m,is_day\
         &hourly=temperature_2m,relative_humidity_2m,precipitation,wind_speed_10m,uv_index,surface_pressure\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_sum,sunrise,sunset,shortwave_radiation_sum"
    );
    let fetch = async { anyhow::Ok(hub.http.get(url).send().await?.error_for_status()?.json::<Value>().await?) };
    match (fetch.await, &*cache) {
        (Ok(v), _) => {
            *cache = Some((now_ms(), query, v.clone()));
            Ok(v)
        }
        (Err(_), Some((_, q, v))) if *q == query => Ok(v.clone()),
        (Err(e), _) => Err(e).context("the weather service cannot be reached"),
    }
}

/// Finds a town by name. Runs only when the owner presses "Find".
pub async fn geocode(hub: &Hub, query: &str) -> Result<Value> {
    let lang = hub.settings().lang.clone();
    let url =
        reqwest::Url::parse_with_params("https://geocoding-api.open-meteo.com/v1/search", [("name", query), ("count", "6"), ("language", &lang)])?;
    let res = async { anyhow::Ok(hub.http.get(url).send().await?.error_for_status()?.json::<Value>().await?) };
    res.await.context("the weather service cannot be reached")
}

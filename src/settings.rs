use chrono::{DateTime, Datelike, Local, NaiveTime};
use serde::{Deserialize, Serialize};

/// Sent to the browser instead of a stored secret; sent back unchanged it means "keep the old one".
pub const MASK: &str = "••••••••";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub lang: String,
    pub currency: String,
    pub tariff: Tariff,
    pub location: Option<Location>,
    /// Ask Open-Meteo for the forecast. Off until the owner allows it: it sends the location out.
    pub forecast: bool,
    /// Ask GitHub once a day for a newer version. Off until the owner allows it.
    pub updates: bool,
    pub mqtt: Option<Mqtt>,
    pub homeassistant: Option<HomeAssistant>,
    pub go2rtc_url: String,
    pub history_days: u32,
    pub presence: Presence,
    pub faces: crate::faces::FaceSettings,
    /// The plain address only leads to the one with HTTPS.
    pub https_only: bool,
    /// The home understands typed and spoken sentences.
    pub assistant: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Location {
    pub lat: f64,
    pub lon: f64,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Mqtt {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    /// Its certificate is remembered at the first contact, as with every device at home.
    pub tls: bool,
    /// Home Assistant discovery prefix; Zigbee2MQTT, ESPHome and zwave-js-ui all use it.
    pub prefix: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HomeAssistant {
    pub url: String,
    pub token: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Presence {
    pub enabled: bool,
    /// Phones sleep and drop off Wi-Fi, so "gone" needs patience.
    pub away_after_min: u32,
    pub history_days: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Tariff {
    /// Price per kWh outside every zone.
    pub price: f64,
    /// Paid per exported kWh.
    pub feed_in: f64,
    pub zones: Vec<Zone>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Zone {
    pub name: String,
    /// "23:00" → "07:00" wraps past midnight and belongs to the day it starts on.
    pub from: String,
    pub to: String,
    pub price: f64,
    /// 1 = Monday … 7 = Sunday; empty means every day.
    #[serde(default)]
    pub days: Vec<u8>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lang: "en".into(),
            currency: "EUR".into(),
            tariff: Tariff::default(),
            location: None,
            forecast: false,
            updates: false,
            mqtt: None,
            homeassistant: None,
            go2rtc_url: "http://127.0.0.1:1984".into(),
            history_days: 14,
            faces: Default::default(),
            presence: Presence::default(),
            https_only: false,
            assistant: false,
        }
    }
}
impl Default for Mqtt {
    fn default() -> Self {
        Self { host: "127.0.0.1".into(), port: 1883, username: String::new(), password: String::new(), tls: false, prefix: "homeassistant".into() }
    }
}
impl Default for Presence {
    fn default() -> Self {
        Self { enabled: false, away_after_min: 10, history_days: 14 }
    }
}
impl Default for Tariff {
    fn default() -> Self {
        Self { price: 0.30, feed_in: 0.08, zones: vec![] }
    }
}

/// Stands for the password inside an address.
const VEIL: &str = "***";
fn veiled(url: &str) -> String {
    let hidden = reqwest::Url::parse(url).ok().filter(|u| u.password().is_some()).and_then(|mut u| {
        u.set_password(Some(VEIL)).ok()?;
        Some(u.into())
    });
    hidden.unwrap_or_else(|| url.into())
}

pub fn parse_time(s: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(s, "%H:%M").ok()
}

/// Is `t` inside [from, to), where a range may wrap past midnight, and the same time twice is a whole day? Returns the ISO weekday it started on.
pub fn in_range(t: DateTime<Local>, from: &str, to: &str) -> Option<u8> {
    let (from, to, now) = (parse_time(from)?, parse_time(to)?, t.time());
    let today = t.weekday().number_from_monday() as u8;
    let yesterday = (today + 5) % 7 + 1;
    match from < to {
        true => (from <= now && now < to).then_some(today),
        false if now >= from => Some(today),
        false => (now < to).then_some(yesterday),
    }
}

impl Tariff {
    pub fn price_at(&self, t: DateTime<Local>) -> f64 {
        let zone = self.zones.iter().find(|z| in_range(t, &z.from, &z.to).is_some_and(|day| z.days.is_empty() || z.days.contains(&day)));
        zone.map_or(self.price, |z| z.price)
    }
}

impl Settings {
    pub fn validate(&self) -> anyhow::Result<()> {
        use anyhow::{Context, ensure};
        // Any that the page may have a file for; what the hub itself has no words in, it says in English.
        let plain = self.lang.len() <= 10 && self.lang.chars().all(|c| c.is_ascii_alphabetic() || c == '-');
        ensure!(plain && self.lang.len() >= 2, "unknown language");
        ensure!(self.currency.len() == 3 && self.currency.bytes().all(|b| b.is_ascii_uppercase()), "currency must be a code such as EUR");
        ensure!(self.tariff.price.is_finite() && self.tariff.feed_in.is_finite(), "prices must be numbers");
        for z in &self.tariff.zones {
            ensure!(parse_time(&z.from).is_some() && parse_time(&z.to).is_some(), "tariff times must look like 23:00");
            ensure!(z.price.is_finite() && z.days.iter().all(|d| (1..=7).contains(d)), "tariff zone “{}” is not valid", z.name);
        }
        if let Some(l) = &self.location {
            ensure!((-90.0..=90.0).contains(&l.lat) && (-180.0..=180.0).contains(&l.lon), "location is out of range");
        }
        ensure!((1..=3650).contains(&self.history_days), "history must be kept for 1 to 3650 days");
        ensure!((1..=3650).contains(&self.presence.history_days), "presence history must be kept for 1 to 3650 days");
        ensure!((1..=240).contains(&self.presence.away_after_min), "“away after” must be 1 to 240 minutes");
        for url in [Some(&self.go2rtc_url), self.homeassistant.as_ref().map(|h| &h.url)].into_iter().flatten().filter(|u| !u.is_empty()) {
            let parsed = reqwest::Url::parse(url).ok().filter(|u| ["http", "https"].contains(&u.scheme()));
            parsed.with_context(|| format!("{} is not an http(s) address", veiled(url)))?;
        }
        Ok(())
    }

    fn secrets(&mut self) -> Vec<(&'static str, &mut String)> {
        let mut list = vec![];
        if let Some(m) = &mut self.mqtt {
            list.push(("mqtt", &mut m.password));
        }
        if let Some(h) = &mut self.homeassistant {
            list.push(("homeassistant", &mut h.token));
        }
        list
    }

    /// Addresses that may carry a password of their own.
    fn urls(&mut self) -> Vec<&mut String> {
        std::iter::once(&mut self.go2rtc_url).chain(self.homeassistant.as_mut().map(|h| &mut h.url)).collect()
    }

    pub fn masked(&self) -> Self {
        let mut s = self.clone();
        for (_, v) in s.secrets() {
            if !v.is_empty() {
                *v = MASK.into();
            }
        }
        s.urls().into_iter().for_each(|u| *u = veiled(u));
        s
    }

    /// Connections are none of the business of people who only use the house, nor is the exact place: a kilometre is
    /// enough for the sun above it.
    pub fn shown_to(&self, admin: bool) -> Self {
        if admin {
            return self.masked();
        }
        let about = |v: f64| (v * 100.).round() / 100.;
        let location = self.location.as_ref().map(|l| Location { lat: about(l.lat), lon: about(l.lon), name: l.name.clone() });
        Self { mqtt: None, homeassistant: None, go2rtc_url: String::new(), location, ..self.clone() }
    }

    /// A guard needs the language of the page and nothing else.
    pub fn shown_to_guard(&self) -> Self {
        Self { lang: self.lang.clone(), https_only: self.https_only, go2rtc_url: String::new(), ..Default::default() }
    }

    /// Puts stored secrets back where the browser returned the mask. A secret goes back only to the address it was
    /// given for: otherwise a changed address would receive it.
    pub fn unmask(mut self, old: &Self) -> anyhow::Result<Self> {
        let address = |s: &Self, key: &str| match key {
            "mqtt" => s.mqtt.as_ref().map(|m| format!("{}:{}:{}", m.host, m.port, m.tls)),
            _ => s.homeassistant.as_ref().map(|h| h.url.clone()),
        };
        let mut stored = old.clone();
        for url in self.urls() {
            if let Some(same) = stored.urls().into_iter().find(|s| veiled(s) == *url) {
                *url = same.clone();
            }
            anyhow::ensure!(!url.contains(&format!(":{VEIL}@")), "the address has changed, enter the password again");
        }
        for (key, secret) in stored.secrets() {
            let same = address(&self, key) == address(old, key);
            if let Some((_, v)) = self.secrets().into_iter().find(|(k, v)| *k == key && *v == MASK)
                && same
            {
                *v = secret.clone();
            }
        }
        anyhow::ensure!(self.secrets().iter().all(|(_, v)| *v != MASK), "the address has changed, enter the password again");
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn night_zone_wraps_and_belongs_to_the_day_it_started() {
        let night = Zone { name: "night".into(), from: "23:00".into(), to: "07:00".into(), price: 0.1, days: vec![5] };
        let t = Tariff { price: 0.3, feed_in: 0.0, zones: vec![night] };
        // 2026-12-25 is a Friday.
        let at = |d, h| t.price_at(Local.with_ymd_and_hms(2026, 12, d, h, 0, 0).unwrap());
        assert_eq!(at(25, 23), 0.1);
        assert_eq!(at(26, 6), 0.1);
        assert_eq!(at(26, 7), 0.3);
        assert_eq!(at(25, 6), 0.3);
    }

    #[test]
    fn secrets_survive_a_round_trip_through_the_browser() {
        let old = Settings { mqtt: Some(Mqtt { password: "p1".into(), ..Default::default() }), ..Default::default() };
        let shown = old.masked();
        assert_eq!(shown.mqtt.as_ref().unwrap().password, MASK);
        assert_eq!(shown.clone().unmask(&old).unwrap(), old);
        let mut elsewhere = shown;
        elsewhere.mqtt.as_mut().unwrap().host = "203.0.113.5".into();
        assert!(elsewhere.unmask(&old).is_err());
    }

    #[test]
    fn a_password_inside_an_address_stays_on_the_hub() {
        let old = Settings { go2rtc_url: "http://cam:s3cret@10.0.0.5:1984/".into(), ..Default::default() };
        let shown = old.masked();
        assert_eq!(shown.go2rtc_url, "http://cam:***@10.0.0.5:1984/");
        assert_eq!(Settings { lang: "ru".into(), ..shown.clone() }.unmask(&old).unwrap().go2rtc_url, old.go2rtc_url);
        assert!(Settings { go2rtc_url: "http://cam:***@203.0.113.5:1984/".into(), ..shown }.unmask(&old).is_err());
        let member = Settings { location: Some(Location { lat: 52.520008, lon: 13.404954, name: "Berlin".into() }), ..old }.shown_to(false);
        assert_eq!((member.location.unwrap().lat, member.go2rtc_url), (52.52, String::new()));
    }
}

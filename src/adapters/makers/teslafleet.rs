//! Tesla Powerwall and solar through the Fleet API, with an app of the owner's own: https://developer.tesla.com/docs/fleet-api
//! The names of the fields are not in the readable part of the documentation; they are from Home Assistant and
//! python-tesla-fleet-api (both Apache-2.0).
//! Signs: solar + battery + grid = load there, so the battery is + when discharging and the grid + when buying.
//! Every request costs money, about $0.002 after the $10 a month that Tesla grants. One site read every 9½ minutes, the longest
//! pause that still counts the energy, stays just below that.
//! Tesla registers an app only for a web address at which its public key can be read. Any place for static files will do; the
//! hub itself need not be reachable.
use super::*;
use crate::adapters::mqtt::entities::num;

pub struct TeslaFleet {
    login: String,
    token: String,
    api: Option<String>,
    /// Settings of a site, asked twice a day and after a change.
    info: Mutex<HashMap<String, (i64, Value)>>,
}
impl Default for TeslaFleet {
    fn default() -> Self {
        Self {
            login: "https://auth.tesla.com/oauth2/v3/authorize".into(),
            token: "https://fleet-auth.prd.vn.cloud.tesla.com/oauth2/v3/token".into(),
            api: None,
            info: Mutex::default(),
        }
    }
}

const SERVERS: [(&str, &str); 2] = [("eu", "https://fleet-api.prd.eu.vn.cloud.tesla.com"), ("na", "https://fleet-api.prd.na.vn.cloud.tesla.com")];
const SCOPE: &str = "openid offline_access energy_device_data energy_cmds";
const HALF_A_DAY: i64 = 12 * 3_600_000;

fn things(site: &str, name: &str, live: &Value, info: &Value) -> Vec<Thing> {
    let (watts, has) = (|field: &str| num(&live[field]), |what: &str| info["components"][what] != false);
    let mut out = vec![];
    if has("solar") {
        out.push(part(site, name, "solar", watts("solar_power"), [None; 2]));
    }
    if let Some(soc) = num(&live["percentage_charged"]).filter(|_| has("battery")) {
        let mut battery = part(site, name, "battery", watts("battery_power").map(|w| 0. - w), [None; 2]);
        battery.says(Capability::number("soc", "%"), (soc * 10.).round() / 10.);
        let setting = |cap: Capability, name: &str| Capability { name: Some(name.into()), setting: true, ..cap.writable() };
        let reserve = Capability::number("reserve", "%").range(0., 100.);
        battery.says(setting(reserve, "Kept for a power cut"), info["backup_reserve_percent"].clone());
        let mut modes = vec!["self_consumption", "autonomous"];
        // Its third one, `backup`, can be seen but not chosen in the documentation.
        modes.extend(info["default_real_mode"].as_str().filter(|m| !["self_consumption", "autonomous"].contains(m)));
        battery.says(setting(Capability::list("operation", "enum", &modes), "Operating mode"), info["default_real_mode"].clone());
        out.push(battery);
    }
    if has("grid") {
        out.push(part(site, name, "meter", watts("grid_power"), [None; 2]));
    }
    out.retain(|t| !t.state.is_empty());
    out.iter_mut().for_each(|t| _ = t.config.insert("site".into(), json!(site)));
    out
}

fn change(cap: &str, value: &Value) -> Result<(&'static str, Value)> {
    Ok(match cap {
        "reserve" => ("backup", json!({"backup_reserve_percent": value.as_f64().context(GONE)?.round().clamp(0., 100.) as i64})),
        "operation" => ("operation", json!({"default_real_mode": value})),
        _ => bail!(GONE),
    })
}

/// The owner may have typed the whole address.
fn domain(link: &Link) -> Result<&str> {
    let typed = link.get("domain").trim_start_matches("https://").trim_end_matches('/');
    ensure!(plain(typed) && typed.contains('.') && !typed.contains(':'), "Enter only the web address of the key, such as example.github.io.");
    Ok(typed)
}

impl TeslaFleet {
    async fn ask(&self, link: &Link, request: RequestBuilder) -> Result<Value> {
        let (status, body) = answer(request.bearer_auth(link.get("access"))).await?;
        match status.as_u16() {
            402 => bail!("Tesla asks for a payment method or a higher billing limit. Set them at developer.tesla.com."),
            408 => bail!("The Powerwall is not connected to Tesla right now."),
            412 => bail!("Tesla does not know the app in this region. Connect it again."),
            421 => bail!("The account belongs to another region. Enter the other one."),
            _ => Ok(serde_json::from_slice::<Value>(&good(status, body)?).unwrap_or_default()["response"].clone()),
        }
    }
    async fn site(&self, http: &Client, link: &Link, site: &str, name: &str) -> Result<Vec<Thing>> {
        let base = format!("{}/api/1/energy_sites/{site}", server(&self.api, link, &SERVERS)?);
        let old = self.info.lock().unwrap().get(site).filter(|i| now_ms() - i.0 < HALF_A_DAY).map(|i| i.1.clone());
        let info = match old {
            Some(info) => info,
            None => {
                let info = self.ask(link, http.get(format!("{base}/site_info"))).await?;
                self.info.lock().unwrap().insert(site.into(), (now_ms(), info.clone()));
                info
            }
        };
        Ok(things(site, name, &self.ask(link, http.get(format!("{base}/live_status"))).await?, &info))
    }
}

#[async_trait]
impl Maker for TeslaFleet {
    fn about(&self) -> About {
        let needs = vec![
            Need { value: Some("eu".into()), ..ask("region", "Region: eu, or na for America, Asia and Australia") },
            ask("domain", "Web address at which the public key is"),
            ask("client", "Client ID"),
            secret("secret", "Client Secret"),
        ];
        About { id: "teslafleet", name: "Tesla (Fleet API)", cloud: true, kind: "battery", needs, mdns: None }
    }
    async fn connect(&self, http: &Client, link: &Link) -> Result<Step> {
        let (api, domain) = (server(&self.api, link, &SERVERS)?, domain(link)?);
        let (client, secret) = (link.get("client"), link.get("secret"));
        let form = [("grant_type", "client_credentials"), ("client_id", client), ("client_secret", secret), ("scope", SCOPE), ("audience", &api)];
        let app = granted(http.post(&self.token).form(&form)).await?.context(SIGN_IN)?;
        let request = http.post(format!("{api}/api/1/partner_accounts")).bearer_auth(app["access"].as_str().unwrap_or_default());
        let (status, body) = answer(request.json(&json!({"domain": domain}))).await?;
        if status.is_client_error() {
            tracing::debug!("Tesla: {status} {}", String::from_utf8_lossy(&body));
            bail!("Tesla did not register the web address. Check that the app names it and that the public key can be read there.");
        }
        good(status, body)?;
        let back = format!("https://{domain}/");
        let query = [("response_type", "code"), ("client_id", client), ("redirect_uri", &back), ("scope", SCOPE), ("state", &link.id)];
        let url = reqwest::Url::parse_with_params(&self.login, query)?;
        Ok(Step::Agree { url: url.into(), code: None, keys: Map::new() })
    }
    async fn finish(&self, http: &Client, link: &Link, code: &str) -> Result<Option<Map<String, Value>>> {
        let (api, back) = (server(&self.api, link, &SERVERS)?, format!("https://{}/", domain(link)?));
        let me = [("client_id", link.get("client")), ("client_secret", link.get("secret"))];
        let form = [("grant_type", "authorization_code"), ("code", code), ("audience", &api), ("redirect_uri", &back)];
        granted(http.post(&self.token).form(&[&me[..], &form].concat())).await
    }
    async fn renew(&self, http: &Client, link: &Link) -> Result<Map<String, Value>> {
        let form = [("grant_type", "refresh_token"), ("client_id", link.get("client")), ("refresh_token", link.get("refresh"))];
        renewed(http.post(&self.token).form(&form)).await
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let all = self.ask(link, http.get(format!("{}/api/1/products", server(&self.api, link, &SERVERS)?))).await?;
        let mut out = vec![];
        // The cars of the account are in the same list, and sites that are only a Wall Connector.
        for p in all.as_array().into_iter().flatten().filter(|p| ["battery", "solar"].iter().any(|r| p["resource_type"] == *r)).take(4) {
            let Some(site) = p["energy_site_id"].as_i64() else { continue };
            let name = p["site_name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Tesla");
            out.extend(self.site(http, link, &site.to_string(), name).await?);
        }
        Ok(out)
    }
    async fn read(&self, http: &Client, link: &Link, devices: &[Device]) -> Result<Vec<Thing>> {
        let mut out = vec![];
        for site in devices.iter().filter_map(|d| d.config["site"].as_str()).collect::<HashSet<_>>() {
            out.extend(self.site(http, link, site, "Tesla").await?);
        }
        Ok(out)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        let (site, (what, body)) = (d.config["site"].as_str().filter(|s| plain(s)).context(GONE)?, change(cap, value)?);
        let url = format!("{}/api/1/energy_sites/{site}/{what}", server(&self.api, link, &SERVERS)?);
        self.ask(link, http.post(url).json(&body)).await?;
        self.info.lock().unwrap().remove(site);
        Ok(())
    }
    /// Three devices are one site.
    fn every(&self, devices: usize) -> Duration {
        Duration::from_secs(570 * devices.div_ceil(3).max(1) as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{added, served};
    use super::*;
    use axum::{
        Json, Router,
        extract::Path,
        http::{HeaderMap, StatusCode},
        routing::{get, post},
    };

    #[tokio::test]
    async fn from_the_registration_to_a_command() {
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        let log = |what: &str| {
            let (asked, what) = (asked.clone(), what.to_string());
            move |more: &str| asked.lock().unwrap().push(format!("{what} {more}").trim().into())
        };
        let (tokens, register, sites, commands) = (log("token"), log("register"), log("get"), log("post"));
        let app = Router::new()
            .route(
                "/token",
                post(move |body: String| async move {
                    tokens(body.split('&').next().unwrap());
                    let access = if body.contains("client_credentials") { "app" } else { "mine" };
                    Json(json!({"access_token": access, "refresh_token": "r", "expires_in": 28800}))
                }),
            )
            .route(
                "/api/1/partner_accounts",
                post(move |h: HeaderMap, Json(v): Json<Value>| async move {
                    register(v["domain"].as_str().unwrap());
                    if h["authorization"] == "Bearer app" { StatusCode::OK } else { StatusCode::UNAUTHORIZED }
                }),
            )
            .route(
                "/api/1/products",
                get(|| async {
                    let site = json!({"energy_site_id": 77, "resource_type": "battery", "site_name": "Home"});
                    Json(json!({"response": [{"vin": "X"}, site, {"energy_site_id": 78, "resource_type": "wall_connector"}]}))
                }),
            )
            .route(
                "/api/1/energy_sites/{site}/{what}",
                get(move |Path((site, what)): Path<(String, String)>| async move {
                    sites(&format!("{site} {what}"));
                    Json(json!({"response": if what == "site_info" {
                        json!({"backup_reserve_percent": 20, "default_real_mode": "self_consumption", "components": {"solar": true, "battery": true}})
                    } else {
                        json!({"solar_power": 1000, "battery_power": 3000.04, "grid_power": -500, "load_power": 3500, "percentage_charged": 47.06})
                    }}))
                })
                .post(move |Path((site, what)): Path<(String, String)>, body: String| async move {
                    commands(&format!("{site} {what} {body}"));
                    Json(json!({"response": {"code": 201}}))
                }),
            );
        let at = served(app).await;
        let tesla = TeslaFleet { login: format!("{at}/authorize"), token: format!("{at}/token"), api: Some(at.clone()), ..Default::default() };
        let (http, answers) = (Client::new(), [("domain", "https://me.example.org/"), ("client", "c"), ("secret", "s")]);
        let mut link = Link { id: "l1".into(), answers: answers.map(|(k, v)| (k.into(), json!(v))).into_iter().collect(), ..Default::default() };
        let Step::Agree { url, code: None, .. } = tesla.connect(&http, &link).await.unwrap() else { panic!() };
        assert!(url.contains("redirect_uri=https%3A%2F%2Fme.example.org%2F&") && url.ends_with("state=l1"));
        link.keys = tesla.finish(&http, &link, "c0de").await.unwrap().unwrap();
        tesla.renew(&http, &link).await.unwrap();
        let list = tesla.list(&http, &link).await.unwrap();
        let of = |i: usize| (list[i].name.as_str(), Value::Object(list[i].state.clone()));
        assert_eq!(of(0), ("Home solar", json!({"power": 1000.0})));
        assert_eq!(of(1), ("Home battery", json!({"power": -3000.0, "soc": 47.1, "reserve": 20, "operation": "self_consumption"})));
        assert_eq!((list.len(), of(2)), (3, ("Home meter", json!({"power": -500.0}))));
        let d = added(&list[1]);
        tesla.command(&http, &link, &d, "reserve", &json!(35.0)).await.unwrap();
        tesla.command(&http, &link, &d, "operation", &json!("autonomous")).await.unwrap();
        for _ in 0..2 {
            assert_eq!(tesla.read(&http, &link, std::slice::from_ref(&d)).await.unwrap().len(), 3);
        }
        let expected = [
            "token grant_type=client_credentials",
            "register me.example.org",
            "token client_id=c",
            "token grant_type=refresh_token",
            "get 77 site_info",
            "get 77 live_status",
            r#"post 77 backup {"backup_reserve_percent":35}"#,
            r#"post 77 operation {"default_real_mode":"autonomous"}"#,
            "get 77 site_info",
            "get 77 live_status",
            "get 77 live_status",
        ];
        assert_eq!(*asked.lock().unwrap(), expected);
        link.answers["domain"] = json!("localhost:80");
        assert!(tesla.connect(&http, &link).await.is_err());
    }

    #[tokio::test]
    async fn every_refusal_and_a_site_with_a_meter_only() {
        for (status, says) in [
            (402, "Tesla asks for a payment method"),
            (408, "The Powerwall is not connected"),
            (412, "Tesla does not know the app"),
            (421, "The account belongs to another region."),
            (401, SIGN_IN),
        ] {
            let (at, _) = super::super::tests::maker(move |_, _| json!(status)).await;
            let tesla = TeslaFleet { api: Some(at), ..Default::default() };
            assert!(tesla.list(&Client::new(), &Link::default()).await.unwrap_err().to_string().starts_with(says), "{status}");
        }
        let all = things("7", "", &json!({"grid_power": 5, "percentage_charged": 50}), &json!({"components": {"solar": false, "battery": false}}));
        assert_eq!(all.iter().map(|t| t.kind.as_str()).collect::<Vec<_>>(), ["meter"]);
        assert!(change("dance", &json!(1)).is_err() && change("reserve", &json!("half")).is_err());
    }
}

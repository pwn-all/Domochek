//! EcoFlow through its developer API: https://developer-eu.ecoflow.com/us/document/introduction
//! The portal opens only with JavaScript; its pages are quoted in https://github.com/tess1o/go-ecoflow (MIT), and names, units and
//! commands for each model were compared with https://github.com/tolwi/hassio-ecoflow-cloud (Apache-2.0).
//! Signs: a power station tells what goes in and what comes out, both positive. `powGetBpCms` of a STREAM is + when charging.
// shortcut: it is asked once a minute, MQTT would be faster; add it when somebody wants a socket to follow within seconds.
use super::*;
use crate::adapters::mqtt::entities::num;

#[derive(Default)]
pub struct EcoFlow {
    api: Option<String>,
}

const SERVERS: [(&str, &str); 2] = [("eu", "https://api-e.ecoflow.com"), ("us", "https://api-a.ecoflow.com")];

/// `a=1&b.c=2` in the order of the names, as a request is signed.
fn flat(v: &Value) -> String {
    fn walk(name: &str, v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(m) => m.iter().for_each(|(k, v)| walk(&if name.is_empty() { k.clone() } else { format!("{name}.{k}") }, v, out)),
            Value::String(s) => out.push(format!("{name}={s}")),
            v => out.push(format!("{name}={v}")),
        }
    }
    let mut out = vec![];
    walk("", v, &mut out);
    out.sort();
    out.join("&")
}

fn sign(params: &str, access: &str, secret: &str, nonce: &str, at: &str) -> String {
    let and = if params.is_empty() { "" } else { "&" };
    hex::encode(hmac_sha256(secret.as_bytes(), format!("{params}{and}accessKey={access}&nonce={nonce}&timestamp={at}").as_bytes()))
}

/// Which of the models answers to which command for its AC sockets.
fn sockets(model: &str) -> Option<(&'static str, &'static str)> {
    let model = model.to_uppercase();
    match model.as_str() {
        "DELTA PRO" => Some(("tcp", "inv.cfgAcEnabled")),
        "DELTA 2 MAX" => Some(("inverter", "inv.cfgAcEnabled")),
        m if m.starts_with("DELTA 2") || m.starts_with("RIVER 2") => Some(("mppt", "mppt.cfgAcEnabled")),
        _ => None,
    }
}

fn things(device: &Value, said: &Value) -> Vec<Thing> {
    let Some(sn) = device["sn"].as_str() else { return vec![] };
    let word = |field: &str| device[field].as_str().filter(|s| !s.is_empty() && *s != "undefined");
    let model = word("productName").unwrap_or("EcoFlow");
    let name = word("deviceName").unwrap_or(model);
    let first = |fields: &[&str]| fields.iter().find_map(|f| num(&said[f]));
    let on = |field: &str| match &said[field] {
        Value::Bool(on) => json!(on),
        v => json!(num(v).map(|n| n != 0.)),
    };
    let named = |cap: Capability, name: &str| Capability { name: Some(name.into()), ..cap };
    let mut out = vec![];
    if let Some((into, from)) = first(&["pd.wattsInSum", "powInSumW", "hs_yj751_pd_appshow_addr.wattsInSum"]).zip(first(&[
        "pd.wattsOutSum",
        "powOutSumW",
        "hs_yj751_pd_appshow_addr.wattsOutSum",
    ])) {
        let mut t = Thing::new(sn, name, "battery");
        t.says(Capability::number("power", "W"), into - from);
        let soc = ["bms_emsStatus.f32LcdShowSoc", "bms_emsStatus.lcdShowSoc", "ems.f32LcdShowSoc", "ems.lcdShowSoc", "cmsBattSoc"];
        t.says(Capability::number("soc", "%"), json!(first(&soc).or_else(|| first(&["hs_yj751_pd_appshow_addr.soc", "pd.soc"]))));
        t.says(named(Capability::number("power_in", "W"), "Power in"), into);
        t.says(named(Capability::number("power_out", "W"), "Power out"), from);
        if let Some((way, field)) = sockets(model) {
            t.says(named(Capability::bool("on"), "AC sockets").writable(), on(field));
            t.config.insert("way".into(), json!(way));
        }
        out.push(t);
    } else if let Some(watts) = num(&said["powGetBpCms"]) {
        let mut t = Thing::new(sn, name, "battery");
        t.says(Capability::number("power", "W"), (watts * 10.).round() / 10. + 0.);
        // The STREAM Ultra always says 0 in the field that is meant for this.
        t.says(Capability::number("soc", "%"), json!(first(&["soc", "cmsBattSoc"])));
        t.says(named(Capability::bool("on"), "AC socket 1").writable(), on("relay2Onoff"));
        t.says(named(Capability::bool("on_2"), "AC socket 2").writable(), on("relay3Onoff"));
        t.config.insert("way".into(), json!("stream"));
        out.push(t);
        if let Some(watts) = num(&said["powGetPvSum"]) {
            out.push(part(sn, name, "solar", Some(watts), [None; 2]));
        }
    } else if said["2_1.switchSta"] != Value::Null {
        let mut t = Thing::new(sn, name, "plug");
        t.says(Capability::bool("on").writable(), on("2_1.switchSta"));
        t.says(Capability::number("power", "W"), json!(num(&said["2_1.watts"]).map(|w| w / 10.)));
        t.says(Capability::number("voltage", "V"), json!(num(&said["2_1.volt"])));
        t.says(Capability::number("current", "A"), json!(num(&said["2_1.current"]).map(|ma| ma / 1000.)));
        t.config.insert("way".into(), json!("plug"));
        out.push(t);
    } else if num(&said["20_1.pv1InputWatts"]).is_some() {
        // A PowerStream; its battery is a power station with a voice of its own.
        let watts = [&said["20_1.pv1InputWatts"], &said["20_1.pv2InputWatts"]].into_iter().filter_map(num).sum::<f64>() / 10.;
        let mut t = Thing::new(sn, name, "solar");
        t.says(Capability::number("power", "W"), watts);
        out.push(t);
    }
    for t in &mut out {
        t.model = Some(if model.starts_with("EcoFlow") { model.into() } else { format!("EcoFlow {model}") });
        t.online = num(&device["online"]).is_none_or(|n| n != 0.);
        t.config.insert("sn".into(), json!(sn));
    }
    out
}

fn change(config: &Value, cap: &str, value: &Value) -> Result<Value> {
    let (sn, on) = (&config["sn"], value == true);
    let n = on as i32;
    // 255 and -1 leave the frequency, the voltage and X-Boost as they are.
    let outlets = |module: i32| {
        let params = json!({"enabled": n, "out_voltage": -1, "out_freq": 255, "xboost": 255});
        json!({"id": now_ms(), "version": "1.0", "sn": sn, "moduleType": module, "operateType": "acOutCfg", "params": params})
    };
    Ok(match (config["way"].as_str().unwrap_or_default(), cap) {
        ("tcp", "on") => {
            json!({"id": now_ms(), "version": "1.0", "sn": sn, "operateType": "TCP", "params": {"cmdSet": 32, "id": 66, "enabled": n}})
        }
        ("inverter", "on") => outlets(3),
        ("mppt", "on") => outlets(5),
        ("stream", "on" | "on_2") => {
            let params = json!({(if cap == "on" { "cfgRelay2Onoff" } else { "cfgRelay3Onoff" }): on});
            json!({"sn": sn, "cmdId": 17, "cmdFunc": 254, "dirDest": 1, "dirSrc": 1, "dest": 2, "needAck": true, "params": params})
        }
        ("plug", "on") => json!({"sn": sn, "cmdCode": "WN511_SOCKET_SET_PLUG_SWITCH_MESSAGE", "params": {"plugSwitch": n}}),
        _ => bail!(GONE),
    })
}

impl EcoFlow {
    /// With `body` it is a command, otherwise a question about `sn`.
    async fn ask(&self, http: &Client, link: &Link, path: &str, sn: Option<&str>, body: Option<&Value>) -> Result<Value> {
        let url = format!("{}/iot-open/sign/device/{path}", server(&self.api, link, &SERVERS)?);
        let params = body.map(flat).or_else(|| sn.map(|sn| format!("sn={sn}"))).unwrap_or_default();
        let (nonce, at) = (rand::random_range(100_000..1_000_000).to_string(), now_ms().to_string());
        let signed = sign(&params, link.get("key"), link.get("secret"), &nonce, &at);
        let request = match body {
            Some(body) => http.put(url).json(body),
            None => http.get(url).query(&sn.map(|sn| ("sn", sn)).as_slice()),
        };
        let request = request.header("accessKey", link.get("key")).header("nonce", nonce).header("timestamp", at).header("sign", signed);
        let mut said = json(request).await?;
        if num(&said["code"]) != Some(0.) {
            tracing::debug!("EcoFlow: {} {}", said["code"], said["message"]);
            bail!(
                "EcoFlow refused with error {}. Check the region and both keys, and whether the device is online.",
                said["code"].as_str().unwrap_or("-")
            );
        }
        Ok(said["data"].take())
    }
}

#[async_trait]
impl Maker for EcoFlow {
    fn about(&self) -> About {
        let region = Need { value: Some("eu".into()), ..ask("region", "Region: eu or us") };
        About {
            id: "ecoflow",
            name: "EcoFlow",
            cloud: true,
            kind: "battery",
            needs: vec![region, ask("key", "AccessKey"), secret("secret", "SecretKey")],
            mdns: None,
        }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let mut out = vec![];
        for device in self.ask(http, link, "list", None, None).await?.as_array().into_iter().flatten().take(20) {
            let Some(sn) = device["sn"].as_str() else { continue };
            // One that is switched off refuses to answer.
            let said = lacking(self.ask(http, link, "quota/all", Some(sn), None).await)?;
            out.extend(things(device, &said));
        }
        Ok(out)
    }
    async fn command(&self, http: &Client, link: &Link, d: &Device, cap: &str, value: &Value) -> Result<()> {
        self.ask(http, link, "quota", None, Some(&change(&d.config, cap, value)?)).await.map(drop)
    }
    fn every(&self, devices: usize) -> Duration {
        Duration::from_secs(60.max(devices as u64 * 10))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::added;
    use super::*;

    #[test]
    fn requests_are_signed_as_published() {
        // The example of the page "General information" of the portal.
        let body = json!({"sn": "123456789", "params": {"cmdSet": 11, "id": 24, "eps": 0}});
        assert_eq!(flat(&body), "params.cmdSet=11&params.eps=0&params.id=24&sn=123456789");
        let signed = sign(&flat(&body), "Fp4SvIprYSDPXtYJidEtUAd1o", "WIbFEKre0s6sLnh4ei7SPUeYnptHG6V", "345164", "1671171709428");
        assert_eq!(signed, "07c13b65e037faf3b153d51613638fa80003c4c38d2407379a7f52851af1473e");
    }

    #[test]
    fn stations_streams_plugs_and_panels() {
        let of = |model: &str, said: Value| {
            let list = things(&json!({"sn": "S1", "deviceName": "It", "productName": model, "online": 1}), &said);
            assert!(list.iter().all(|t| t.online));
            list
        };
        let state = |t: &Thing| Value::Object(t.state.clone());
        let two = json!({"pd.wattsInSum": 100, "pd.wattsOutSum": 350, "bms_emsStatus.lcdShowSoc": 70, "mppt.cfgAcEnabled": 1, "inv.cfgAcEnabled": 0});
        let t = of("DELTA 2", two).remove(0);
        assert_eq!(state(&t), json!({"power": -250.0, "soc": 70.0, "power_in": 100.0, "power_out": 350.0, "on": true}));
        let sent = change(&added(&t).config, "on", &json!(false)).unwrap();
        assert_eq!((&sent["moduleType"], &sent["params"]["enabled"], &sent["sn"]), (&json!(5), &json!(0), &json!("S1")));
        let pro = of("DELTA Pro", json!({"pd.wattsInSum": 0, "pd.wattsOutSum": 0, "ems.lcdShowSoc": 9, "inv.cfgAcEnabled": 0})).remove(0);
        assert_eq!(change(&added(&pro).config, "on", &json!(true)).unwrap()["params"], json!({"cmdSet": 32, "id": 66, "enabled": 1}));
        let three = of("Delta Pro 3", json!({"powInSumW": 5.5, "powOutSumW": 0, "cmsBattSoc": 33.5})).remove(0);
        assert_eq!(state(&three), json!({"power": 5.5, "soc": 33.5, "power_in": 5.5, "power_out": 0.0}));

        let said = json!({"powGetBpCms": -400.04, "soc": 46, "cmsBattSoc": 0.0, "relay2Onoff": true, "relay3Onoff": false, "powGetPvSum": 0});
        let stream = of("Stream Ultra", said);
        assert_eq!(state(&stream[0]), json!({"power": -400.0, "soc": 46.0, "on": true, "on_2": false}));
        assert_eq!((stream[1].key.as_str(), state(&stream[1])), ("S1:solar", json!({"power": 0.0})));
        assert_eq!(change(&added(&stream[0]).config, "on_2", &json!(true)).unwrap()["params"], json!({"cfgRelay3Onoff": true}));

        let plug = of("Smart Plug", json!({"2_1.switchSta": true, "2_1.watts": 605, "2_1.volt": 231, "2_1.current": 262})).remove(0);
        assert_eq!(state(&plug), json!({"on": true, "power": 60.5, "voltage": 231.0, "current": 0.262}));
        let panels = of("PowerStream", json!({"20_1.pv1InputWatts": 1000, "20_1.pv2InputWatts": 505})).remove(0);
        assert_eq!((panels.kind.as_str(), state(&panels)), ("solar", json!({"power": 150.5})));
        assert!(of("Glacier", json!({"bms.x": 1})).is_empty() && of("DELTA 2", Value::Null).is_empty());
    }

    #[tokio::test]
    async fn an_account_with_a_station_that_sleeps() {
        use crate::adapters::makers::tests::{maker, since};
        let (at, asked) = maker(|h, q| {
            // Signed over what is asked, and over what is told in the order of the names.
            let (_, rest) = q.split_once("/iot-open/sign/device/").unwrap();
            let params = match rest.split_once(' ') {
                Some((_, body)) => flat(&serde_json::from_str(body).unwrap()),
                None => rest.split_once('?').map(|(_, q)| q.to_string()).unwrap_or_default(),
            };
            let of = |k: &str| h[k].to_str().unwrap();
            if of("sign") != sign(&params, "a", "b", of("nonce"), of("timestamp")) {
                return json!({"code": "8521", "message": "signature is wrong"});
            }
            match rest {
                "list" => json!({"code": "0", "data": [{"sn": "D1", "productName": "DELTA 2 Max", "online": 1}, {"sn": "P1", "deviceName": "Kettle", "productName": "Smart Plug", "online": 1}, {"sn": "Z1", "online": 0}, {}]}),
                "quota/all?sn=D1" => json!({"code": 0, "data": {"pd.wattsInSum": 0, "pd.wattsOutSum": 20, "inv.cfgAcEnabled": 1, "ems.lcdShowSoc": 50}}),
                "quota/all?sn=P1" => json!({"code": "0", "data": {"2_1.switchSta": 1, "2_1.watts": 5}}),
                "quota/all?sn=Z1" => json!({"code": "1006", "message": "device is offline"}),
                _ => json!({"code": "0"}),
            }
        })
        .await;
        let (ecoflow, http) = (EcoFlow { api: Some(at) }, Client::new());
        let link = |secret: &str| super::super::lifx::tests::link("", &[("region", "eu"), ("key", "a"), ("secret", secret)]);
        let all = ecoflow.list(&http, &link("b")).await.unwrap();
        assert_eq!(all.iter().map(|t| (t.name.as_str(), t.kind.as_str())).collect::<Vec<_>>(), [("DELTA 2 Max", "battery"), ("Kettle", "plug")]);
        since(&asked);
        for (t, wanted) in all.iter().zip([
            json!({"moduleType": 3, "operateType": "acOutCfg", "sn": "D1"}),
            json!({"cmdCode": "WN511_SOCKET_SET_PLUG_SWITCH_MESSAGE", "params": {"plugSwitch": 0}, "sn": "P1"}),
        ]) {
            ecoflow.command(&http, &link("b"), &added(t), "on", &json!(false)).await.unwrap();
            let sent = since(&asked).remove(0);
            let sent: Value = serde_json::from_str(sent.strip_prefix("PUT /iot-open/sign/device/quota ").unwrap()).unwrap();
            assert!(wanted.as_object().unwrap().iter().all(|(k, v)| sent[k] == *v), "{sent}");
        }
        assert!(ecoflow.command(&http, &link("b"), &added(&all[0]), "dance", &json!(1)).await.is_err());
        let refused = ecoflow.list(&http, &link("wrong")).await.unwrap_err().to_string();
        assert!(refused.starts_with("EcoFlow refused with error 8521."), "{refused}");
    }
}

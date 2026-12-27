//! IAMMETER electricity meters, in the home network: https://www.iammeter.com/newsshow/blog-fw-features (“Read Data Locally over HTTP”).
//! Which line holds the sum of the phases comes from https://github.com/evcc-io/evcc (MIT).
use super::*;

/// One line is U, I, P, kWh from the grid, kWh into the grid; whatever follows is of no interest. + is from the grid, as in the hub.
/// `own`: a single line has a voltage and a current; the one that sums up the phases has zeros there.
fn meter(key: String, name: String, lines: &[&Value], own: bool) -> Thing {
    let mut t = Thing::new(key, name, "meter");
    let sum = |i: usize| lines.iter().map(|l| l[i].as_f64()).sum::<Option<f64>>().map(|v| (v * 1000.).round() / 1000.);
    if let [line] = lines.iter().filter(|_| own).collect::<Vec<_>>()[..] {
        t.says(Capability::number("voltage", "V"), line[0].clone());
        t.says(Capability::number("current", "A"), line[1].clone());
    }
    t.says(Capability::number("power", "W"), json!(sum(2)));
    t.says(Capability::number("energy", "kWh"), json!(sum(3)));
    t.says(Capability::number("energy_export", "kWh"), json!(sum(4)));
    t
}

fn things(v: &Value) -> Option<Vec<Thing>> {
    let serial = v["SN"].as_str().filter(|s| !s.is_empty())?;
    let Some(lines) = v["Datas"].as_array() else {
        return v["Data"].is_array().then(|| vec![meter(serial.into(), "IAMMETER".into(), &[&v["Data"]], true)]);
    };
    let lines: Vec<_> = lines.iter().take(8).collect();
    if lines.is_empty() {
        return None;
    }
    // With net metering switched on there is a fourth line, in which the phases are already set off against each other.
    let (phases, all) = if lines.len() == 4 { (&lines[..3], &lines[3..]) } else { (&lines[..], &lines[..]) };
    let mut whole = meter(serial.into(), "IAMMETER".into(), all, lines.len() != 4);
    whole.config.extend(["energy_of", "energy_export_of"].map(|of| (of.into(), json!(lines.len()))));
    let mut out = vec![whole];
    // Each of them may as well measure something of its own: the grid, the solar panels, a boiler.
    out.extend(phases.iter().enumerate().map(|(i, line)| meter(format!("{serial}:{}", i + 1), format!("IAMMETER {}", i + 1), &[line], true)));
    Some(out)
}

pub struct IamMeter;

#[async_trait]
impl Maker for IamMeter {
    fn about(&self) -> About {
        About { id: "iammeter", name: "IAMMETER", cloud: false, kind: "meter", needs: vec![host()], mdns: None }
    }
    async fn list(&self, http: &Client, link: &Link) -> Result<Vec<Thing>> {
        let v = json(http.get(link.url("http", "/api/monitorjson")?)).await?;
        things(&v).context("The answer makes no sense. Is this the right address?")
    }
    async fn command(&self, _: &Client, _: &Link, _: &Device, _: &str, _: &Value) -> Result<()> {
        bail!(GONE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_phase_three_phases_and_their_balance() {
        let state = |t: &Thing| (t.key.clone(), Value::Object(t.state.clone()));
        let one = things(&json!({"SN": "A1", "Data": [231.5, 2.1, -480, 120.5, 33.25, 50, 0.99]})).unwrap();
        let said = json!({"voltage": 231.5, "current": 2.1, "power": -480.0, "energy": 120.5, "energy_export": 33.25});
        assert_eq!(one.iter().map(state).collect::<Vec<_>>(), [("A1".into(), said)]);

        let mut v = json!({"SN": "B2", "Datas": [[230, 1, 200, 10.1, 1], [231, 2, 400, 20.2, 2], [232, 5, -1000, 30.3, 3]]});
        let three = things(&v).unwrap();
        assert_eq!(state(&three[0]), ("B2".into(), json!({"power": -400.0, "energy": 60.6, "energy_export": 6.0})));
        assert_eq!((three.len(), three[3].key.as_str(), &three[3].state["power"]), (4, "B2:3", &json!(-1000.0)));

        v["Datas"].as_array_mut().unwrap().push(json!([0, 0, -400, 55, 0.5]));
        let net = things(&v).unwrap();
        assert_eq!((net.len(), &net[0].state["energy"], &net[0].state["energy_export"]), (4, &json!(55.0), &json!(0.5)));
        assert_ne!(three[0].config["energy_of"], net[0].config["energy_of"], "from here on it counts something else");
        assert!(!net[0].state.contains_key("voltage") && net[1].state["voltage"] == 230, "the sum has zeros there");
        assert!(things(&json!({"SN": "C3", "Datas": []})).is_none());
        assert!(things(&json!({"SN": "C3"})).is_none() && things(&json!({"Data": []})).is_none());
    }

    #[tokio::test]
    async fn a_meter_is_read_at_its_address() {
        use super::super::tests::{added, maker, since};
        let (at, asked) = maker(|_, _| json!({"SN": "A1", "Data": [230, 1, 200, 10, 1]})).await;
        let (http, link) = (Client::new(), super::super::lifx::tests::link(at.trim_start_matches("http://"), &[]));
        let t = IamMeter.list(&http, &link).await.unwrap().remove(0);
        assert_eq!((t.key.as_str(), since(&asked)), ("A1", vec!["GET /api/monitorjson".to_string()]));
        assert!(IamMeter.command(&http, &link, &added(&t), "power", &json!(1)).await.is_err());
    }
}

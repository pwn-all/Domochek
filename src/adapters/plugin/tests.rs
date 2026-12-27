use super::*;
use crate::{db::Db, hub::new_id};
use axum::{Json, Router, routing::get};
use serde_json::json;
use std::{
    fs,
    io::{Cursor, Write},
    time::Duration,
};
use tokio::{
    net::TcpListener,
    sync::{Notify, oneshot},
    time::timeout,
};
use zip::{ZipWriter, write::SimpleFileOptions};

fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(vec![]));
    for (name, data) in files {
        w.start_file(*name, SimpleFileOptions::default()).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    w.finish().unwrap().into_inner()
}
const MANIFEST: &str = include_str!("../../../plugins/wled/plugin.json");
const WLED: &str = include_str!("../../../plugins/wled/main.py");

fn manager(sandbox: bool) -> Arc<Plugins> {
    let root = std::env::temp_dir().join(format!("domochek-{}", new_id()));
    let mut p = Plugins::new(Hub::new(Db::memory(), root).unwrap());
    Arc::get_mut(&mut p).unwrap().sandbox = sandbox;
    p
}

/// A strip in the home network.
#[derive(Clone)]
struct Strip {
    host: String,
    state: Arc<Mutex<Value>>,
    /// The next question about its state gets the answer of that moment, but only once this is opened.
    gate: Arc<Mutex<Option<oneshot::Receiver<()>>>>,
    asked: Arc<Notify>,
    /// To switch it off.
    server: Option<tokio::task::AbortHandle>,
}

async fn strip() -> Strip {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let state = Arc::new(Mutex::new(json!({"on":true,"bri":255,"seg":[{"id":0,"col":[[255,0,0],[0,0,0]],"fx":0}]})));
    let strip = Strip {
        host: listener.local_addr().unwrap().to_string(),
        state: state.clone(),
        gate: Default::default(),
        asked: Default::default(),
        server: None,
    };
    let (read, write) = (strip.clone(), state);
    let app = Router::new().route("/json/eff", get(|| async { Json(json!(["Solid", "RSVD", "Rainbow"])) })).route(
        "/json/state",
        get(move || async move {
            let now = read.state.lock().unwrap().clone();
            let gate = read.gate.lock().unwrap().take();
            if let Some(gate) = gate {
                read.asked.notify_one();
                let _ = gate.await;
            }
            Json(now)
        })
        .post(move |Json(patch): Json<Value>| async move {
            let mut s = write.lock().unwrap();
            for key in ["on", "bri"] {
                if let Some(v) = patch.get(key) {
                    s[key] = v.clone();
                }
            }
            for key in ["fx", "col"] {
                if let Some(v) = patch["seg"][0].get(key) {
                    s["seg"][0][key] = v.clone();
                }
            }
            Json(json!({"success":true}))
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Strip { server: Some(server.abort_handle()), ..strip }
}

#[tokio::test]
async fn wled_find_pair_poll_command_and_upgrade() {
    let p = manager(false);
    let hub = &p.hub;
    let Strip { host, state, .. } = strip().await;
    let installed = p.install(zip(&[("plugin.json", MANIFEST), ("main.py", WLED)])).await.unwrap();
    assert!(!installed.enabled);
    assert!(p.enable("wled", Vec::<String>::new()).await.is_err());
    p.configure("wled", Map::from_iter([("interval".into(), json!("1"))])).await.unwrap();
    p.enable("wled", vec!["network".into()]).await.unwrap();
    let mut events = hub.events.subscribe();
    let session = crate::hub::new_id();
    hub.discover(session.clone(), "plugin:wled", None).unwrap();
    timeout(Duration::from_secs(2), async {
        loop {
            if let Event::Candidate { candidate, .. } = events.recv().await.unwrap()
                && candidate.key == "wled:manual"
            {
                break;
            }
        }
    })
    .await
    .unwrap();
    let d = hub.add_device(&session, "wled:manual", None, None, Map::from_iter([("host".into(), host.into())])).await.unwrap();
    // How it is comes right after the answer that it is here.
    timeout(Duration::from_secs(3), async {
        while hub.device(&d.id).unwrap().state.get("color") != Some(&json!("#ff0000")) {
            events.recv().await.unwrap();
        }
    })
    .await
    .unwrap();
    assert_eq!(d.capabilities[3].options, ["Solid", "Rainbow"]);
    for (key, value) in [("effect", json!("Rainbow")), ("brightness", json!(60.0)), ("color", json!("#010203")), ("on", json!(false))] {
        hub.command(&d.id, key, value.clone()).await.unwrap();
        assert_eq!(hub.device(&d.id).unwrap().state[key], value);
    }
    // Its firmware has brought an effect that nobody knows by name here, and it shines with its white diodes.
    state.lock().unwrap()["on"] = true.into();
    state.lock().unwrap()["seg"][0]["col"][0] = json!([0, 10, 0, 250]);
    state.lock().unwrap()["seg"][0]["fx"] = 7.into();
    timeout(Duration::from_secs(3), async {
        while hub.device(&d.id).unwrap().state["on"] != true {
            events.recv().await.unwrap();
        }
    })
    .await
    .unwrap();
    assert_eq!(hub.device(&d.id).unwrap().state.get("effect"), None);
    assert_eq!(hub.device(&d.id).unwrap().state["color"], "#fafffa");
    p.shutdown_all().await;
    assert!(!hub.device(&d.id).unwrap().online);
    let mut p = Plugins::new(hub.clone());
    Arc::get_mut(&mut p).unwrap().sandbox = false;
    p.start_enabled().await;
    assert_eq!(p.list()[0].status, "running");
    let next = MANIFEST.replace("[\"network\"]", "[\"network\",\"control\"]");
    assert!(!p.install(zip(&[("plugin.json", &next), ("main.py", WLED)])).await.unwrap().enabled);
    assert!(hub.adapter("plugin:wled").is_none());
    p.uninstall("wled").await.unwrap();
    assert!(hub.devices().is_empty() && p.list().is_empty());
    assert!(!hub.data_dir.join("plugins-data/wled").exists());
    fs::remove_dir_all(&hub.data_dir).unwrap();
}

/// A running WLED plugin that asks every so many seconds.
async fn wled(interval: &str) -> Arc<Plugins> {
    let p = manager(false);
    p.install(zip(&[("plugin.json", MANIFEST), ("main.py", WLED)])).await.unwrap();
    p.configure("wled", Map::from_iter([("interval".into(), json!(interval))])).await.unwrap();
    p.enable("wled", vec!["network".into()]).await.unwrap();
    p
}

/// A strip that has been added to the hub, and its id there.
async fn light(hub: &Arc<Hub>) -> (String, Strip) {
    let (strip, session, mut events) = (strip().await, new_id(), hub.events.subscribe());
    hub.discover(session.clone(), "plugin:wled", None).unwrap();
    while !matches!(events.recv().await.unwrap(), Event::Candidate { candidate, .. } if candidate.key == "wled:manual") {}
    let answers = Map::from_iter([("host".into(), strip.host.clone().into())]);
    (hub.add_device(&session, "wled:manual", None, None, answers).await.unwrap().id, strip)
}

#[tokio::test]
async fn a_wled_light_is_asked_and_told_in_order_and_holds_up_no_other() {
    let p = wled("1").await;
    let hub = &p.hub;
    let ((id, strip), (other, _)) = (&light(hub).await, &light(hub).await);
    let (open, gate) = oneshot::channel();
    *strip.gate.lock().unwrap() = Some(gate);
    strip.asked.notified().await;
    // The answer that is on its way still says "on". Were it to come after that of the command, the light would seem to be on.
    let off = tokio::spawn({
        let (hub, id) = (hub.clone(), id.clone());
        async move { hub.command(&id, "on", json!(false)).await }
    });
    // Lets it be sent before the one for the other light.
    tokio::task::yield_now().await;
    hub.command(other, "on", json!(false)).await.unwrap();
    assert!(!off.is_finished() && strip.state.lock().unwrap()["on"] == true);
    open.send(()).unwrap();
    off.await.unwrap().unwrap();
    assert_eq!(hub.device(id).unwrap().state["on"], false);
    p.shutdown_all().await;
    fs::remove_dir_all(&hub.data_dir).unwrap();
}

#[tokio::test]
async fn a_wled_light_is_followed_to_the_address_typed_in() {
    let p = wled("1").await;
    let hub = &p.hub;
    let ((id, _old), new) = (light(hub).await, strip().await);
    hub.reconnect(&id, &Map::from_iter([("host".into(), new.host.clone().into())])).await.unwrap();
    hub.command(&id, "on", json!(false)).await.unwrap();
    assert_eq!((&hub.device(&id).unwrap().config["host"], &new.state.lock().unwrap()["on"]), (&json!(new.host), &json!(false)));
    p.shutdown_all().await;
    fs::remove_dir_all(&hub.data_dir).unwrap();
}

#[tokio::test]
async fn a_wled_light_that_does_not_answer_a_command_is_seen_to_be_away() {
    // Long before it is asked the next time.
    let p = wled("300").await;
    let hub = &p.hub;
    let (id, strip) = light(hub).await;
    assert!(hub.device(&id).unwrap().online);
    strip.server.unwrap().abort();
    timeout(Duration::from_secs(5), async {
        assert!(hub.command(&id, "on", json!(false)).await.is_err());
        while hub.device(&id).unwrap().online {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    p.shutdown_all().await;
    fs::remove_dir_all(&hub.data_dir).unwrap();
}

#[tokio::test]
async fn a_wled_light_that_was_removed_leaves_nothing_running() {
    let p = wled("1").await;
    let hub = &p.hub;
    let home = hub.data_dir.join("plugins/wled").canonicalize().unwrap();
    let threads = || {
        let of_plugin = |e: &fs::DirEntry| fs::read_link(e.path().join("cwd")).is_ok_and(|cwd| cwd == home);
        fs::read_dir("/proc")
            .unwrap()
            .flatten()
            .filter(of_plugin)
            .map(|e| fs::read_dir(e.path().join("task")).map_or(0, |t| t.count()))
            .sum::<usize>()
    };
    let (kept, _strip) = light(hub).await;
    for _ in 0..2 {
        let (id, _strip) = light(hub).await;
        assert_eq!(threads(), 3, "the plugin itself and one for each light");
        hub.remove_device(&id).await.unwrap();
        timeout(Duration::from_secs(3), async {
            while threads() != 2 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
    }
    hub.command(&kept, "on", json!(false)).await.unwrap();
    p.shutdown_all().await;
    fs::remove_dir_all(&hub.data_dir).unwrap();
}

#[tokio::test]
async fn rejects_unsafe_packages_and_masks_secrets() {
    let p = manager(false);
    for bad in ["../escape", "a/../escape", "/absolute", "..\\escape"] {
        assert!(p.install(zip(&[("plugin.json", MANIFEST), (bad, "bad")])).await.is_err());
    }
    let mut writer = ZipWriter::new(Cursor::new(vec![]));
    writer.start_file("plugin.json", SimpleFileOptions::default()).unwrap();
    writer.write_all(MANIFEST.as_bytes()).unwrap();
    writer.add_symlink("link", "/etc", SimpleFileOptions::default()).unwrap();
    assert!(p.install(writer.finish().unwrap().into_inner()).await.is_err());
    let mut m: Value = serde_json::from_str(MANIFEST).unwrap();
    m["settings"] = json!([{"id":"token","label":"Token","secret":true}]);
    p.install(zip(&[("plugin.json", &m.to_string())])).await.unwrap();
    p.configure("wled", Map::from_iter([("token".into(), "hidden".into())])).await.unwrap();
    let shown = p.list().remove(0);
    assert_eq!(shown.values["token"], MASK);
    p.configure("wled", shown.values).await.unwrap();
    assert_eq!(p.get("wled").unwrap().lock().unwrap().values["token"], "hidden");
    fs::remove_dir_all(&p.hub.data_dir).unwrap();
}

#[tokio::test]
async fn a_package_of_somebody_else_starts_from_nothing_and_a_plugin_cannot_stay() {
    let p = manager(false);
    let script = "import sys,json\nfor line in sys.stdin:\n r=json.loads(line)\n for i in range(3000): print(json.dumps(dict(jsonrpc='2.0',method='log',params=dict(message=str(i)))))\n print(json.dumps(dict(jsonrpc='2.0',id=r['id'],result=None)),flush=True)\n";
    let mut m: Value = serde_json::from_str(MANIFEST).unwrap();
    m["settings"] = json!([{"id":"token","label":"Token","secret":true}]);
    let pack = |m: &Value| zip(&[("plugin.json", &m.to_string()), ("main.py", script)]);
    p.install(pack(&m)).await.unwrap();
    p.configure("wled", Map::from_iter([("token".into(), "hidden".into())])).await.unwrap();
    p.enable("wled", vec!["network".into()]).await.unwrap();
    assert!(p.list()[0].logs.last().unwrap().ends_with(" 599"), "what comes after the limit is left out");
    assert!(p.install(pack(&m)).await.unwrap().enabled, "the same again goes on running");
    let rename = |from: &str, to: &str| p.hub.db.lock().execute(&format!("ALTER TABLE {from} RENAME TO {to}"), []).unwrap();
    rename("plugins", "away");
    assert!(p.install(pack(&m)).await.is_err());
    rename("away", "plugins");
    assert!(p.workers.lock().await.contains_key("wled") && p.list()[0].enabled, "what could not be replaced goes on running");
    m["version"] = json!("0.0.1");
    let older = p.install(pack(&m)).await.unwrap();
    assert!(!older.enabled && older.error.is_some() && older.values["token"] == MASK);
    m["author"] = json!("Somebody else");
    let other = p.install(pack(&m)).await.unwrap();
    assert!(!other.enabled && other.granted.is_empty() && other.values.is_empty() && other.error.is_some());
    assert!(package::older("1.9.3", "1.10") && !package::older("v2", "1.10.4") && !package::older("1.0", "1.0"));

    // Folders nobody may enter, and a link to what is not the plugin's.
    let (data, outside) = (p.hub.data_dir.join("plugins-data/wled"), p.hub.data_dir.join("outside"));
    fs::create_dir_all(data.join("a/b")).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("kept"), "").unwrap();
    std::os::unix::fs::symlink(&outside, data.join("a/b/link")).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(data.join("a"), fs::Permissions::from_mode(0o0)).unwrap();
    p.uninstall("wled").await.unwrap();
    assert!(p.list().is_empty() && !data.exists() && outside.join("kept").exists());
    let rows: i64 = p.hub.db.lock().query_row("SELECT count(*) FROM plugins", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 0);
    fs::remove_dir_all(&p.hub.data_dir).unwrap();
}

#[tokio::test]
async fn sandbox_hides_database_and_network_or_refuses_start() {
    let p = manager(true);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let script = format!(
        r#"import sys, socket, os, json
assert not os.path.exists('{}')
assert not os.access('/plugin/main.py', os.W_OK)
assert not os.getenv('HOME')
for line in sys.stdin:
    r=json.loads(line)
    if r['method']=='initialize':
        import ctypes, resource
        assert ctypes.CDLL(None).unshare(0x10000000) != 0, 'a user namespace of its own'
        assert open('/proc/self/oom_score_adj').read().strip() == '1000'
        assert resource.getrlimit(resource.RLIMIT_CORE)[1] == 0
        s=socket.socket()
        s.settimeout(1)
        connected=s.connect_ex(('127.0.0.1',{}))==0
        with open('/data/result','w') as f: f.write(str(connected))
    print(json.dumps(dict(jsonrpc="2.0",id=r["id"],result=None)),flush=True)
"#,
        p.hub.data_dir.join("db").display(),
        port
    );
    for (permission, expected) in [("[]", "False"), ("[\"network\"]", "True")] {
        let m = MANIFEST.replace("[\"network\"]", permission);
        let installed = p.install(zip(&[("plugin.json", &m), ("main.py", &script)])).await.unwrap();
        fs::write(p.hub.data_dir.join("db"), "hidden").unwrap();
        if let Err(e) = p.enable("wled", installed.manifest.permissions).await {
            assert_eq!(e.to_string(), package::SANDBOX_ERROR);
            assert!(p.hub.adapter("plugin:wled").is_none());
            assert!(std::env::var_os("DOMOCHEK_REQUIRE_BWRAP").is_none(), "{e}");
            break;
        }
        assert_eq!(fs::read_to_string(p.hub.data_dir.join("plugins-data/wled/result")).unwrap(), expected);
        p.disable("wled").await.unwrap();
    }
    p.shutdown_all().await;
    fs::remove_dir_all(&p.hub.data_dir).unwrap();
}

#[tokio::test]
async fn oversized_output_triggers_five_crash_cutoff() {
    let p = manager(false);
    let mut events = p.hub.events.subscribe();
    let script = "import sys\nsys.stdin.readline()\nprint('x' * 1048577, flush=True)\n";
    p.install(zip(&[("plugin.json", MANIFEST), ("main.py", script)])).await.unwrap();
    assert!(p.enable("wled", vec!["network".into()]).await.is_err());
    timeout(Duration::from_secs(4), async {
        loop {
            if let Event::Notification { level, title, .. } = events.recv().await.unwrap() {
                assert_eq!(level, "warning");
                assert!(title.contains("wled"));
                break;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(p.list()[0].status, "failed");
    assert!(p.hub.adapter("plugin:wled").is_none());
    p.shutdown_all().await;
    fs::remove_dir_all(&p.hub.data_dir).unwrap();
}

#[tokio::test]
async fn cross_adapter_permissions_and_private_device_fields() {
    let p = manager(false);
    let hub = &p.hub;
    hub.add_adapter(Arc::new(crate::adapters::demo::Demo::default()));
    let mut events = hub.events.subscribe();
    let s = new_id();
    hub.discover(s.clone(), "demo", Some("switch".into())).unwrap();
    let Event::Candidate { candidate, .. } = events.recv().await.unwrap() else { panic!() };
    let d = hub.add_device(&s, &candidate.key, None, None, Map::new()).await.unwrap();
    let id = &d.id;
    let script = r#"import sys,json
def send(**msg):
    print(json.dumps(dict(jsonrpc="2.0",**msg)),flush=True)
def ask(method,**params):
    send(method=method,id=11,params=params)
    return json.loads(sys.stdin.readline())
init=json.loads(sys.stdin.readline())
assert not init['params']['devices']
target=init['params']['settings']['target']
allow=init['params']['settings']['allow']
send(method='log',params=dict(level='info',message=target))
devices=ask('devices')['result']
assert len(devices)==int(allow)
assert all('config' not in d and 'key' not in d for d in devices)
for method,values in [('state',dict(values={'on':'bad'})),('online',dict(online=False)),('capabilities',dict(capabilities=[]))]:
    send(method=method,params=dict(deviceId=target,**values))
assert ('result' in ask('control',deviceId=target,capability='on',value=False))==allow
assert ('result' in ask('notify',level='info',title='test',body='ok'))==allow
send(id=init['id'],result=None)
for line in sys.stdin:
    r=json.loads(line)
    if r['method']=='event':
        assert allow and r['params']['deviceId']==target and r['params']['state']['on']==False
        send(method='log',params=dict(level='info',message='received change'))
    if r['method']=='shutdown':
        send(id=r['id'],result=None)
        break
"#;
    for allow in [false, true] {
        let mut m: Value = serde_json::from_str(MANIFEST).unwrap();
        m["permissions"] = if allow { json!(["notify", "control", "events"]) } else { json!([]) };
        m["settings"] = json!([{"id":"target","label":"Target","secret":true,"default":id},{"id":"allow","label":"Allow","default":allow},{"id":"server","label":"Server","default":"192.0.2.9"}]);
        let installed = p.install(zip(&[("plugin.json", &m.to_string()), ("main.py", script)])).await.unwrap();
        p.configure("wled", Map::from_iter([("allow".into(), allow.into())])).await.unwrap();
        let elsewhere = Map::from_iter([("server".into(), "192.0.2.1".into()), ("target".into(), MASK.into())]);
        assert!(p.configure("wled", elsewhere).await.unwrap_err().to_string().contains("again"), "the secret would go to another server");
        p.enable("wled", installed.manifest.permissions).await.unwrap();
        assert_eq!(p.list()[0].logs.first().unwrap(), "[redacted]");
        if allow {
            timeout(Duration::from_secs(2), async {
                while !p.list()[0].logs.iter().any(|line| line.ends_with("received change")) {
                    events.recv().await.unwrap();
                }
            })
            .await
            .unwrap();
        }
        let other = hub.device(id).unwrap();
        assert!(other.online);
        assert_eq!(other.capabilities, d.capabilities);
        assert_eq!(other.state["on"], !allow);
        p.disable("wled").await.unwrap();
    }
    hub.remove_device(id).await.unwrap();
    fs::remove_dir_all(&hub.data_dir).unwrap();
}

#[tokio::test]
async fn a_plugin_hears_of_all_devices_however_many_there_are() {
    let p = manager(false);
    let script = r#"import sys,json
def send(**msg):
    print(json.dumps(dict(jsonrpc="2.0",**msg)),flush=True)
init=json.loads(sys.stdin.readline())
send(id=1,method='devices')
answer=sys.stdin.readline()
send(method='log',params=dict(message='%d %s' % (len(json.loads(answer)['result']), len(answer) > 1048576)))
send(id=init['id'],result=None)
sys.stdin.read()
"#;
    for i in 0..300 {
        let d = json!({"id": format!("d{i}"), "name": "Lamp", "key": format!("d{i}"), "kind": "light", "adapter": "plugin:wled", "capabilities": [], "config": {}, "state": {"text": "x".repeat(4000)}});
        p.hub.insert_for_test(serde_json::from_value(d).unwrap());
    }
    p.install(zip(&[("plugin.json", MANIFEST), ("main.py", script)])).await.unwrap();
    p.enable("wled", vec!["network".into()]).await.unwrap();
    assert_eq!(p.list()[0].logs, ["[info] 300 True"]);
    p.disable("wled").await.unwrap();
    fs::remove_dir_all(&p.hub.data_dir).unwrap();
}

#[tokio::test]
async fn a_plugin_that_has_fallen_behind_can_ask_for_all_devices_anew() {
    let p = manager(false);
    let script = r#"import sys,json,os,time
def send(**msg):
    print(json.dumps(dict(jsonrpc="2.0",**msg)),flush=True)
init=json.loads(sys.stdin.readline())
send(id=init['id'],result=None)
while not os.path.exists(init['params']['dataDir']+'/go'): time.sleep(.01)
send(id=1,method='devices')
time.sleep(.3)
heard=0
for line in sys.stdin:
    if json.loads(line).get('id')==1: break
    heard+=1
send(method='log',params=dict(message='answered' if heard<150 else 'missed nothing'))
sys.stdin.read()
"#;
    let d = json!({"id": "d", "name": "Lamp", "key": "d", "kind": "light", "adapter": "plugin:wled", "config": {}, "state": {},
        "capabilities": (1..9).map(|n| json!({"id": format!("text_{n}"), "type": "text"})).collect::<Vec<_>>()});
    p.hub.insert_for_test(serde_json::from_value(d).unwrap());
    let mut m: Value = serde_json::from_str(MANIFEST).unwrap();
    m["permissions"] = json!(["events"]);
    p.install(zip(&[("plugin.json", &m.to_string()), ("main.py", script)])).await.unwrap();
    p.enable("wled", vec!["events".into()]).await.unwrap();
    for i in 0..200 {
        p.hub.report("d", (1..9).map(|n| (format!("text_{n}"), json!(format!("{i}{}", "x".repeat(900))))).collect());
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    fs::write(p.hub.data_dir.join("plugins-data/wled/go"), "").unwrap();
    let logs = async {
        while p.list()[0].logs.is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await
        }
    };
    timeout(Duration::from_secs(5), logs).await.unwrap();
    assert_eq!((p.list()[0].logs.clone(), p.list()[0].status), (vec!["[info] answered".to_string()], "running"));
    p.disable("wled").await.unwrap();
    fs::remove_dir_all(&p.hub.data_dir).unwrap();
}

#[tokio::test]
async fn what_a_plugin_says_of_its_own_device_is_shown() {
    let p = manager(false);
    let hub = &p.hub;
    let script = r#"#!/usr/bin/env python3
import sys,json
def send(**msg):
    print(json.dumps(dict(jsonrpc="2.0",**msg)),flush=True)
print('warming up',file=sys.stderr,flush=True)
for line in sys.stdin:
    r=json.loads(line)
    m,p=r['method'],r['params']
    id=p.get('device',{}).get('id')
    if m=='discover':
        send(method='candidate',params=dict(session='somebody else',candidate=dict(key='x',name='X',kind='fan',capabilities=[])))
        send(method='candidate',params=dict(session=p['session'],candidate=dict(key='fan',name='Fan',kind='fan',capabilities=[])))
    if m=='pair':
        send(id=r['id'],result=p['candidate'])
        continue
    if m=='attach':
        on=dict(id='on',type='bool',writable=True)
        send(method='capabilities',params=dict(deviceId=id,capabilities=[on]))
        send(method='capabilities',params=dict(deviceId=id,capabilities=[on]*257))
        send(method='state',params=dict(deviceId=id,values={'on':True,'speed':[1]}))
        send(method='something new',params={})
        for level in ['warn','error']:
            send(method='log',params=dict(level=level,message='hot'))
    if m=='command':
        send(method='online',params=dict(deviceId=id,online=False))
        send(id=r['id'],error=dict(code=1,message='jammed'))
        continue
    if m=='detach':
        send(method='log',params=dict(level='debug',message='forgets '+p['device']['key']))
    send(id=r['id'],result=None)
"#;
    // It brings a program of its own, in a folder of its own.
    let mut m: Value = serde_json::from_str(MANIFEST).unwrap();
    m["id"] = json!("fans");
    m["command"] = json!(["bin/run"]);
    m["permissions"] = json!([]);
    let mut w = ZipWriter::new(Cursor::new(vec![]));
    w.start_file("plugin.json", SimpleFileOptions::default()).unwrap();
    w.write_all(m.to_string().as_bytes()).unwrap();
    w.add_directory("bin", SimpleFileOptions::default()).unwrap();
    w.start_file("bin/run", SimpleFileOptions::default().unix_permissions(0o755)).unwrap();
    w.write_all(script.as_bytes()).unwrap();
    p.install(w.finish().unwrap().into_inner()).await.unwrap();
    p.enable("fans", Vec::<String>::new()).await.unwrap();
    let mut events = hub.events.subscribe();
    let session = new_id();
    hub.discover(session.clone(), "plugin:fans", None).unwrap();
    let found = timeout(Duration::from_secs(5), async {
        loop {
            if let Event::Candidate { candidate, .. } = events.recv().await.unwrap() {
                break candidate.key;
            }
        }
    });
    assert_eq!(found.await.unwrap(), "fan", "what it finds for a search that is not running is nobody's");
    let d = hub.add_device(&session, "fan", None, None, Map::new()).await.unwrap();
    assert!(d.online && d.capabilities.len() == 1 && d.state.get("on") == Some(&json!(true)) && d.state.get("speed").is_none(), "{d:?}");
    let refused = hub.command(&d.id, "on", json!(false)).await.unwrap_err().to_string();
    assert_eq!(refused, "The plugin could not complete the request. Check the device and settings.");
    assert!(!hub.device(&d.id).unwrap().online);
    hub.remove_device(&d.id).await.unwrap();
    let logs = p.list().remove(0).logs;
    assert!(["warming up", "[warning] hot", "[error] hot", "[debug] forgets fan"].iter().all(|l| logs.iter().any(|had| had == l)), "{logs:?}");
    p.shutdown_all().await;
    fs::remove_dir_all(&hub.data_dir).unwrap();
}

#[tokio::test]
async fn a_plugin_that_cannot_run_says_what_is_missing() {
    let p = manager(false);
    let with = |key: &str, v: Value| {
        let mut m: Value = serde_json::from_str(MANIFEST).unwrap();
        m[key] = v;
        zip(&[("plugin.json", &m.to_string()), ("main.py", "")])
    };
    for (key, v) in [
        ("id", json!("../wled")),
        ("api", json!(2)),
        ("permissions", json!(["everything"])),
        ("permissions", json!(["network", "network"])),
        ("settings", json!([{"id": "a", "label": "A"}, {"id": "a", "label": "B"}])),
        ("command", json!([])),
        ("command", json!(["/bin/sh"])),
        ("command", json!(["../../bin/sh"])),
        ("command", json!(["-c"])),
    ] {
        assert!(p.install(with(key, v.clone())).await.is_err(), "{key}: {v}");
    }
    assert!(p.list().is_empty() && fs::read_dir(p.hub.data_dir.join("plugins")).unwrap().next().is_none(), "nothing of them stays");

    p.install(with("settings", json!([{"id": "host", "label": "Address"}]))).await.unwrap();
    p.configure("wled", Map::from_iter([("host".into(), json!(" "))])).await.unwrap();
    let missing = "Fill in the required plugin settings.";
    assert_eq!(p.enable("wled", vec!["network".into()]).await.unwrap_err().to_string(), missing);
    assert!(p.configure("wled", Map::from_iter([("port".into(), json!(80))])).await.is_err(), "it has no such setting");
    // Switched on in the database all the same, next to what is no plugin any more.
    {
        let db = p.hub.db.lock();
        db.execute("UPDATE plugins SET enabled=1, permissions='[\"network\"]'", []).unwrap();
        db.execute("INSERT INTO plugins(id,enabled,permissions,config) VALUES('../up',1,'[]','{}'),('gone',1,'[]','{}'),('other',1,'[]','{}')", [])
            .unwrap();
    }
    let plugins = p.hub.data_dir.join("plugins");
    fs::create_dir(plugins.join("other")).unwrap();
    fs::copy(plugins.join("wled/plugin.json"), plugins.join("other/plugin.json")).unwrap();
    let again = Plugins::new(p.hub.clone());
    again.start_enabled().await;
    let all = again.list();
    assert_eq!((all.len(), all[0].status, all[0].error.as_deref()), (1, "failed", Some(missing)));

    // A new version that cannot be written down leaves the one that is there.
    p.hub.db.lock().execute("DROP TABLE plugins", []).unwrap();
    assert!(p.install(with("version", json!("9"))).await.is_err());
    let kept: Value = serde_json::from_slice(&fs::read(plugins.join("wled/plugin.json")).unwrap()).unwrap();
    assert!(kept["version"] != "9");
    assert!(p.install(with("id", json!("fresh"))).await.is_err() && !plugins.join("fresh").exists());
    fs::remove_dir_all(&p.hub.data_dir).unwrap();
}

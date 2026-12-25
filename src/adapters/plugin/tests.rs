use super::*;
use crate::{db::Db, hub::new_id};
use axum::{Json, Router, routing::get};
use serde_json::json;
use std::{
    fs,
    io::{Cursor, Write},
    time::Duration,
};
use tokio::{net::TcpListener, time::timeout};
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

#[tokio::test]
async fn wled_find_pair_poll_command_and_upgrade() {
    let p = manager(false);
    let hub = &p.hub;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let state = Arc::new(Mutex::new(json!({"on":true,"bri":255,"seg":[{"id":0,"col":[[255,0,0],[0,0,0]],"fx":0}]})));
    let (read, write) = (state.clone(), state.clone());
    let app = Router::new().route("/json/eff", get(|| async { Json(json!(["Solid", "RSVD", "Rainbow"])) })).route(
        "/json/state",
        get(move || async move { Json(read.lock().unwrap().clone()) }).post(move |Json(patch): Json<Value>| async move {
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
    assert_eq!(d.state["color"], "#ff0000");
    assert_eq!(d.capabilities[3].options, ["Solid", "Rainbow"]);
    for (key, value) in [("effect", json!("Rainbow")), ("brightness", json!(60.0)), ("color", json!("#010203")), ("on", json!(false))] {
        hub.command(&d.id, key, value.clone()).await.unwrap();
        assert_eq!(hub.device(&d.id).unwrap().state[key], value);
    }
    state.lock().unwrap()["on"] = true.into();
    timeout(Duration::from_secs(3), async {
        while hub.device(&d.id).unwrap().state["on"] != true {
            events.recv().await.unwrap();
        }
    })
    .await
    .unwrap();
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
    server.abort();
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

//! The program as it runs at home: started, asked over HTTP and HTTPS, and sent away again.

use axum::{
    Json, Router,
    body::{Body, Bytes},
    http::{Method, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use rcgen::{BasicConstraints, CertificateParams, CertificateSigningRequestParams, IsCa, Issuer, KeyPair};
use reqwest::Client;
use serde_json::{Value, json};
use std::{
    net::{SocketAddr, TcpListener},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering::Relaxed},
    },
    time::Duration,
};

/// Does not end in `.local`, so the tests announce nothing in the network they run in.
const HOST: &str = "domochek.test";

fn folder() -> PathBuf {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let n = COUNT.fetch_add(1, Relaxed);
    let dir = std::env::temp_dir().join(format!("domochek-run-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
/// Below those that the system gives to outgoing connections: one of them might take it before the program does.
fn free_port() -> u16 {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let next = || 20_000 + ((std::process::id() + COUNT.fetch_add(1, Relaxed)) % 12_000) as u16;
    std::iter::repeat_with(next).find(|port| TcpListener::bind(("0.0.0.0", *port)).is_ok()).unwrap()
}
fn program(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_domochek"));
    c.env("DOMOCHEK_DATA", dir).env("DOMOCHEK_HOST", HOST).env("RUST_LOG", "error").env_remove("DOMOCHEK_OTHER_HOSTS");
    c
}

struct Running {
    child: Child,
    http: u16,
    https: u16,
    client: Client,
}
impl Drop for Running {
    /// A failed test leaves no program behind.
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Running {
    async fn start(dir: &Path, with: &[(&str, String)]) -> Self {
        let (http, https) = (free_port(), free_port());
        let mut c = program(dir);
        c.env("DOMOCHEK_HTTP_PORT", http.to_string()).env("DOMOCHEK_HTTPS_PORT", https.to_string()).envs(with.iter().cloned());
        let child = c.stdout(Stdio::null()).spawn().unwrap();
        let hub = Self { child, http, https, client: Client::new() };
        for _ in 0..600 {
            if hub.client.get(hub.at("/status")).send().await.is_ok() {
                return hub;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the hub does not answer");
    }
    fn at(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}/api{path}", self.http)
    }
    async fn say(&self, method: Method, path: &str, cookie: &str, body: Value) -> (u16, Value) {
        let res = self.client.request(method, self.at(path)).header("cookie", cookie).json(&body).send().await.unwrap();
        (res.status().as_u16(), res.json().await.unwrap_or_default())
    }
    async fn get(&self, path: &str, cookie: &str) -> Value {
        self.say(Method::GET, path, cookie, Value::Null).await.1
    }
    /// The cookie of whoever signs in.
    async fn sign_in(&self, path: &str) -> String {
        let who = json!({ "name": "Anna", "password": "correct horse" });
        let res = self.client.post(self.at(path)).json(&who).send().await.unwrap();
        assert_eq!(res.status().as_u16(), 200, "{path}");
        res.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_string()
    }
    /// A browser that trusts only this authority and looks for `name` on this machine.
    fn trusting(&self, root: &str, name: &str) -> Client {
        let root = reqwest::Certificate::from_pem(root.as_bytes()).unwrap();
        Client::builder().tls_certs_only([root]).resolve(name, SocketAddr::from(([127, 0, 0, 1], self.https))).build().unwrap()
    }
    /// Leaves by itself within a few seconds.
    async fn ends(&mut self) -> ExitStatus {
        for _ in 0..300 {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the hub does not leave");
    }
    async fn terminate(&mut self) {
        unsafe { libc::kill(self.child.id() as i32, libc::SIGTERM) };
        assert!(self.ends().await.success(), "a hub that is sent away leaves properly");
    }
}

#[tokio::test]
async fn a_hub_from_its_first_start_to_a_restored_backup() {
    let dir = folder();
    let mut hub = Running::start(&dir, &[]).await;
    let status = hub.get("/status", "").await;
    assert_eq!((&status["needsSetup"], &status["https"], &status["host"]), (&json!(true), &json!(false), &json!(HOST)));
    let root = hub.client.get(format!("http://127.0.0.1:{}/ca.crt", hub.http)).send().await.unwrap().text().await.unwrap();
    let safe = hub.trusting(&root, HOST).get(format!("https://{HOST}:{}/api/status", hub.https)).send().await.unwrap();
    assert_eq!(safe.json::<Value>().await.unwrap()["https"], true, "the hub's own authority vouches for its name");
    for private in ["domochek.db", "ca.key"] {
        assert_eq!(std::fs::metadata(dir.join(private)).unwrap().permissions().mode() & 0o077, 0, "{private} is nobody else's business");
    }

    let anna = hub.sign_in("/setup").await;
    let backup = hub.client.get(hub.at("/backup")).header("cookie", &anna).send().await.unwrap().bytes().await.unwrap();
    assert_eq!(hub.say(Method::POST, "/people", &anna, json!({ "name": "Ben" })).await.0, 200);
    hub.terminate().await;

    // What was there before is there again.
    let mut hub = Running::start(&dir, &[]).await;
    assert_eq!(hub.get("/status", &anna).await["user"]["name"], "Anna");
    let people =
        async |hub: &Running, cookie: &str| hub.client.get(hub.at("/presence")).header("cookie", cookie).send().await.unwrap().status().as_u16();
    assert_eq!(people(&hub, &anna).await, 200);
    let sent = hub.client.post(hub.at("/restore")).header("cookie", &anna).body(backup).send().await.unwrap();
    assert_eq!(sent.status().as_u16(), 200);
    assert!(hub.ends().await.success(), "it leaves, and whoever has started it starts it again");

    let mut hub = Running::start(&dir, &[]).await;
    assert!(dir.join("before-restore.db").exists() && !dir.join("restore.db").exists());
    assert_eq!(people(&hub, &anna).await, 401, "nobody stays signed in");
    let anna = hub.sign_in("/login").await;
    let told = hub.get("/notifications", &anna).await;
    assert_eq!(told[0]["title"], "The backup is in place", "{told}");
    // Ben came after the backup was made.
    assert_eq!(hub.say(Method::POST, "/people/any/presence", &anna, json!({ "home": true })).await.1["error"], "no such person");
    hub.terminate().await;
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn what_keeps_the_hub_from_starting_is_said() {
    let dir = folder();
    let taken = TcpListener::bind("[::]:0").or_else(|_| TcpListener::bind("0.0.0.0:0")).unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    for (http, why) in [("eighty", "DOMOCHEK_HTTP_PORT must be a port number".to_string()), (&*port, format!("port {port}"))] {
        let out = program(&dir).env("DOMOCHEK_HTTP_PORT", http).env("DOMOCHEK_HTTPS_PORT", free_port().to_string()).output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && said.contains(&why), "{said}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// An authority like Let's Encrypt that believes everybody, except about names with “refused” in them.
struct Authority {
    at: String,
    root: String,
    issuer: Issuer<'static, KeyPair>,
    /// The order under way: its name, whether it is proven, and the certificate.
    order: Mutex<(String, bool, String)>,
}
impl Authority {
    async fn start() -> Arc<Self> {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let mut p = CertificateParams::default();
        p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let key = KeyPair::generate().unwrap();
        let root = p.self_signed(&key).unwrap().pem();
        let issuer = Issuer::new(p, key);
        let own = KeyPair::generate().unwrap();
        let shown = CertificateParams::new(vec!["127.0.0.1".into()]).unwrap().signed_by(&own, &issuer).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let at = format!("https://{}", listener.local_addr().unwrap());
        let me = Arc::new(Self { at, root, issuer, order: Mutex::default() });
        let tls = axum_server::tls_rustls::RustlsConfig::from_pem(shown.pem().into(), own.serialize_pem().into()).await.unwrap();
        let answers = me.clone();
        let app = Router::new().fallback(move |uri: Uri, body: Bytes| async move { answers.answer(uri.path(), &body) });
        tokio::spawn(async move { axum_server::from_tcp_rustls(listener, tls).unwrap().serve(app.into_make_service()).await });
        me
    }

    fn answer(&self, path: &str, body: &[u8]) -> Response {
        let url = |what: &str| format!("{}/{what}", self.at);
        let said = || -> Option<Value> {
            let jws: Value = serde_json::from_slice(body).ok()?;
            serde_json::from_slice(&BASE64_URL_SAFE_NO_PAD.decode(jws["payload"].as_str()?).ok()?).ok()
        };
        let mut order = self.order.lock().unwrap();
        let (mut status, mut place) = (StatusCode::OK, String::new());
        let body = match path {
            "/directory" => {
                json!({ "newNonce": url("nonce"), "newAccount": url("account"), "newOrder": url("new"), "revokeCert": url("no"), "keyChange": url("no") })
            }
            "/nonce" => Value::Null,
            "/account" => {
                (status, place) = (StatusCode::CREATED, url("account/1"));
                json!({ "status": "valid" })
            }
            "/new" => {
                *order = (said().unwrap()["identifiers"][0]["value"].as_str().unwrap().into(), false, String::new());
                if order.0.contains("refused") {
                    let why = json!({ "type": "urn:ietf:params:acme:error:rejectedIdentifier", "detail": "not this name", "status": 400 });
                    return (StatusCode::BAD_REQUEST, [("replay-nonce", "n"), ("content-type", "application/problem+json")], Json(why))
                        .into_response();
                }
                (status, place) = (StatusCode::CREATED, url("order"));
                self.shown(&order)
            }
            "/proof" => {
                let proof = json!({ "type": "dns-01", "url": url("ready"), "token": "tok", "status": "pending" });
                json!({ "identifier": { "type": "dns", "value": order.0 }, "status": "pending", "challenges": [proof] })
            }
            "/ready" => {
                order.1 = true;
                json!({ "type": "dns-01", "url": url("ready"), "token": "tok", "status": "processing" })
            }
            "/order" => self.shown(&order),
            "/finalize" => {
                let csr = BASE64_URL_SAFE_NO_PAD.decode(said().unwrap()["csr"].as_str().unwrap()).unwrap();
                order.2 = CertificateSigningRequestParams::from_der(&csr.into()).unwrap().signed_by(&self.issuer).unwrap().pem();
                self.shown(&order)
            }
            "/certificate" => return ([("replay-nonce", "n")], Body::from(order.2.clone())).into_response(),
            _ => return StatusCode::NOT_FOUND.into_response(),
        };
        let mut res = (status, [("replay-nonce", "n")], Json(body)).into_response();
        if !place.is_empty() {
            res.headers_mut().insert("location", place.parse().unwrap());
        }
        res
    }
    fn shown(&self, (name, proven, certificate): &(String, bool, String)) -> Value {
        let status = if !certificate.is_empty() {
            "valid"
        } else if *proven {
            "ready"
        } else {
            "pending"
        };
        let mut order = json!({ "status": status, "identifiers": [{ "type": "dns", "value": name }],
            "authorizations": [format!("{}/proof", self.at)], "finalize": format!("{}/finalize", self.at) });
        if !certificate.is_empty() {
            order["certificate"] = json!(format!("{}/certificate", self.at));
        }
        order
    }
}

/// DuckDNS and Cloudflare in one; both write down what they are told.
async fn name_services() -> (String, Arc<Mutex<Vec<String>>>) {
    let told: Arc<Mutex<Vec<String>>> = Default::default();
    let log = told.clone();
    let answer = move |method: Method, uri: Uri, body: String| async move {
        let (path, query) = (uri.path(), uri.query().unwrap_or_default());
        if path == "/update" {
            log.lock().unwrap().push(query.into());
            return if query.contains("token=t0ken") { "OK" } else { "KO" }.into_response();
        }
        if method != Method::GET {
            log.lock().unwrap().push(format!("{method} {path} {}", serde_json::from_str::<Value>(&body).unwrap_or_default()["content"]));
        }
        let address = |line: &String| Some(line.split_once(" /client/v4/zones/z1/dns_records \"")?.1.trim_end_matches('"').to_string());
        let points = log.lock().unwrap().iter().filter_map(address).find(|a| a.parse::<std::net::IpAddr>().is_ok());
        let result = match path {
            "/client/v4/zones" if query == "name=example.invalid" => json!([{ "id": "z1" }]),
            _ if method != Method::GET => json!({ "id": "r1" }),
            _ => points.filter(|_| path.ends_with("dns_records")).map_or(json!([]), |ip| json!([{ "id": "r1", "type": "A", "content": ip }])),
        };
        Json(json!({ "success": true, "result": result })).into_response()
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, Router::new().fallback(answer)).await });
    (at, told)
}

#[tokio::test]
async fn a_public_name_gets_a_certificate_that_every_device_accepts() {
    let dir = folder();
    let (authority, (names, told)) = (Authority::start().await, name_services().await);
    let root = dir.join("root.pem");
    std::fs::write(&root, &authority.root).unwrap();
    let with = [
        ("DOMOCHEK_TEST_ACME", format!("{}/directory", authority.at)),
        ("DOMOCHEK_TEST_ACME_ROOT", root.to_str().unwrap().into()),
        ("DOMOCHEK_TEST_WAIT", "0".into()),
        ("DOMOCHEK_TEST_DUCKDNS", names.clone()),
        ("DOMOCHEK_TEST_CLOUDFLARE", names),
    ];
    let mut hub = Running::start(&dir, &with).await;
    let anna = hub.sign_in("/setup").await;
    let wish = |name: &str, dns: &str, token: &str| {
        let wish = json!({ "name": name, "dns": dns, "token": token, "terms": true });
        hub.say(Method::PUT, "/certificate", &anna, wish)
    };
    assert_eq!(wish("myhouse", "duckdns", "").await.1["error"], "enter the key of the DNS service");
    assert_eq!(wish("myhouse", "duckdns", "two words").await.1["error"], "this is not a key of the DNS service");
    assert_eq!(wish("myhouse", "duckdns", "t0ken").await.0, 200);
    let name = "myhouse.duckdns.org";
    for _ in 0..400 {
        if hub.get("/status", &anna).await["publicName"] == name {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let page = hub.trusting(&authority.root, name).get(format!("https://{name}:{}/api/status", hub.https)).send().await;
    assert_eq!(page.expect("no warning on any device").json::<Value>().await.unwrap()["https"], true);
    let plain = Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
    let list = told.lock().unwrap().clone();
    let start = "domains=myhouse&token=t0ken&";
    assert!(list.len() == 3 && list.iter().all(|l| l.starts_with(start)), "{list:?}");
    assert!(
        list[0].contains("&ip=") && list[1].contains("&txt=") && list[2] == format!("{}&clear=true", list[1]),
        "the proof is taken away again: {list:?}"
    );
    // Every device accepts the name, so nobody needs to come without HTTPS, except from this machine.
    assert_eq!(plain.get(hub.at("/status")).header("host", name).send().await.unwrap().status().as_u16(), 200);

    // It is still there after a start, and does not have to be asked for again.
    hub.terminate().await;
    let mut hub = Running::start(&dir, &with).await;
    assert_eq!(hub.get("/status", &anna).await["publicName"], name);
    let wish = async |hub: &Running, name: &str, token: &str| {
        let wish = json!({ "name": name, "dns": "cloudflare", "token": token, "terms": true });
        assert_eq!(hub.say(Method::PUT, "/certificate", &anna, wish).await.0, 200);
        for _ in 0..400 {
            let now = hub.get("/certificate", &anna).await;
            if now["step"].is_null() {
                return now;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the hub is still busy");
    };
    let now = wish(&hub, "refused.example.invalid", "key").await;
    assert_eq!((&now["name"], &now["until"].is_number()), (&json!(name), &true), "the old name stays in use: {now}");
    assert!(
        now["error"].as_str().unwrap().starts_with("Let's Encrypt refuses: ") && now["error"].as_str().unwrap().contains("not this name"),
        "{now}"
    );
    assert_eq!(hub.get("/status", &anna).await["publicName"], name);
    let now = wish(&hub, "home.example.invalid", "key").await;
    assert!(now["error"] == "" && now["name"] == "home.example.invalid", "{now}");
    assert_eq!(hub.get("/status", &anna).await["publicName"], "home.example.invalid");
    told.lock().unwrap().clear();
    let now = wish(&hub, "hub.example.invalid", "").await;
    assert!(now["error"] == "" && now["until"].is_number() && !now.to_string().contains("token"), "with the key of the last time: {now}");

    assert_eq!(hub.say(Method::DELETE, "/certificate", &anna, Value::Null).await.0, 200);
    let list = told.lock().unwrap().clone();
    let records = "/client/v4/zones/z1/dns_records";
    assert_eq!(list[0], format!("POST {records} {}", now["address"]), "the name leads to the hub");
    assert!(
        list[1].starts_with(&format!("POST {records} ")) && list[2..] == [format!("DELETE {records}/r1 null"), format!("DELETE {records}/r1 null")],
        "first the proof goes, then the name: {list:?}"
    );
    assert_eq!(hub.get("/status", &anna).await["publicName"], Value::Null);
    hub.terminate().await;
    std::fs::remove_dir_all(dir).unwrap();
}

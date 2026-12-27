//! Devices at home sign their own certificates, so nobody can vouch for them. As SSH does, the hub remembers the one a device
//! shows when it is connected, and later believes no other: whoever steps in between gets neither passwords nor commands.

use super::makers::Link;
use crate::{db::Db, hub::Hub, model::Device};
use anyhow::Result;
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error, RootCertStore, SignatureScheme,
    client::{
        WebPkiServerVerifier,
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    },
    crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    future::Future,
    sync::{Arc, LazyLock, Mutex, MutexGuard},
    time::{Duration, Instant},
};

pub const CHANGED: &str = "This device shows another certificate than before. If you have replaced, reset or updated it, connect it again.";

/// A device may have several certificates, on several ports: what it shows this long after the first contact belongs to it.
const LEARNING: Duration = Duration::from_secs(60);

#[derive(Debug, Default)]
struct Host {
    /// Digests of certificates. `?` in front: the device could not prove that the certificate is its own, so old is its
    /// cryptography. `=` in front of a name: a public authority vouches for it, and the certificate may be renewed.
    certs: BTreeSet<String>,
    /// A certificate that was proven once needs the proof for ever.
    proven: BTreeSet<String>,
    first: Option<Instant>,
    refused: Option<Instant>,
}
impl Host {
    fn learning(&self) -> bool {
        self.first.is_some_and(|t| t.elapsed() < LEARNING)
    }
}

#[derive(Debug, Default)]
struct Pins {
    hosts: HashMap<String, Host>,
    changed: bool,
}
static PINS: LazyLock<Mutex<Pins>> = LazyLock::new(Mutex::default);
tokio::task_local! {
    static TRIAL: Trial;
}
thread_local! {
    /// Whose certificate was looked at last. rustls does not say whose signature it is, but asks right after the certificate, in the same call.
    static ASKED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Somebody connects something at an address that may be known already. What is shown there meanwhile counts only for what is
/// made in here, and for the others once it is accepted: whoever was connected before goes on believing nobody else.
#[derive(Clone, Debug, Default)]
pub struct Trial(Arc<Mutex<Pins>>);

impl Trial {
    pub async fn run<T>(&self, connecting: impl Future<Output = T>) -> T {
        TRIAL.scope(self.clone(), connecting).await
    }
    /// `who` is connected.
    pub fn accepted(&self, hub: &Hub, who: &str) {
        let tried = std::mem::take(&mut self.0.lock().unwrap().hosts);
        for (host, mut one) in tried {
            let stays = shared(hub, &host, who);
            let mut pins = PINS.lock().unwrap();
            if let Some(was) = pins.hosts.remove(&host).filter(|_| stays) {
                one.certs.extend(was.certs);
                one.proven.extend(was.proven);
            }
            if !one.certs.is_empty() {
                pins.hosts.insert(host, one);
            }
            pins.changed = true;
        }
    }
}
/// Where it is written down what this host has shown.
fn book<'a>(trial: Option<&'a Trial>, host: &str) -> MutexGuard<'a, Pins> {
    let tried = trial.map(|t| t.0.lock().unwrap()).filter(|p| p.hosts.contains_key(host));
    tried.unwrap_or_else(|| PINS.lock().unwrap())
}

fn digest(cert: &CertificateDer) -> String {
    hex::encode(Sha256::digest(cert))
}
fn plain(host: &str) -> String {
    host.trim_matches(['[', ']']).to_ascii_lowercase()
}
/// Nobody can step in between two programs on this machine.
fn is_here(host: &str) -> bool {
    ["localhost", "127.0.0.1", "::1"].contains(&host)
}

/// After a start.
pub fn load(db: &Db) -> Result<()> {
    let stored: HashMap<String, BTreeSet<String>> = db.get("pins")?.unwrap_or_default();
    let host = |certs: BTreeSet<String>| {
        let proven = certs.iter().filter(|c| !c.starts_with(['?', '='])).cloned().collect();
        Host { certs, proven, ..Default::default() }
    };
    PINS.lock().unwrap().hosts = stored.into_iter().map(|(h, certs)| (h, host(certs))).collect();
    Ok(())
}
/// Writes down what has been learned since the last time.
pub fn keep(db: &Db) -> Result<()> {
    let now: HashMap<String, BTreeSet<String>> = {
        let mut pins = PINS.lock().unwrap();
        if !std::mem::take(&mut pins.changed) {
            return Ok(());
        }
        pins.hosts.iter().map(|(h, one)| (h.clone(), one.certs.clone())).collect()
    };
    db.set("pins", &now)
}
/// What was shown at this address counts no longer.
pub fn forget(host: &str) {
    let mut pins = PINS.lock().unwrap();
    pins.changed |= pins.hosts.remove(&plain(host)).is_some();
}
fn host_of(url: &str) -> Option<String> {
    reqwest::Url::parse(url).ok()?.host_str().map(String::from)
}
/// Where this camera has its video, its pictures and its news.
fn hosts(d: &Device) -> impl Iterator<Item = String> {
    d.config.as_object().into_iter().flatten().filter_map(|(_, v)| host_of(v.as_str()?))
}
/// Does the hub speak to something else at this address, besides `but`: a link, a camera or one of the settings?
fn shared(hub: &Hub, host: &str, but: &str) -> bool {
    let stored = || -> Result<Vec<String>> {
        let c = hub.db.lock();
        let mut q = c.prepare("SELECT value FROM kv WHERE key LIKE 'links:%'")?;
        Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    };
    let links = stored().unwrap_or_default().into_iter().flat_map(|all| serde_json::from_str::<Vec<Link>>(&all).unwrap_or_default());
    let mut others: Vec<(String, String)> = links.map(|l| (l.host(), l.id)).collect();
    let settings = hub.settings();
    others.extend(settings.mqtt.as_ref().map(|m| (m.host.clone(), "mqtt".into())));
    others.extend(settings.homeassistant.as_ref().and_then(|h| Some((host_of(&h.url)?, "homeassistant".into()))));
    for d in hub.devices().into_iter().filter(|d| d.adapter == "camera") {
        others.extend(hosts(&d).map(|host| (host, d.key.clone())));
    }
    others.iter().any(|(at, who)| plain(at) == plain(host) && who != but)
}
/// The owner connects `who` at this address, anew or for the first time, and vouches for it. If something else is there as
/// well, its certificate stays, and more is learned.
pub fn vouched(hub: &Hub, host: &str, who: &str) {
    let (stays, host) = (shared(hub, host, who), plain(host));
    let mut one = Host { first: Some(Instant::now()), ..Default::default() };
    if let Some(was) = PINS.lock().unwrap().hosts.get(&host).filter(|_| stays) {
        (one.certs, one.proven) = (was.certs.clone(), was.proven.clone());
    }
    let hosts = HashMap::from([(host, one)]);
    match TRIAL.try_with(Trial::clone) {
        Ok(trial) => trial.0.lock().unwrap().hosts = hosts,
        // Settings count at once.
        Err(_) => Trial(Arc::new(Mutex::new(Pins { hosts, changed: false }))).accepted(hub, who),
    }
}
/// `who` is not connected any more.
pub fn left(hub: &Hub, host: &str, who: &str) {
    if !shared(hub, host, who) {
        forget(host);
    }
}
/// This camera is no longer on the hub, or is somewhere else now. While it is still there, nothing changes.
pub fn camera_left(hub: &Hub, d: &Device) {
    hosts(d).for_each(|host| left(hub, &host, ""));
}
/// The device has another address now and has to show there who it is. False: that is the address of somebody else.
pub fn moved(from: &str, to: &str) -> bool {
    let mut pins = PINS.lock().unwrap();
    let (certs, proven) = pins.hosts.get(&plain(from)).map(|h| (h.certs.clone(), h.proven.clone())).unwrap_or_default();
    if pins.hosts.get(&plain(to)).is_some_and(|h| !h.certs.is_empty() && h.certs != certs) {
        return false;
    }
    // One that has never shown a certificate has none to show there either.
    if !certs.is_empty() {
        pins.hosts.insert(plain(to), Host { certs, proven, ..Default::default() });
        pins.changed = true;
    }
    true
}
#[cfg(test)]
pub fn met(host: &str) {
    PINS.lock().unwrap().hosts.insert(host.into(), Host { certs: BTreeSet::from(["x".into()]), ..Default::default() });
}
/// Has it ever spoken TLS?
pub fn knows(host: &str) -> bool {
    let (trial, host) = (TRIAL.try_with(Trial::clone).ok(), plain(host));
    book(trial.as_ref(), &host).hosts.get(&host).is_some_and(|h| !h.certs.is_empty())
}
/// Would somebody else at another address be told apart from it?
pub fn can_tell(host: &str) -> bool {
    PINS.lock().unwrap().hosts.get(&plain(host)).is_some_and(|h| !h.certs.is_empty() && !h.certs.iter().any(|c| c.starts_with('?')))
}
/// Has somebody else answered at this address just now?
pub fn refused(host: &str) -> bool {
    PINS.lock().unwrap().hosts.get(&plain(host)).is_some_and(|h| h.refused.is_some_and(|t| t.elapsed() < Duration::from_secs(120)))
}

#[derive(Debug)]
struct Acquainted {
    ring: Arc<CryptoProvider>,
    public: Arc<WebPkiServerVerifier>,
    trial: Option<Trial>,
}

impl Acquainted {
    /// Does a public authority vouch for this name?
    fn vouched(&self, cert: &CertificateDer, chain: &[CertificateDer], name: &str, now: UnixTime) -> bool {
        // A wildcard stands for any name below it.
        let one = name.strip_prefix("*.").map_or(name.to_string(), |rest| format!("hub.{rest}"));
        ServerName::try_from(one).is_ok_and(|n| self.public.verify_server_cert(cert, chain, &n, &[], now).is_ok())
    }
    /// Only the device itself can be too old to prove its certificate. Anybody could show the certificate of another one and
    /// fail to prove it, which must change nothing for the one it belongs to.
    fn signature(&self, cert: &CertificateDer, checked: Result<HandshakeSignatureValid, Error>) -> Result<HandshakeSignatureValid, Error> {
        let (cert, host) = (digest(cert), ASKED.take().unwrap_or_default());
        let mut pins = book(self.trial.as_ref(), &host);
        let Pins { hosts, changed } = &mut *pins;
        let Some(h) = hosts.get_mut(&host) else { return checked };
        if checked.is_ok() {
            if h.learning() && h.certs.contains(&cert) {
                h.proven.insert(cert);
            }
            return checked;
        }
        let weak = format!("?{cert}");
        if h.learning() && !h.proven.contains(&cert) && h.certs.remove(&cert) {
            h.certs.insert(weak.clone());
            *changed = true;
        }
        if h.certs.contains(&weak) { Ok(HandshakeSignatureValid::assertion()) } else { checked }
    }
}

impl ServerCertVerifier for Acquainted {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer,
        chain: &[CertificateDer],
        name: &ServerName,
        _: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let (host, shown) = (plain(&name.to_str()), digest(cert));
        ASKED.set(Some(host.clone()));
        if is_here(&host) {
            return Ok(ServerCertVerified::assertion());
        }
        let mut pins = book(self.trial.as_ref(), &host);
        let one = pins.hosts.entry(host).or_insert_with(|| Host { first: Some(Instant::now()), ..Default::default() });
        let known = one.certs.contains(&shown) || one.certs.contains(&format!("?{shown}"));
        if known || one.certs.iter().filter_map(|c| c.strip_prefix('=')).any(|n| self.vouched(cert, chain, n, now)) {
            one.refused = None;
            return Ok(ServerCertVerified::assertion());
        }
        if !one.learning() {
            one.refused = Some(Instant::now());
            return Err(Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure));
        }
        let names = webpki::EndEntityCert::try_from(cert).map(|c| c.valid_dns_names().map(String::from).collect::<Vec<_>>()).unwrap_or_default();
        let public = names.into_iter().find(|n| self.vouched(cert, chain, n, now));
        one.certs.insert(public.map_or(shown, |n| format!("={n}")));
        pins.changed = true;
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, said: &[u8], cert: &CertificateDer, by: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        self.signature(cert, verify_tls12_signature(said, cert, by, &self.ring.signature_verification_algorithms))
    }
    fn verify_tls13_signature(&self, said: &[u8], cert: &CertificateDer, by: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        self.signature(cert, verify_tls13_signature(said, cert, by, &self.ring.signature_verification_algorithms))
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.ring.signature_verification_algorithms.supported_schemes()
    }
}

/// TLS to a device at home.
pub fn believing() -> Result<ClientConfig> {
    // The same back end as in main.
    #[allow(deprecated)]
    let ring = Arc::new(rustls::crypto::ring::default_provider());
    let roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let public = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), ring.clone()).build()?;
    let trial = TRIAL.try_with(Trial::clone).ok();
    let config = ClientConfig::builder_with_provider(ring.clone()).with_safe_default_protocol_versions()?;
    Ok(config.dangerous().with_custom_certificate_verifier(Arc::new(Acquainted { ring, public, trial })).with_no_client_auth())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use axum_server::tls_rustls::RustlsConfig;

    /// A device with a certificate of its own at 127.0.0.`last`, which is not taken for a program on this machine.
    pub async fn device(last: u8) -> (String, RustlsConfig) {
        at(last, certificate().await)
    }
    fn at(last: u8, tls: RustlsConfig) -> (String, RustlsConfig) {
        let server = std::net::TcpListener::bind(format!("127.0.0.{last}:0")).unwrap();
        server.set_nonblocking(true).unwrap();
        let url = format!("https://{}/", server.local_addr().unwrap());
        // The smallest picture that a camera may show.
        let app = axum::Router::new().fallback(|| async { vec![255u8, 216, 255, 0, 255, 217] });
        tokio::spawn(axum_server::from_tcp_rustls(server, tls.clone()).unwrap().serve(app.into_make_service()));
        (url, tls)
    }
    pub async fn certificate() -> RustlsConfig {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let own = rcgen::generate_simple_self_signed(vec!["bridge".into()]).unwrap();
        RustlsConfig::from_pem(own.cert.pem().into(), own.signing_key.serialize_pem().into()).await.unwrap()
    }
    /// A new client each time: an open connection would not show the certificate again.
    pub async fn asks(url: &str) -> bool {
        let client = reqwest::Client::builder().tls_backend_preconfigured(believing().unwrap()).build().unwrap();
        client.get(url).send().await.is_ok()
    }
    pub fn learned(host: &str) {
        PINS.lock().unwrap().hosts.get_mut(host).unwrap().first = None;
    }

    #[tokio::test]
    async fn a_device_is_believed_only_with_the_certificate_it_was_connected_with() {
        let (url, tls) = device(71).await;
        assert!(!knows("127.0.0.71") && asks(&url).await && knows("127.0.0.71") && can_tell("127.0.0.71"));
        learned("127.0.0.71");
        assert!(asks(&url).await && !refused("127.0.0.71"));
        // Somebody steps in between, or the device was reset.
        tls.reload_from_config(certificate().await.get_inner());
        assert!(!asks(&url).await && refused("127.0.0.71"));
        // The owner connects it again.
        forget("127.0.0.71");
        assert!(asks(&url).await && !refused("127.0.0.71"));

        // It is known after a restart too.
        let db = Db::memory();
        keep(&db).unwrap();
        assert!(db.get::<HashMap<String, Vec<String>>>("pins").unwrap().unwrap()["127.0.0.71"].len() == 1);
    }

    #[tokio::test]
    async fn a_second_service_at_an_address_does_not_push_out_the_first() {
        let ((first, _), (second, _)) = (device(79).await, device(79).await);
        assert!(asks(&first).await);
        learned("127.0.0.79");
        assert!(!asks(&second).await);
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        hub.db.set("links:a", &serde_json::json!([{"id": "one", "name": "", "answers": {"host": "127.0.0.79"}, "keys": {}}])).unwrap();
        vouched(&hub, "127.0.0.79", "two");
        assert!(asks(&second).await && !refused("127.0.0.79"));
        learned("127.0.0.79");
        assert!(asks(&first).await && asks(&second).await);
        left(&hub, "127.0.0.79", "two");
        assert!(knows("127.0.0.79"));
        left(&hub, "127.0.0.79", "one");
        assert!(!knows("127.0.0.79"), "nobody is left there");
    }

    #[tokio::test]
    async fn a_camera_connected_again_is_believed_only_with_its_new_certificate() {
        let ((url, tls), (other, _), before) = (device(80).await, device(81).await, certificate().await);
        tls.reload_from_config(before.get_inner());
        assert!(asks(&url).await);
        learned("127.0.0.80");
        tls.reload_from_config(certificate().await.get_inner());

        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        hub.add_adapter(Arc::new(crate::adapters::camera::Camera::default()));
        let mut d = serde_json::json!({"id": "cam", "key": "camera:x", "name": "Yard", "kind": "camera", "adapter": "camera", "capabilities": []});
        d["config"] = serde_json::json!({"snapshot": format!("{url}a.jpg")});
        hub.insert_for_test(serde_json::from_value(d.clone()).unwrap());
        d["needs"] = serde_json::json!([{"id": "url", "label": ""}]);
        hub.db.set("pairing:cam", &serde_json::json!({"candidate": d, "config": {}, "answers": {}})).unwrap();
        let connect = async |url: String| hub.reconnect("cam", &serde_json::Map::from_iter([("url".into(), url.into())])).await.unwrap();

        // The next one at this address shows its pictures somewhere else.
        connect(format!("{url}b.jpg")).await;
        assert!(asks(&url).await);
        learned("127.0.0.80");
        tls.reload_from_config(before.get_inner());
        assert!(!asks(&url).await, "that was the old one");

        connect(format!("{other}b.jpg")).await;
        assert!(!knows("127.0.0.80") && knows("127.0.0.81"), "it has moved");
        hub.remove_device("cam").await.unwrap();
        assert!(!knows("127.0.0.81"));
    }

    #[tokio::test]
    async fn a_camera_that_could_not_be_connected_again_is_believed_only_with_its_old_certificate() {
        let ((url, tls), (new, _), own) = (device(82).await, device(83).await, certificate().await);
        tls.reload_from_config(own.get_inner());
        assert!(asks(&url).await);
        learned("127.0.0.82");
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        hub.add_adapter(Arc::new(crate::adapters::camera::Camera::default()));
        let mut d = serde_json::json!({"id": "cam", "key": "camera:x", "name": "Yard", "kind": "camera", "adapter": "camera", "capabilities": []});
        d["config"] = serde_json::json!({"snapshot": format!("{url}a.jpg")});
        hub.insert_for_test(serde_json::from_value(d.clone()).unwrap());
        d["needs"] = serde_json::json!([{"id": "url", "label": ""}]);
        hub.db.set("pairing:cam", &serde_json::json!({"candidate": d, "config": {}, "answers": {}})).unwrap();
        let connect = async |url: &str| hub.reconnect("cam", &serde_json::Map::from_iter([("url".into(), url.into())])).await;

        // Somebody else answers there now, but does not know the ways of any camera.
        tls.reload_from_config(certificate().await.get_inner());
        assert!(connect(&url).await.is_err());
        assert!(!asks(&url).await && refused("127.0.0.82"));
        assert!(connect(&new).await.is_err() && !knows("127.0.0.83"), "nothing stays of a first attempt");

        // Not even while it is tried.
        let trial = Trial::default();
        trial
            .run(async {
                vouched(&hub, "127.0.0.82", "camera:x");
                assert!(asks(&url).await && knows("127.0.0.82"));
            })
            .await;
        assert!(!asks(&url).await);
        trial.accepted(&hub, "camera:x");
        assert!(asks(&url).await && !refused("127.0.0.82"));
        learned("127.0.0.82");
        tls.reload_from_config(own.get_inner());
        assert!(!asks(&url).await, "that was the old one");
    }

    /// Shows the certificate of somebody else without the key that belongs to it.
    #[derive(Debug)]
    struct Impostor(Arc<rustls::sign::CertifiedKey>);
    impl rustls::server::ResolvesServerCert for Impostor {
        fn resolve(&self, _: rustls::server::ClientHello) -> Option<Arc<rustls::sign::CertifiedKey>> {
            Some(self.0.clone())
        }
    }

    #[tokio::test]
    async fn a_certificate_without_proof_at_one_address_still_needs_its_proof_at_another() {
        let own = rcgen::generate_simple_self_signed(vec!["bridge".into()]).unwrap();
        let key = |k: &rcgen::KeyPair| rustls::crypto::ring::sign::any_supported_type(&k.serialize_der().try_into().unwrap()).unwrap();
        let with = |k| {
            let shown = rustls::sign::CertifiedKey::new(vec![own.cert.der().clone()], k);
            #[allow(deprecated)]
            let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()));
            let config = config.with_safe_default_protocol_versions().unwrap().with_no_client_auth();
            RustlsConfig::from_config(Arc::new(config.with_cert_resolver(Arc::new(Impostor(Arc::new(shown))))))
        };
        let forged = with(key(&rcgen::KeyPair::generate().unwrap()));
        let ((bridge, tls), (other, _)) = (at(77, with(key(&own.signing_key))), at(78, forged.clone()));
        assert!(asks(&bridge).await && can_tell("127.0.0.77"));
        // An old device may sign in a way that nobody accepts any more. It is believed, but not told apart from others.
        assert!(asks(&other).await && !can_tell("127.0.0.78"));
        learned("127.0.0.77");
        learned("127.0.0.78");
        assert!(asks(&other).await, "it goes on as it was connected");
        tls.reload_from_config(forged.get_inner());
        assert!(!asks(&bridge).await, "the bridge has proven its certificate before");
        assert!(can_tell("127.0.0.77"));
    }

    #[tokio::test]
    async fn somebody_else_at_the_new_address_is_told_apart() {
        let ((old, tls), (new, there)) = (device(72).await, device(73).await);
        assert!(asks(&old).await);
        assert!(moved("127.0.0.72", "127.0.0.73"));
        assert_eq!(PINS.lock().unwrap().hosts["127.0.0.73"].proven.len(), 1, "what was proven once stays so");
        assert!(!asks(&new).await);
        there.reload_from_config(tls.get_inner());
        assert!(asks(&new).await);
        // One that never showed a certificate leaves the new address free for the first one there.
        PINS.lock().unwrap().hosts.insert("127.0.0.75".into(), Host::default());
        assert!(moved("127.0.0.75", "127.0.0.76") && !knows("127.0.0.76"));
        // Nor does it push out who lives at an address already, or lose the need for a proof that it has given.
        let (other, _) = device(74).await;
        assert!(asks(&other).await && !moved("127.0.0.72", "127.0.0.74") && !moved("127.0.0.99", "127.0.0.74") && asks(&other).await);
        let shown = PINS.lock().unwrap().hosts["127.0.0.74"].certs.first().unwrap().clone();
        assert!(PINS.lock().unwrap().hosts["127.0.0.74"].proven.contains(&shown));
    }
}

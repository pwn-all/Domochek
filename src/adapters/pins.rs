//! Devices at home sign their own certificates, so nobody can vouch for them. As SSH does, the hub remembers the one a device
//! shows when it is connected, and later believes no other: whoever steps in between gets neither passwords nor commands.

use crate::db::Db;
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
    collections::{BTreeSet, HashMap},
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};

pub const CHANGED: &str = "This device shows another certificate than before. If you have replaced, reset or updated it, connect it again.";

/// A device may have several certificates, on several ports: what it shows this long after the first contact belongs to it.
const LEARNING: Duration = Duration::from_secs(60);

#[derive(Default)]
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

#[derive(Default)]
struct Pins {
    hosts: HashMap<String, Host>,
    changed: bool,
}
static PINS: LazyLock<Mutex<Pins>> = LazyLock::new(Mutex::default);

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
    PINS.lock().unwrap().hosts = stored.into_iter().map(|(h, certs)| (h, Host { certs, ..Default::default() })).collect();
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
/// The owner connects this address anew, or not any more.
pub fn forget(host: &str) {
    let mut pins = PINS.lock().unwrap();
    pins.changed |= pins.hosts.remove(&plain(host)).is_some();
}
/// The device has another address now and has to show there who it is. False: that is the address of somebody else.
pub fn moved(from: &str, to: &str) -> bool {
    let mut pins = PINS.lock().unwrap();
    let certs = pins.hosts.get(&plain(from)).map(|h| h.certs.clone()).unwrap_or_default();
    if pins.hosts.get(&plain(to)).is_some_and(|h| !h.certs.is_empty() && h.certs != certs) {
        return false;
    }
    pins.hosts.insert(plain(to), Host { certs, ..Default::default() });
    pins.changed = true;
    true
}
/// Has it ever spoken TLS?
pub fn knows(host: &str) -> bool {
    PINS.lock().unwrap().hosts.get(&plain(host)).is_some_and(|h| !h.certs.is_empty())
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
}

impl Acquainted {
    /// Does a public authority vouch for this name?
    fn vouched(&self, cert: &CertificateDer, chain: &[CertificateDer], name: &str, now: UnixTime) -> bool {
        // A wildcard stands for any name below it.
        let one = name.strip_prefix("*.").map_or(name.to_string(), |rest| format!("hub.{rest}"));
        ServerName::try_from(one).is_ok_and(|n| self.public.verify_server_cert(cert, chain, &n, &[], now).is_ok())
    }
    fn signature(&self, cert: &CertificateDer, checked: Result<HandshakeSignatureValid, Error>) -> Result<HandshakeSignatureValid, Error> {
        let (cert, mut pins) = (digest(cert), PINS.lock().unwrap());
        if checked.is_ok() {
            for h in pins.hosts.values_mut().filter(|h| h.learning() && h.certs.contains(&cert)) {
                h.proven.insert(cert.clone());
            }
        }
        checked.or_else(|e| {
            let weak = format!("?{cert}");
            let old = pins.hosts.values().any(|h| h.certs.contains(&weak));
            let new = pins.hosts.values_mut().find(|h| h.learning() && h.certs.contains(&cert) && !h.proven.contains(&cert)).map(|h| {
                h.certs.remove(&cert);
                h.certs.insert(weak);
            });
            pins.changed |= new.is_some();
            if old || new.is_some() { Ok(HandshakeSignatureValid::assertion()) } else { Err(e) }
        })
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
        if is_here(&host) {
            return Ok(ServerCertVerified::assertion());
        }
        let mut pins = PINS.lock().unwrap();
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
    let config = ClientConfig::builder_with_provider(ring.clone()).with_safe_default_protocol_versions()?;
    Ok(config.dangerous().with_custom_certificate_verifier(Arc::new(Acquainted { ring, public })).with_no_client_auth())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum_server::tls_rustls::RustlsConfig;

    /// A device with a certificate of its own at 127.0.0.`last`, which is not taken for a program on this machine.
    async fn device(last: u8) -> (String, RustlsConfig) {
        let tls = certificate().await;
        let server = std::net::TcpListener::bind(format!("127.0.0.{last}:0")).unwrap();
        server.set_nonblocking(true).unwrap();
        let url = format!("https://{}/", server.local_addr().unwrap());
        let app = axum::Router::new().fallback(|| async { "hello" });
        tokio::spawn(axum_server::from_tcp_rustls(server, tls.clone()).unwrap().serve(app.into_make_service()));
        (url, tls)
    }
    async fn certificate() -> RustlsConfig {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let own = rcgen::generate_simple_self_signed(vec!["bridge".into()]).unwrap();
        RustlsConfig::from_pem(own.cert.pem().into(), own.signing_key.serialize_pem().into()).await.unwrap()
    }
    /// A new client each time: an open connection would not show the certificate again.
    async fn asks(url: &str) -> bool {
        let client = reqwest::Client::builder().tls_backend_preconfigured(believing().unwrap()).build().unwrap();
        client.get(url).send().await.is_ok()
    }
    fn learned(host: &str) {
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
    async fn somebody_else_at_the_new_address_is_told_apart() {
        let ((old, tls), (new, there)) = (device(72).await, device(73).await);
        assert!(asks(&old).await);
        assert!(moved("127.0.0.72", "127.0.0.73"));
        assert!(!asks(&new).await);
        there.reload_from_config(tls.get_inner());
        assert!(asks(&new).await);
        // Nor does it push out who lives at an address already, or lose the need for a proof that it has given.
        let (other, _) = device(74).await;
        assert!(asks(&other).await && !moved("127.0.0.72", "127.0.0.74") && !moved("127.0.0.99", "127.0.0.74") && asks(&other).await);
        let shown = PINS.lock().unwrap().hosts["127.0.0.74"].certs.first().unwrap().clone();
        assert!(PINS.lock().unwrap().hosts["127.0.0.74"].proven.contains(&shown));
    }
}

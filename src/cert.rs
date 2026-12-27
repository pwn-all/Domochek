//! A certificate that every device accepts without installing anything. Let's Encrypt signs a name that belongs to the
//! owner and leads to the hub's address at home. The proof goes through DNS, so nothing on the internet has to reach the
//! hub. `domochek.local` keeps the certificate of the hub's own authority: no public one may sign such names.

use crate::{
    hub::{Hub, now_ms},
    net,
};
use anyhow::{Context, Result, bail, ensure};
use axum::{
    body::Bytes,
    http::{Request, Response},
};
use instant_acme::{
    Account, AccountCredentials, AuthorizationStatus, BodyWrapper, BytesResponse, ChallengeType, HttpClient, Identifier, LetsEncrypt, NewAccount,
    NewOrder, OrderStatus, RetryPolicy,
};
use rustls::{
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    server::{ClientHello, ResolvesServerCert},
    sign::CertifiedKey,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    net::IpAddr,
    pin::Pin,
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};

const KEY: &str = "certificate";
const DAY: i64 = 86_400_000;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dns {
    DuckDns,
    Cloudflare,
}

#[derive(Clone, Serialize, Deserialize)]
struct Stored {
    name: String,
    dns: Dns,
    token: String,
    /// Where the name leads now.
    address: Option<IpAddr>,
    /// The account at Let's Encrypt: a key and a number, no name and no mail address.
    account: Option<Value>,
    chain: String,
    key: String,
    /// Unix ms: the days it counts, and when it was last tried to get a new one.
    from: i64,
    until: i64,
    tried: i64,
    error: String,
}
impl Stored {
    fn is_there(&self) -> bool {
        !self.chain.is_empty()
    }
    /// Let's Encrypt is making them shorter (90 days, 64 from February 2027, then 45), so it goes by share, not by days.
    fn is_due(&self, now: i64) -> bool {
        now - self.from > (self.until - self.from) / 3 * 2 && !(0..=DAY / 6 * 5).contains(&(now - self.tried))
    }
}

/// What the owner asks for.
#[derive(Deserialize)]
pub struct Wish {
    name: String,
    dns: Dns,
    token: String,
    /// The terms of Let's Encrypt.
    terms: bool,
}

pub struct Certificate {
    hub: Arc<Hub>,
    own: RwLock<Option<Arc<CertifiedKey>>>,
    public: RwLock<Option<(String, Arc<CertifiedKey>)>>,
    /// What is being done right now.
    step: Mutex<Option<&'static str>>,
}
impl std::fmt::Debug for Certificate {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Certificate")
    }
}

/// A program asks for the hub under a name, and gets the certificate that belongs to it.
impl ResolvesServerCert for Certificate {
    fn resolve(&self, hello: ClientHello) -> Option<Arc<CertifiedKey>> {
        self.of(hello.server_name())
    }
}

impl Certificate {
    pub fn new(hub: Arc<Hub>) -> Arc<Self> {
        let new = Self { hub, own: Default::default(), public: Default::default(), step: Default::default() };
        if let Some(s) = new.stored().filter(Stored::is_there)
            && let Err(e) = new.wear(&s)
        {
            tracing::error!("the certificate for {}: {e:#}", s.name);
        }
        Arc::new(new)
    }

    pub fn set_own(&self, chain: &str, key: &str) -> Result<()> {
        *self.own.write().unwrap() = Some(certified(chain, key)?);
        Ok(())
    }
    fn wear(&self, s: &Stored) -> Result<()> {
        *self.public.write().unwrap() = Some((s.name.clone(), certified(&s.chain, &s.key)?));
        Ok(())
    }
    fn of(&self, name: Option<&str>) -> Option<Arc<CertifiedKey>> {
        let public = self.public.read().unwrap();
        let fits = public.as_ref().filter(|(n, _)| name.is_some_and(|asked| asked.eq_ignore_ascii_case(n)));
        fits.map(|(_, key)| key.clone()).or_else(|| self.own.read().unwrap().clone())
    }

    /// The public name, once there is a certificate for it.
    pub fn name(&self) -> Option<String> {
        self.public.read().unwrap().as_ref().map(|(n, _)| n.clone())
    }
    /// Is the hub called by its public name? `host` may carry a port.
    pub fn is_called(&self, host: &str) -> bool {
        let asked = host.split(':').next().unwrap_or_default().trim_end_matches('.');
        self.public.read().unwrap().as_ref().is_some_and(|(n, _)| asked.eq_ignore_ascii_case(n))
    }

    fn stored(&self) -> Option<Stored> {
        self.hub.db.get::<Option<Stored>>(KEY).inspect_err(|e| tracing::error!("the certificate cannot be read: {e:#}")).ok().flatten().flatten()
    }

    /// Another name counts only once it has its own certificate. Until then, also over a restart, the hub goes on under the old one.
    fn save(&self, s: &Stored) -> Result<()> {
        let old = self.stored().filter(|o| o.is_there() && !s.is_there());
        self.hub.db.set(KEY, &old.map_or_else(|| s.clone(), |o| Stored { account: s.account.clone(), error: s.error.clone(), ..o }))
    }

    /// For the administrator. The key of the DNS service never leaves the hub.
    pub async fn shown(&self) -> Value {
        let address = address();
        // On a rented server the address is not one of a home.
        let home = address.is_some_and(net::at_home);
        // First whether it is still busy: what is stored after that is the outcome.
        let step = *self.step.lock().unwrap();
        let Some(s) = self.stored() else { return json!({ "address": address, "home": home, "step": step }) };
        // Many routers hide names that lead into the home network. The hub asks the same router as everybody else.
        let found = tokio::time::timeout(Duration::from_secs(3), tokio::net::lookup_host((s.name.as_str(), 443))).await;
        let found = found.is_ok_and(|all| all.is_ok_and(|mut all| all.any(|a| Some(a.ip()) == s.address)));
        json!({ "name": s.name, "dns": s.dns, "address": address, "home": home, "until": s.is_there().then_some(s.until), "found": found,
            "error": s.error, "step": step })
    }

    /// Checks the wish and starts; how it goes can be asked for with `shown`.
    pub fn request(self: &Arc<Self>, wish: Wish) -> Result<()> {
        ensure!(wish.terms, "Let's Encrypt gives certificates only to those who accept its terms");
        let name = checked(&wish.name, wish.dns)?;
        let old = self.stored();
        let known = old.as_ref().filter(|o| o.dns == wish.dns && (wish.dns == Dns::Cloudflare || o.name == name));
        let token = match wish.token.trim() {
            "" => known.map(|o| o.token.clone()).context("enter the key of the DNS service")?,
            t => t.to_string(),
        };
        ensure!(token.len() <= 200 && token.chars().all(|c| c.is_ascii_graphic()), "this is not a key of the DNS service");
        let busy = self.begin("address")?;
        let account = old.as_ref().and_then(|o| o.account.clone());
        let mut s = match old {
            // A new key for the same name: what is there stays in use meanwhile.
            Some(o) if o.name == name => Stored { dns: wish.dns, token, error: String::new(), ..o },
            _ => Stored {
                name,
                dns: wish.dns,
                token,
                address: None,
                account,
                chain: "".into(),
                key: "".into(),
                from: 0,
                until: 0,
                tried: 0,
                error: "".into(),
            },
        };
        self.save(&s)?;
        tokio::spawn(async move {
            busy.0.attempt(&mut s).await;
        });
        Ok(())
    }

    /// Forgets the name, its key and the certificate, and lets the name lead nowhere.
    pub async fn forget(self: &Arc<Self>) -> Result<()> {
        let _busy = self.begin("address")?;
        let Some(s) = self.stored() else { return Ok(()) };
        self.hub.db.set(KEY, &Value::Null)?;
        *self.public.write().unwrap() = None;
        if let Err(e) = (Service { http: &self.hub.http, s: &s }).leave().await {
            tracing::warn!("{} still leads to the hub: {e:#}", s.name);
        }
        Ok(())
    }

    /// Follows the hub to a new address, and gets a new certificate in time.
    pub async fn keep(self: Arc<Self>) {
        tokio::time::sleep(Duration::from_secs(60)).await;
        loop {
            // After a power cut the router may give out another address minutes after the hub is back.
            let mut wait = 60;
            if let Some(mut s) = self.stored().filter(Stored::is_there)
                && let (due, moved) = (s.is_due(now_ms()), address().is_some_and(|now| s.address != Some(now)))
                && (due || moved)
                && let Ok(busy) = self.begin("address")
            {
                if due {
                    busy.0.attempt(&mut s).await;
                    if !s.error.is_empty() && s.until - now_ms() < 10 * DAY {
                        self.hub.notify("warning", "The certificate could not be renewed", &s.error);
                    }
                } else if let Err(e) = busy.0.point(&mut s).await.and_then(|()| self.hub.db.set(KEY, &s)) {
                    tracing::warn!("{} still leads to the old address: {e:#}", s.name);
                    wait = 600;
                }
            }
            tokio::time::sleep(Duration::from_secs(wait)).await;
        }
    }

    fn begin(self: &Arc<Self>, step: &'static str) -> Result<Busy> {
        let mut now = self.step.lock().unwrap();
        ensure!(now.is_none(), "the hub is already getting a certificate");
        *now = Some(step);
        Ok(Busy(self.clone()))
    }

    async fn attempt(&self, s: &mut Stored) {
        s.tried = now_ms();
        let done = tokio::time::timeout(Duration::from_secs(900), self.obtain(s)).await;
        let done = done.unwrap_or_else(|_| Err(anyhow::anyhow!("Let's Encrypt did not answer in time")));
        s.error = match done.and_then(|()| self.wear(s)) {
            Ok(()) => String::new(),
            Err(e) => {
                tracing::warn!("no certificate for {}: {e:#}", s.name);
                match e.downcast_ref::<instant_acme::Error>() {
                    Some(instant_acme::Error::Api(why)) => format!("Let's Encrypt refuses: {why}"),
                    Some(_) => "Let's Encrypt cannot be reached".into(),
                    None => e.to_string(),
                }
            }
        };
        if let Err(e) = self.save(s) {
            tracing::error!("the certificate cannot be saved: {e:#}");
        }
    }

    async fn point(&self, s: &mut Stored) -> Result<()> {
        let ip = address().context("the hub has no address in the home network")?;
        Service { http: &self.hub.http, s }.point(ip).await?;
        s.address = Some(ip);
        Ok(())
    }

    async fn obtain(&self, s: &mut Stored) -> Result<()> {
        self.point(s).await?;
        *self.step.lock().unwrap() = Some("order");
        let known = s.account.clone().map(serde_json::from_value::<AccountCredentials>).transpose()?;
        let account = match known {
            Some(c) => authority()?.from_credentials(c).await?,
            None => {
                let who = NewAccount { contact: &[], terms_of_service_agreed: true, only_return_existing: false };
                let directory = outside("DOMOCHEK_TEST_ACME", LetsEncrypt::Production.url());
                let (account, credentials) = authority()?.create(&who, directory, None).await?;
                s.account = Some(serde_json::to_value(credentials)?);
                self.save(s)?;
                account
            }
        };
        // The servers of a DNS service learn a new entry within seconds, now and then within minutes.
        let short = Duration::from_secs(outside("DOMOCHEK_TEST_WAIT", "30").parse()?);
        if let Err(e) = self.order(&account, s, short).await {
            tracing::info!("the certificate for {}: {e:#}; once more, with patience", s.name);
            self.order(&account, s, short * 5).await?;
        }
        Ok(())
    }

    async fn order(&self, account: &Account, s: &mut Stored, wait: Duration) -> Result<()> {
        let patient = RetryPolicy::new().initial_delay(Duration::from_secs(1)).backoff(1.5).timeout(Duration::from_secs(90));
        let service = Service { http: &self.hub.http, s };
        *self.step.lock().unwrap() = Some("order");
        let mut order = account.new_order(&NewOrder::new(&[Identifier::Dns(s.name.clone())])).await?;
        let mut entry = None;
        let proven = async {
            // One name, one proof.
            let mut all = order.authorizations();
            let mut one = all.next().await.context("Let's Encrypt offers no proof through DNS")??;
            if one.status != AuthorizationStatus::Valid {
                let mut challenge = one.challenge(ChallengeType::Dns01).context("Let's Encrypt offers no proof through DNS")?;
                *self.step.lock().unwrap() = Some("proof");
                entry = Some(service.prove(&challenge.key_authorization().dns_value()).await?);
                tokio::time::sleep(wait).await;
                challenge.set_ready().await?;
            }
            // Until the authority has made up its mind the entry has to stay.
            anyhow::Ok(order.poll_ready(&patient).await?)
        };
        let proven = proven.await;
        if let Some(entry) = entry
            && let Err(e) = service.tidy(&entry).await
        {
            tracing::warn!("an old proof stays in the DNS: {e:#}");
        }
        ensure!(proven? == OrderStatus::Ready, "Let's Encrypt did not find the proof in the DNS");
        *self.step.lock().unwrap() = Some("order");
        let key = order.finalize().await?;
        let chain = order.poll_certificate(&patient).await?;
        certified(&chain, &key)?;
        let (from, until) = days(&chain)?;
        (s.key, s.chain, s.from, s.until) = (key, chain, from, until);
        Ok(())
    }
}

/// Only one at a time; the next may begin when this is dropped.
struct Busy(Arc<Certificate>);
impl Drop for Busy {
    fn drop(&mut self) {
        *self.0.step.lock().unwrap() = None;
    }
}

fn address() -> Option<IpAddr> {
    // Not that of a bridge between containers, which is all that is left while the network is down.
    net::routed().into_iter().find(IpAddr::is_ipv4)
}

/// A server on the internet. Only a debug build can be sent to another one, for a trial without real accounts.
fn outside(var: &str, real: &str) -> String {
    std::env::var(var).ok().filter(|_| cfg!(debug_assertions)).unwrap_or_else(|| real.into())
}
/// Let's Encrypt is asked through a client of the hub: the library's own one cannot check certificates on Android.
struct Ask(reqwest::Client);
impl HttpClient for Ask {
    fn request(&self, req: Request<BodyWrapper<Bytes>>) -> Pin<Box<dyn Future<Output = Result<BytesResponse, instant_acme::Error>> + Send>> {
        let (http, req) = (self.0.clone(), req.map(reqwest::Body::wrap));
        let said = async move { http.execute(req.try_into()?).await };
        Box::pin(async { said.await.map(|r| Response::<reqwest::Body>::from(r).into()).map_err(|e| instant_acme::Error::Other(Box::new(e))) })
    }
}
fn authority() -> Result<instant_acme::AccountBuilder> {
    let client = match outside("DOMOCHEK_TEST_ACME_ROOT", "").as_str() {
        "" => net::client(),
        root => reqwest::Client::builder().tls_certs_only([reqwest::Certificate::from_pem(&std::fs::read(root)?)?]),
    };
    Ok(Account::builder_with_http(Box::new(Ask(client.https_only(true).redirect(crate::hub::on_the_same_server()).timeout(TRY).build()?))))
}

fn certified(chain: &str, key: &str) -> Result<Arc<CertifiedKey>> {
    let chain = CertificateDer::pem_slice_iter(chain.as_bytes()).collect::<Result<Vec<_>, _>>()?;
    let key = PrivateKeyDer::from_pem_slice(key.as_bytes())?;
    #[allow(deprecated)]
    Ok(Arc::new(CertifiedKey::from_der(chain, key, &rustls::crypto::ring::default_provider())?))
}

/// From when until when a certificate counts, in Unix ms.
fn days(chain: &str) -> Result<(i64, i64)> {
    let der = CertificateDer::from_pem_slice(chain.as_bytes())?;
    let (_, cert) = x509_parser::parse_x509_certificate(&der)?;
    let v = cert.validity();
    Ok((v.not_before.timestamp() * 1000, v.not_after.timestamp() * 1000))
}

fn checked(name: &str, dns: Dns) -> Result<String> {
    let mut name = name.trim().trim_end_matches('.').to_ascii_lowercase();
    if dns == Dns::DuckDns && !name.contains('.') {
        name += ".duckdns.org";
    }
    let labels: Vec<&str> = name.split('.').collect();
    let good = |l: &&str| {
        !l.is_empty() && l.len() < 64 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    ensure!(name.len() <= 200 && labels.len() > 1 && labels.iter().all(good), "enter a name such as home.example.org");
    let fits = match dns {
        Dns::DuckDns => labels.len() == 3 && name.ends_with(".duckdns.org"),
        Dns::Cloudflare => !["local", "lan", "home", "internal", "arpa", "localdomain"].contains(&labels[labels.len() - 1]),
    };
    ensure!(fits, "this service does not look after such a name");
    Ok(name)
}

/// The service that answers where the name leads, with the key the owner has made there.
struct Service<'a> {
    http: &'a reqwest::Client,
    s: &'a Stored,
}
const TRY: Duration = Duration::from_secs(20);
impl Service<'_> {
    async fn duck(&self, more: &[(&str, &str)]) -> Result<()> {
        let sub = self.s.name.trim_end_matches(".duckdns.org");
        let url = outside("DOMOCHEK_TEST_DUCKDNS", "https://www.duckdns.org") + "/update";
        // The address carries the key, so it stays out of every message.
        let res = self.http.get(url).query(&[("domains", sub), ("token", &self.s.token)]).query(more).timeout(TRY).send().await;
        let said = res.map_err(|e| e.without_url()).context("DuckDNS cannot be reached")?.text().await.map_err(|e| e.without_url())?;
        ensure!(said.trim_start().starts_with("OK"), "DuckDNS does not know this name with this key");
        Ok(())
    }

    async fn cloud(&self, method: reqwest::Method, path: &str, query: &[(&str, &str)], body: Option<Value>) -> Result<Value> {
        let url = outside("DOMOCHEK_TEST_CLOUDFLARE", "https://api.cloudflare.com") + "/client/v4" + path;
        let mut ask = self.http.request(method, url).query(query).bearer_auth(&self.s.token).timeout(TRY);
        if let Some(b) = body {
            ask = ask.json(&b);
        }
        let mut said: Value = ask.send().await.context("Cloudflare cannot be reached")?.json().await.context("Cloudflare cannot be reached")?;
        if said["success"] != true {
            tracing::warn!("Cloudflare: {}", said["errors"]);
            bail!("Cloudflare refuses this key. It needs the right to edit the DNS of this domain");
        }
        Ok(said["result"].take())
    }
    /// The domain this name belongs to: `example.org` for `hub.home.example.org`.
    async fn zone(&self) -> Result<String> {
        let mut rest = self.s.name.as_str();
        while rest.contains('.') {
            let found = self.cloud(reqwest::Method::GET, "/zones", &[("name", rest)], None).await?;
            if let Some(id) = found[0]["id"].as_str().filter(|id| id.bytes().all(|b| b.is_ascii_alphanumeric())) {
                return Ok(format!("/zones/{id}/dns_records"));
            }
            rest = rest.split_once('.').map_or("", |(_, r)| r);
        }
        bail!("Cloudflare does not look after this domain, or the key is for another one")
    }

    /// Lets the name lead to the hub.
    async fn point(&self, ip: IpAddr) -> Result<()> {
        let text = ip.to_string();
        if self.s.dns == Dns::DuckDns {
            return self.duck(&[("ip", &text)]).await;
        }
        let zone = self.zone().await?;
        let known = self.cloud(reqwest::Method::GET, &zone, &[("name", &self.s.name)], None).await?;
        let mut own = None;
        for r in known.as_array().into_iter().flatten() {
            let leads = r["content"].as_str().and_then(|c| c.parse::<IpAddr>().ok());
            match r["type"].as_str() {
                Some("A") if own.is_none() && leads.is_some_and(|a| net::at_home(a) || a == ip || Some(a) == self.s.address) => {
                    own = r["id"].as_str()
                }
                // Somebody's website, for example.
                Some("A" | "AAAA" | "CNAME") => bail!("this name already leads somewhere else; take one of its own, such as home.example.org"),
                _ => {}
            }
        }
        let body = json!({ "type": "A", "name": self.s.name, "content": text, "ttl": 60, "proxied": false });
        let (method, path) = own.map_or((reqwest::Method::POST, zone.clone()), |id| (reqwest::Method::PATCH, format!("{zone}/{id}")));
        self.cloud(method, &path, &[], Some(body)).await?;
        Ok(())
    }

    /// Writes the proof into the DNS and returns what `tidy` needs to take it away.
    async fn prove(&self, proof: &str) -> Result<String> {
        if self.s.dns == Dns::DuckDns {
            self.duck(&[("txt", proof)]).await?;
            return Ok(proof.into());
        }
        let zone = self.zone().await?;
        let body = json!({ "type": "TXT", "name": format!("_acme-challenge.{}", self.s.name), "content": format!("\"{proof}\""), "ttl": 60 });
        let made = self.cloud(reqwest::Method::POST, &zone, &[], Some(body)).await?;
        Ok(format!("{zone}/{}", made["id"].as_str().context("Cloudflare cannot be reached")?))
    }
    async fn tidy(&self, entry: &str) -> Result<()> {
        match self.s.dns {
            Dns::DuckDns => self.duck(&[("txt", entry), ("clear", "true")]).await,
            Dns::Cloudflare => self.cloud(reqwest::Method::DELETE, entry, &[], None).await.map(drop),
        }
    }

    async fn leave(&self) -> Result<()> {
        if self.s.dns == Dns::DuckDns {
            return self.duck(&[("clear", "true")]).await;
        }
        let zone = self.zone().await?;
        let known = self.cloud(reqwest::Method::GET, &zone, &[("name", &self.s.name), ("type", "A")], None).await?;
        for r in known.as_array().into_iter().flatten() {
            if let (Some(id), true) = (r["id"].as_str(), r["content"].as_str() == self.s.address.map(|a| a.to_string()).as_deref()) {
                self.cloud(reqwest::Method::DELETE, &format!("{zone}/{id}"), &[], None).await?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, extract::Request, routing::any};

    #[tokio::test]
    async fn the_authority_gets_whole_questions_and_its_answers_come_back() {
        // Boulder refuses a question that does not say how long it is.
        let app = Router::new().route(
            "/order",
            any(|req: Request| async move {
                let (length, kind) = (req.headers()["content-length"].clone(), req.headers()["content-type"].clone());
                let body = axum::body::to_bytes(req.into_body(), 99).await.unwrap();
                (axum::http::StatusCode::CREATED, [("replay-nonce", length), ("location", kind)], body)
            }),
        );
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/order", server.local_addr().unwrap());
        tokio::spawn(async { axum::serve(server, app).await.unwrap() });
        let req = axum::http::Request::post(url).header("content-type", "application/jose+json").body(BodyWrapper::from(b"{\"a\":1}".to_vec()));
        let mut said = Ask(reqwest::Client::new()).request(req.unwrap()).await.unwrap();
        let header = |name: &str| said.parts.headers[name].to_str().unwrap().to_string();
        assert_eq!((said.parts.status.as_u16(), header("replay-nonce"), header("location")), (201, "7".into(), "application/jose+json".into()));
        assert_eq!(&said.body.into_bytes().await.unwrap()[..], b"{\"a\":1}");
    }

    #[test]
    fn names_are_checked() {
        let duck = |n| checked(n, Dns::DuckDns).ok();
        assert_eq!((duck(" MyHouse "), duck("myhouse.duckdns.org.")), (Some("myhouse.duckdns.org".into()), Some("myhouse.duckdns.org".into())));
        assert!(["", "a.b.duckdns.org", "example.org", "my_house", "-a", "a&ip=1.2.3.4"].into_iter().all(|n| duck(n).is_none()));
        let cloud = |n| checked(n, Dns::Cloudflare).ok();
        assert_eq!(cloud("Hub.Example.org"), Some("hub.example.org".into()));
        assert!(["example", "domochek.local", "hub..org", "192.168.1.5/x"].into_iter().all(|n| cloud(n).is_none()));
    }

    fn stored(dns: Dns, name: &str) -> Stored {
        let empty = String::new;
        Stored {
            name: name.into(),
            dns,
            token: "s3cret".into(),
            address: None,
            account: None,
            chain: empty(),
            key: empty(),
            from: 0,
            until: 90 * DAY,
            tried: 0,
            error: empty(),
        }
    }

    #[test]
    fn it_is_renewed_after_two_thirds_and_once_a_day() {
        let mut s = stored(Dns::DuckDns, "a.duckdns.org");
        assert!(!s.is_due(59 * DAY) && s.is_due(61 * DAY));
        s.tried = 61 * DAY;
        assert!(!s.is_due(61 * DAY + DAY / 2) && s.is_due(62 * DAY));
        s.tried = 999 * DAY;
        assert!(s.is_due(61 * DAY), "tried by a clock that was wrong");
    }

    #[test]
    fn a_new_name_counts_once_it_has_its_certificate() {
        let c = Certificate::new(Hub::new(crate::db::Db::memory(), std::env::temp_dir()).unwrap());
        let known = || c.stored().map(|s| (s.name, s.error)).unwrap();
        let old = Stored { chain: "a chain".into(), ..stored(Dns::DuckDns, "old.duckdns.org") };
        c.save(&stored(Dns::DuckDns, "first.duckdns.org")).unwrap();
        c.save(&old).unwrap();
        // This is what a restart in the middle of it finds.
        c.save(&Stored { error: "no".into(), ..stored(Dns::DuckDns, "new.duckdns.org") }).unwrap();
        assert_eq!(known(), ("old.duckdns.org".into(), "no".into()));
        c.save(&Stored { chain: "another".into(), ..stored(Dns::DuckDns, "new.duckdns.org") }).unwrap();
        assert_eq!(known(), ("new.duckdns.org".into(), String::new()));
    }

    #[test]
    fn each_name_has_its_own_certificate() {
        let hub = Hub::new(crate::db::Db::memory(), std::env::temp_dir()).unwrap();
        let made =
            |name: &str| rcgen::generate_simple_self_signed([name.to_string()]).map(|c| (c.cert.pem(), c.signing_key.serialize_pem())).unwrap();
        let ((own, own_key), (public, public_key)) = (made("domochek.local"), made("hub.example.org"));
        hub.db.set(KEY, &Stored { chain: public.clone(), key: public_key, ..stored(Dns::Cloudflare, "hub.example.org") }).unwrap();
        let c = Certificate::new(hub.clone());
        c.set_own(&own, &own_key).unwrap();
        let shown = |name| c.of(name).unwrap().cert[0].clone();
        let der = |pem: &str| CertificateDer::from_pem_slice(pem.as_bytes()).unwrap();
        assert_eq!(shown(Some("Hub.example.org")), der(&public));
        assert!([None, Some("domochek.local"), Some("example.org")].into_iter().all(|n| shown(n) == der(&own)));
        assert!(c.is_called("hub.example.org:8443") && !c.is_called("evil.example") && !c.is_called("hub.example.org.evil.example"));
        assert!(days(&public).unwrap().1 > now_ms());
    }

    #[tokio::test]
    async fn a_name_that_gets_no_certificate_does_not_take_away_the_old_one() {
        let hub = Hub::new(crate::db::Db::memory(), std::env::temp_dir()).unwrap();
        let made = rcgen::generate_simple_self_signed(["old.duckdns.org".to_string()]).unwrap();
        let old = Stored { chain: made.cert.pem(), key: made.signing_key.serialize_pem(), ..stored(Dns::DuckDns, "old.duckdns.org") };
        hub.db.set(KEY, &old).unwrap();
        // Nobody is at home there. Only this test speaks to DuckDNS.
        unsafe { std::env::set_var("DOMOCHEK_TEST_DUCKDNS", "http://127.0.0.1:9") };
        let c = Certificate::new(hub);
        c.request(Wish { name: "new".into(), dns: Dns::DuckDns, token: "other".into(), terms: true }).unwrap();
        while c.step.lock().unwrap().is_some() {
            assert!(c.is_called("old.duckdns.org"));
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let now = c.stored().unwrap();
        assert_eq!((&*now.name, &*now.token, now.is_there(), now.error.is_empty()), ("old.duckdns.org", "s3cret", true, false));
        assert!(c.is_called("old.duckdns.org"));
    }

    /// Cloudflare with a website under `www` and the hub's old address under `hub`; it writes down what it is told.
    #[tokio::test]
    async fn a_name_that_leads_elsewhere_is_left_alone() {
        let told: Arc<Mutex<Vec<String>>> = Default::default();
        let log = told.clone();
        let answer = async move |req: Request| {
            let (method, uri) = (req.method().to_string(), req.uri().to_string());
            if req.headers()["authorization"] != "Bearer s3cret" {
                return Json(json!({ "success": false, "errors": ["no"] }));
            }
            if method != "GET" {
                log.lock().unwrap().push(format!("{method} {uri}"));
            }
            let record = |ip: &str| json!([{ "id": "r1", "type": "A", "content": ip }]);
            let result = match uri.split_once("name=").map(|(_, n)| n) {
                Some("example.org") if uri.contains("/zones?") => json!([{ "id": "z1" }]),
                Some("www.example.org") if uri.contains("dns_records") => record("93.184.215.14"),
                Some("hub.example.org") if uri.contains("dns_records") => record("192.168.1.4"),
                _ if method == "GET" => json!([]),
                _ => json!({ "id": "r2" }),
            };
            Json(json!({ "success": true, "result": result }))
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        // Only this test speaks to Cloudflare.
        unsafe { std::env::set_var("DOMOCHEK_TEST_CLOUDFLARE", format!("http://{}", listener.local_addr().unwrap())) };
        tokio::spawn(async move { axum::serve(listener, Router::new().fallback(any(answer))).await });
        let (http, ip) = (reqwest::Client::new(), "192.168.1.5".parse().unwrap());
        let ask = async |s: &Stored| Service { http: &http, s }.point(ip).await.map_err(|e| e.to_string());

        assert!(ask(&stored(Dns::Cloudflare, "www.example.org")).await.unwrap_err().contains("somewhere else"));
        assert!(ask(&stored(Dns::Cloudflare, "hub.other.net")).await.unwrap_err().contains("does not look after"));
        assert!(ask(&Stored { token: "wrong".into(), ..stored(Dns::Cloudflare, "hub.example.org") }).await.unwrap_err().contains("refuses this key"));
        assert!(told.lock().unwrap().is_empty(), "nothing was changed");
        ask(&stored(Dns::Cloudflare, "hub.example.org")).await.unwrap();
        ask(&stored(Dns::Cloudflare, "new.example.org")).await.unwrap();
        let s = stored(Dns::Cloudflare, "hub.example.org");
        let service = Service { http: &http, s: &s };
        let proof = service.prove("abc").await.unwrap();
        service.tidy(&proof).await.unwrap();
        let path = "/client/v4/zones/z1/dns_records";
        assert_eq!(*told.lock().unwrap(), [format!("PATCH {path}/r1"), format!("POST {path}"), format!("POST {path}"), format!("DELETE {path}/r2")]);
    }
}

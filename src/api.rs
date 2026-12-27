//! HTTP and WebSocket interface. Reading needs an account; changing the home needs an administrator; what could hand the
//! hub over to somebody else (accounts, backups, new plugins) needs the password again. A test at the end walks every route.

use crate::{
    App, Config,
    adapters::{Adapter, makers::Made},
    assistant::Speaker,
    auth::{self, Session, User},
    automation::Automation,
    db::Db,
    footage,
    hub::{Event, Hub, new_id},
    journal,
    presence::{self, Person},
    settings::Settings,
    stats, weather,
};
use axum::{
    Extension, Json, RequestExt, Router,
    body::{Body, Bytes},
    extract::{ConnectInfo, DefaultBodyLimit, FromRequestParts, MatchedPath, Path, Query, Request, State, WebSocketUpgrade, ws},
    http::{Extensions, HeaderMap, HeaderValue, Method, StatusCode, Uri, header, request::Parts},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::{delete, get, patch, post, put},
};
use futures_util::StreamExt;
use rust_embed::RustEmbed;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::broadcast::error::RecvError,
};
use tower_http::compression::predicate::{DefaultPredicate, NotForContentType, Predicate};

/// Errors carry a sentence for the person in front of the screen.
pub struct Failure(StatusCode, String);
type Reply<T = Json<Value>> = Result<T, Failure>;

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}
impl From<anyhow::Error> for Failure {
    fn from(e: anyhow::Error) -> Self {
        // Storage trouble is ours to fix, not something the user typed. Behind a request it is the network.
        if e.chain().take_while(|c| !c.is::<reqwest::Error>()).any(|c| c.is::<rusqlite::Error>() || c.is::<std::io::Error>()) {
            tracing::error!("{e:#}");
            return Self(StatusCode::INTERNAL_SERVER_ERROR, "the hub could not complete this, see its log".into());
        }
        Self(StatusCode::BAD_REQUEST, format!("{e:#}"))
    }
}
fn done() -> Reply {
    Ok(Json(json!({ "ok": true })))
}

pub fn router(app: Arc<App>) -> Router {
    // The only group that is open to guards: whatever is added to another one stays closed to them.
    let everyone = Router::new()
        .route("/ws", get(socket))
        .route("/logout", post(logout))
        .route("/password", post(change_password))
        .route("/confirm", get(confirmed).post(confirm))
        .route("/sessions", get(sessions))
        .route("/sessions/{id}", delete(end_session))
        .route("/devices/{id}/snapshot", get(snapshot))
        .route("/devices/{id}/webrtc", post(webrtc))
        .route("/footage", get(footage_list))
        .route("/footage/{file}", get(footage_file));
    let member = Router::new()
        .route("/devices/{id}/command", post(command))
        .route("/devices/{id}/history", get(history))
        .route("/energy", get(energy))
        .route("/energy.csv", get(energy_table))
        .route("/insights", get(insights))
        .route("/weather", get(forecast))
        .route("/presence", get(presence_log))
        .route("/people/{id}/presence", post(set_presence))
        .route("/people/{id}/phone", post(link_phone).delete(unlink_phone))
        .route("/automations/{id}/run", post(run_automation))
        .route("/assistant", post(hear))
        .route("/speech", get(languages).post(listen).layer(DefaultBodyLimit::max(crate::speech::LONGEST)))
        .route("/automations/log", get(automation_log))
        .route("/notifications", get(notifications))
        .route("/notifications/read", post(read_notifications))
        .route("/widgets", put(save_widgets));
    let admin = Router::new()
        .route("/home", put(save_home))
        .route("/settings", put(save_settings))
        .route("/geocode", get(geocode))
        .route("/discovery", post(discover))
        .route("/devices", post(add_device))
        .route("/devices/{id}", patch(edit_device).delete(remove_device))
        .route("/devices/{id}/connection", get(connection))
        .route("/devices/{id}/replace", post(replace_device))
        .route("/makers", get(makers))
        .route("/makers/{maker}", post(connect_maker))
        .route("/makers/{maker}/{link}", post(finish_maker).delete(disconnect_maker))
        .route("/people", post(save_person))
        .route("/people/{id}", delete(remove_person))
        .route("/people/{id}/faces", post(learn_face).delete(forget_face))
        .route("/faces", get(faces_status))
        .route("/automations", post(save_automation))
        .route("/automations/{id}", delete(remove_automation))
        .route("/users", get(users))
        .route("/speech/packs", get(speech_packs))
        .route("/speech/packs/{id}", post(load_speech).delete(remove_speech))
        .route("/keys", get(keys))
        .route("/keys/{id}", delete(remove_key))
        .route("/plugins", get(plugins))
        .route("/plugins/{id}", delete(uninstall_plugin))
        .route("/plugins/{id}/disable", post(disable_plugin))
        .route("/plugins/{id}/settings", put(configure_plugin))
        .route("/updates", get(updates).post(look_for_updates))
        .route("/certificate", get(certificate))
        .route("/journal", get(read_journal));
    let owner = Router::new()
        .route("/users", post(add_user))
        .route("/keys", post(add_key))
        .route("/users/{id}", delete(remove_user))
        .route("/plugins", post(install_plugin).layer(DefaultBodyLimit::max(64 << 20)))
        .route("/plugins/{id}/enable", post(enable_plugin))
        .route("/certificate", put(get_certificate).delete(forget_certificate))
        .route("/updates/install", post(install_update))
        .route("/backup", get(backup))
        // As large as five years of a large house; the disk is the limit, see there.
        .route("/restore", post(restore).layer(DefaultBodyLimit::disable()))
        .route_layer(middleware::from_fn(require_password));
    let admin = admin.merge(owner).route_layer(middleware::from_fn(require_admin));
    let household = member.merge(admin).route_layer(middleware::from_fn(refuse_guards));
    let private = everyone
        .merge(household)
        .route_layer(middleware::from_fn_with_state(app.clone(), keep_journal))
        .route_layer(middleware::from_fn_with_state(app.clone(), require_user));
    // Anyone in the network may knock here, so the bodies stay small.
    let open = Router::new()
        .route("/setup", post(setup))
        .route("/login", post(login))
        .route("/here/{key}", get(here).post(here))
        .layer(DefaultBodyLimit::max(4 << 10));
    let api = Router::new().route("/status", get(status)).merge(open).merge(private);
    let api = api.fallback(|| async { Failure(StatusCode::NOT_FOUND, "no such address".into()) }).layer(middleware::from_fn(carry_through));
    Router::new()
        .nest("/api", api)
        .route("/ca.crt", get(ca))
        .route("/ocpp/{id}", get(charger))
        .route("/mcp", post(mcp).layer(DefaultBodyLimit::max(64 << 10)))
        .fallback(assets)
        .layer(DefaultBodyLimit::max(8 << 20))
        .layer(tower_http::compression::CompressionLayer::new().compress_when(DefaultPredicate::new().and(NotForContentType::const_new("video/"))))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        // Counts from one piece to the next, so a large backup may take its time.
        .layer(tower_http::timeout::RequestBodyTimeoutLayer::new(Duration::from_secs(20)))
        .with_state(app)
}

// ── Access ────────────────────────────────────────────────────────────────────

/// Marks requests that came in through the TLS listener.
#[derive(Clone)]
pub struct Https;

/// Where a request comes from.
#[derive(Clone)]
struct Caller {
    ip: IpAddr,
    /// A proxy in front of the hub says so; anybody on this machine could.
    forwarded: bool,
    /// Did the browser come by HTTPS, here or at a proxy in front of the hub?
    secure: bool,
    token: Option<String>,
    agent: String,
}
impl FromRequestParts<Arc<App>> for Caller {
    type Rejection = std::convert::Infallible;
    async fn from_request_parts(p: &mut Parts, app: &Arc<App>) -> Result<Self, Self::Rejection> {
        let text = |k: &str| p.headers.get(k).and_then(|v| v.to_str().ok());
        let peer = peer(&p.extensions);
        let secure = is_secure(&p.extensions, &p.headers, peer, &app.config);
        let ip = client(peer, &p.headers, &app.config);
        let mut cookies = p.headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok());
        Ok(Self {
            ip,
            forwarded: ip != peer,
            secure,
            token: cookies.find_map(|c| auth::cookie_token(c, secure)).map(String::from),
            agent: text("user-agent").unwrap_or_default().into(),
        })
    }
}

fn peer(of: &Extensions) -> IpAddr {
    of.get::<ConnectInfo<SocketAddr>>().map_or(IpAddr::from([0, 0, 0, 0]), |c| c.0.ip().to_canonical())
}
/// Is there a proxy on this machine that says who is asking and how they came? Without a name for it in the
/// configuration there is none, and such headers are made up.
fn by_proxy(peer: IpAddr, config: &Config) -> bool {
    peer.is_loopback() && !config.other_hosts.is_empty()
}
fn is_secure(of: &Extensions, headers: &HeaderMap, peer: IpAddr, config: &Config) -> bool {
    of.get::<Https>().is_some() || by_proxy(peer, config) && headers.get("x-forwarded-proto").is_some_and(|v| v == "https")
}

/// What was begun is finished, and written down, even if the caller hangs up: an abandoned sign-in still counts as an
/// attempt and as one of the few that may run at once.
async fn carry_through(req: Request, next: Next) -> Result<Response, Failure> {
    if req.method() == Method::GET {
        return Ok(next.run(req).await);
    }
    Ok(tokio::spawn(next.run(req)).await.map_err(anyhow::Error::from)?)
}

async fn require_user(State(app): State<Arc<App>>, from: Caller, mut req: Request, next: Next) -> Result<Response, Failure> {
    let session = from.token.as_deref().and_then(|t| auth::session(&app.hub.db, t, from.secure));
    let session = session.ok_or_else(|| Failure(StatusCode::UNAUTHORIZED, "please sign in".into()))?;
    req.extensions_mut().insert(session.user.clone());
    req.extensions_mut().insert(session);
    Ok(next.run(req).await)
}

async fn require_admin(Extension(user): Extension<User>, req: Request, next: Next) -> Result<Response, Failure> {
    if !user.admin {
        return Err(Failure(StatusCode::FORBIDDEN, "only an administrator can change this".into()));
    }
    Ok(next.run(req).await)
}

async fn refuse_guards(Extension(user): Extension<User>, req: Request, next: Next) -> Result<Response, Failure> {
    if user.guard {
        return Err(Failure(StatusCode::FORBIDDEN, "guards only watch the cameras".into()));
    }
    Ok(next.run(req).await)
}
/// What a guard learns about: the same kinds as on the security page.
fn is_guarded(kind: &str) -> bool {
    ["camera", "contact", "gate", "lock", "motion", "leak", "smoke", "gas_leak"].contains(&kind)
}

const CONFIRM: &str = "type your password again";
/// An unlocked tablet on the wall must not be enough to take the hub over.
async fn require_password(Extension(session): Extension<Session>, req: Request, next: Next) -> Result<Response, Failure> {
    if !session.is_confirmed() {
        return Err(Failure(StatusCode::PRECONDITION_REQUIRED, CONFIRM.into()));
    }
    Ok(next.run(req).await)
}

/// What happens all day long, or is written down by its own handler.
const NOT_NOTED: [&str; 11] = [
    "/ws",
    "/discovery",
    "/logout",
    "/password",
    "/confirm",
    "/devices/{id}/command",
    "/devices/{id}/webrtc",
    "/notifications/read",
    "/widgets",
    "/assistant",
    "/speech",
];
/// What a handler adds to its line in the journal, such as the name of a new account.
#[derive(Clone)]
struct About(String);
/// What a handler adds when it has changed nothing.
#[derive(Clone)]
struct Unchanged;

/// Writes down every change and every refusal, so that a new route is covered without anybody thinking of it.
async fn keep_journal(
    State(app): State<Arc<App>>,
    Extension(user): Extension<User>,
    from: Caller,
    Path(path): Path<std::collections::HashMap<String, String>>,
    matched: MatchedPath,
    req: Request,
    next: Next,
) -> Response {
    let route = matched.as_str().trim_start_matches("/api").to_string();
    let what = format!("{} {route}", req.method());
    let quiet = (matches!(*req.method(), Method::GET | Method::HEAD) && route != "/backup") || NOT_NOTED.contains(&route.as_str());
    // Asked first: afterwards a removed thing has no name any more.
    let mut about = if quiet { String::new() } else { path.values().map(|id| name_of(&app, &route, id)).collect::<Vec<_>>().join(" ") };
    let res = next.run(req).await;
    let status = res.status();
    let quiet = quiet || res.extensions().get::<Unchanged>().is_some();
    if quiet && status != StatusCode::FORBIDDEN || status == StatusCode::PRECONDITION_REQUIRED {
        return res;
    }
    if let Some(About(more)) = res.extensions().get() {
        about.clone_from(more);
    }
    journal::note(&app.hub.db, &user.name, &from.ip.to_string(), &what, &about, !status.is_client_error() && !status.is_server_error());
    res
}
fn name_of(app: &App, route: &str, id: &str) -> String {
    let json = |table: &'static str| app.hub.db.list::<Value>(table).ok()?.into_iter().find(|v| v["id"] == id)?["name"].as_str().map(String::from);
    let name = match route.split('/').nth(1) {
        Some("devices") => app.hub.device(id).map(|d| d.name),
        Some("people") => json("people"),
        Some("automations") => json("automations"),
        Some("keys") => auth::keys(&app.hub.db).ok().and_then(|all| all.into_iter().find(|k| k.id == id)).map(|k| k.name),
        Some("users") => auth::users(&app.hub.db).ok().and_then(|all| all.into_iter().find(|u| u.id == id)).map(|u| u.name),
        _ => None,
    };
    name.unwrap_or_else(|| id.into())
}

/// Is this a name that only a machine in the home network can have? A web page may point its own domain at the
/// hub's address (DNS rebinding) and would then count as the hub's own page; it cannot use one of these.
fn own_host(host: &str, config: &Config) -> bool {
    if host.starts_with('[') {
        return true;
    }
    let name = host.rsplit_once(':').map_or(host, |(n, _)| n).trim_end_matches('.').to_ascii_lowercase();
    name.parse::<std::net::Ipv4Addr>().is_ok()
        || !name.contains('.')
        || [".local", ".lan", ".home", ".internal", ".home.arpa", ".localdomain"].iter().any(|s| name.ends_with(s))
        || config.host.eq_ignore_ascii_case(&name)
        || config.other_hosts.iter().any(|h| h.eq_ignore_ascii_case(&name))
}

/// Does this page belong to the hub? Behind a reverse proxy the hub is asked for under another name or port than the
/// browser shows, so the names the owner listed count too. A page that came over plain HTTP could be anybody's and may
/// not speak to the hub over HTTPS.
fn own_page(origin: &str, host: &str, secure: bool, config: &Config) -> bool {
    let Some((scheme, authority)) = origin.split_once("://") else { return false };
    let name = authority.rsplit_once(':').map_or(authority, |(n, _)| n);
    (scheme == "https" || !secure) && (authority.eq_ignore_ascii_case(host) || config.other_hosts.iter().any(|h| h.eq_ignore_ascii_case(name)))
}

fn check_origin(req: &Request, app: &App) -> Result<(), Failure> {
    let config = &app.config;
    let text = |k: header::HeaderName| req.headers().get(k).and_then(|v| v.to_str().ok());
    let host = host_of(req);
    if !own_host(host, config) && !app.certificate.is_called(host) {
        return Err(Failure(StatusCode::MISDIRECTED_REQUEST, format!("open the hub as {} or by its IP address", config.host)));
    }
    // The cookie is SameSite=Strict already; this also covers sockets and pages served from another port.
    let changes = req.method() != Method::GET || req.headers().contains_key(header::UPGRADE);
    let secure = is_secure(req.extensions(), req.headers(), peer(req.extensions()), config) || req.uri().scheme_str() == Some("https");
    let other_site = text(header::ORIGIN).is_some_and(|o| !own_page(o, host, secure, config));
    if changes && (other_site || text(header::HeaderName::from_static("sec-fetch-site")) == Some("cross-site")) {
        return Err(Failure(StatusCode::FORBIDDEN, "requests from other sites are not accepted".into()));
    }
    Ok(())
}

/// The owner may close the plain address: whoever listens in the network would read the password there. What a phone or a
/// wallbox calls by itself stays open, and so does the certificate that everybody needs first.
fn only_by_https(req: &Request, app: &App) -> Option<Response> {
    let (path, peer) = (req.uri().path(), peer(req.extensions()));
    let open = path == "/ca.crt" || path.starts_with("/api/here/") || path.starts_with("/ocpp/");
    let safe = is_secure(req.extensions(), req.headers(), peer, &app.config) || peer.is_loopback() && !by_proxy(peer, &app.config);
    // Every device accepts the certificate of the public name, so there is no reason to come without it.
    if open || safe || !(app.hub.settings().https_only || app.certificate.is_called(host_of(req))) {
        return None;
    }
    if path.starts_with("/api/") || req.method() != Method::GET {
        return Some(Failure(StatusCode::UPGRADE_REQUIRED, "open the hub over HTTPS".into()).into_response());
    }
    let host = host_of(req);
    let name = if host.ends_with(']') { host } else { host.rsplit_once(':').map_or(host, |(n, _)| n) };
    let port = Some(app.config.https_port).filter(|p| *p != 443).map(|p| format!(":{p}")).unwrap_or_default();
    Some(Redirect::temporary(&format!("https://{name}{port}{}", req.uri().path_and_query().map_or("/", |p| p.as_str()))).into_response())
}
fn host_of(req: &Request) -> &str {
    let named = req.headers().get(header::HOST).and_then(|v| v.to_str().ok());
    named.or(req.uri().authority().map(|a| a.as_str())).unwrap_or_default()
}

/// Every request passes here first.
async fn guard(State(app): State<Arc<App>>, req: Request, next: Next) -> Response {
    let (api, tls) = (req.uri().path().starts_with("/api/"), req.extensions().get::<Https>().is_some());
    let host = host_of(&req).to_string();
    let mut res = match check_origin(&req, &app) {
        Ok(()) => match only_by_https(&req, &app) {
            None => next.run(req).await,
            Some(elsewhere) => elsewhere,
        },
        Err(e) => e.into_response(),
    };
    let h = res.headers_mut();
    // What the home says about itself belongs in no cache, unless a handler knows better.
    if api && !h.contains_key(header::CACHE_CONTROL) {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    // It counts for every port of this name, Home Assistant on 8123 included, so only for owners who have asked for it.
    if tls && app.hub.settings().https_only && (app.config.http_port, app.config.https_port) == (80, 443) {
        h.insert(header::STRICT_TRANSPORT_SECURITY, HeaderValue::from_static("max-age=2592000"));
    }
    for (k, v) in [
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
        ("cross-origin-opener-policy", "same-origin"),
        ("cross-origin-resource-policy", "same-origin"),
        ("permissions-policy", "camera=(), microphone=(self), geolocation=(self), payment=(), usb=(), serial=(), hid=()"),
    ] {
        h.insert(k, HeaderValue::from_static(v));
    }
    // Some browsers do not count the hub's own socket as 'self', so it is named. A strange name was refused above and gets none.
    let named = |c: char| c.is_ascii_alphanumeric() || ".:-[]".contains(c);
    let sockets = if host.chars().all(named) { format!("ws://{host} wss://{host}") } else { String::new() };
    let behind: String = app.config.other_hosts.iter().filter(|h| h.chars().all(named)).map(|h| format!(" wss://{h}:*")).collect();
    // The hash is that of an empty <style>, which the animations add and then fill by script.
    let policy = format!(
        "default-src 'none'; script-src 'self'; style-src 'self' 'sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU='; img-src 'self' data: blob:; media-src 'self'; font-src 'self'; connect-src 'self' {sockets}{behind}; worker-src 'self'; manifest-src 'self'; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"
    );
    h.extend(HeaderValue::from_str(&policy).ok().map(|v| (header::CONTENT_SECURITY_POLICY, v)));
    res
}

async fn status(State(app): State<Arc<App>>, from: Caller) -> Reply {
    let session = from.token.as_deref().and_then(|t| auth::session(&app.hub.db, t, from.secure));
    let mut said = json!({ "needsSetup": !auth::has_users(&app.hub.db)?, "user": null, "https": from.secure, "host": app.config.host });
    // The version tells a stranger what might work against it.
    if let Some(s) = session {
        said["user"] = json!(s.user);
        said["publicName"] = json!(app.certificate.name());
        said["httpPort"] = json!(app.config.http_port);
        said["httpsPort"] = json!(app.config.https_port);
        said["version"] = json!(env!("CARGO_PKG_VERSION"));
    }
    Ok(Json(said))
}

#[derive(Deserialize)]
struct Credentials {
    name: String,
    password: String,
    #[serde(default)]
    lang: Option<String>,
    #[serde(default)]
    admin: bool,
    #[serde(default)]
    guard: bool,
}

fn signed_in(app: &App, user: &User, from: &Caller) -> Reply<Response> {
    let token = auth::open_session(&app.hub.db, user, &from.ip.to_string(), &from.agent, from.secure)?;
    Ok(([(header::SET_COOKIE, auth::cookie(&token, from.secure))], Json(json!({ "user": user }))).into_response())
}

/// Hashing a password takes a noticeable moment of CPU, so it stays off the async threads.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> anyhow::Result<T> + Send + 'static) -> anyhow::Result<T> {
    tokio::task::spawn_blocking(f).await?
}

/// Everybody behind a reverse proxy arrives from the same address; the proxy says who it is, after all that the caller
/// may have written there.
fn client(peer: IpAddr, headers: &HeaderMap, config: &Config) -> IpAddr {
    let forwarded = || headers.get_all("x-forwarded-for").iter().next_back()?.to_str().ok()?.rsplit(',').next()?.trim().parse::<IpAddr>().ok();
    if by_proxy(peer, config) { forwarded().map_or(peer, |ip| ip.to_canonical()) } else { peer }
}

/// One attempt at a time per address, a pause after a failure and longer ones after several: guessing over the network
/// becomes hopeless, and nobody can queue up requests that each cost the hub a password hash.
struct Attempt {
    app: Arc<App>,
    ip: String,
    address: String,
    account: Option<String>,
}
impl Attempt {
    fn start(app: &Arc<App>, from: &Caller, name: Option<&str>) -> Result<Self, Failure> {
        let (ip, address) = (from.ip.to_string(), auth::address(from.ip));
        let known = |name: &str| auth::known(&app.hub.db, name).is_some_and(|n| journal::knows(&app.hub.db, &n, &address));
        let account = name.map(|n| auth::account(n, known(n).then_some(&address)));
        Self::of(app, ip, address, account)
    }
    fn of(app: &Arc<App>, ip: String, address: String, account: Option<String>) -> Result<Self, Failure> {
        app.gate.enter(&address, account.as_deref()).map_err(|wait| {
            let text = match wait.as_secs().div_ceil(60) {
                0 => "one attempt at a time, try again in a moment".into(),
                n => format!("too many wrong attempts, try again in {n} min"),
            };
            Failure(StatusCode::TOO_MANY_REQUESTS, text)
        })?;
        Ok(Self { app: app.clone(), ip, address, account })
    }
    fn result(&self, right: bool) {
        self.app.gate.result(&self.address, self.account.as_deref(), right);
    }
    async fn hash<T: Send + 'static>(&self, f: impl FnOnce(&Db) -> anyhow::Result<T> + Send + 'static) -> anyhow::Result<T> {
        // The turn belongs to the work and not to whoever waits for it.
        let turn = self.app.hashing.clone().acquire_owned().await?;
        let app = self.app.clone();
        blocking(move || {
            let _turn = turn;
            f(&app.hub.db)
        })
        .await
    }
    /// Checks the password and writes down how it went.
    async fn password(&self, what: &str, name: String, password: String) -> Result<User, Failure> {
        // A name that no account has is left out: people type their password into the wrong field.
        let who = auth::known(&self.app.hub.db, &name).unwrap_or_else(|| "?".into());
        let user = self.hash(move |db| auth::check_password(db, &name, &password)).await?;
        self.result(user.is_some());
        journal::note(&self.app.hub.db, &who, &self.ip, what, "", user.is_some());
        match user {
            Some(user) => Ok(user),
            None => {
                tokio::time::sleep(Duration::from_millis(700)).await;
                let text = if what == "login" { "wrong name or password" } else { "the current password is wrong" };
                Err(Failure(StatusCode::UNAUTHORIZED, text.into()))
            }
        }
    }
}
impl Drop for Attempt {
    fn drop(&mut self) {
        self.app.gate.leave(&self.address);
    }
}

/// The first account owns the hub, so only somebody at home may make it: not the internet behind a forwarded port.
async fn setup(State(app): State<Arc<App>>, from: Caller, Json(c): Json<Credentials>) -> Reply<Response> {
    if !crate::net::at_home(from.ip) {
        return Err(Failure(StatusCode::FORBIDDEN, "set the hub up from the home network".into()));
    }
    let attempt = Attempt::start(&app, &from, None)?;
    if auth::has_users(&app.hub.db)? {
        return Err(anyhow::anyhow!("this hub already has an owner").into());
    }
    // First what can be refused: once there is an owner, nobody can try again.
    if let Some(lang) = c.lang {
        app.hub.change_settings(|now| Ok(Settings { lang, ..now.clone() }))?;
    }
    let user = attempt.hash(move |db| auth::add_user(db, &c.name, &c.password, true, true)).await?;
    journal::note(&app.hub.db, &user.name, &attempt.ip, "login", "", true);
    signed_in(&app, &user, &from)
}

async fn login(State(app): State<Arc<App>>, from: Caller, Json(c): Json<Credentials>) -> Reply<Response> {
    let user = Attempt::start(&app, &from, Some(&c.name))?.password("login", c.name, c.password).await?;
    signed_in(&app, &user, &from)
}

async fn logout(State(app): State<Arc<App>>, Extension(user): Extension<User>, from: Caller) -> Reply<Response> {
    auth::close_session(&app.hub.db, from.token.as_deref().unwrap_or_default())?;
    app.revoked.send_replace(());
    journal::note(&app.hub.db, &user.name, &from.ip.to_string(), "logout", "", true);
    Ok(([(header::SET_COOKIE, auth::cookie("", from.secure))], Json(json!({ "ok": true }))).into_response())
}

#[derive(Deserialize)]
struct NewPassword {
    old: String,
    new: String,
}
async fn change_password(State(app): State<Arc<App>>, Extension(user): Extension<User>, from: Caller, Json(p): Json<NewPassword>) -> Reply {
    let attempt = Attempt::start(&app, &from, Some(&user.name))?;
    // Before the journal says that it was changed.
    auth::check_new(&user.name, &p.new)?;
    attempt.password("password", user.name.clone(), p.old).await.map_err(still_signed_in)?;
    attempt.hash(move |db| auth::set_password(db, &user, &p.new)).await?;
    app.revoked.send_replace(());
    done()
}
/// 401 would tell the page that its session is over.
fn still_signed_in(Failure(status, text): Failure) -> Failure {
    Failure(if status == StatusCode::UNAUTHORIZED { StatusCode::BAD_REQUEST } else { status }, text)
}

#[derive(Deserialize)]
struct Password {
    password: String,
}
/// The password again, for the next ten minutes.
async fn confirm(State(app): State<Arc<App>>, Extension(user): Extension<User>, from: Caller, Json(p): Json<Password>) -> Reply {
    Attempt::start(&app, &from, Some(&user.name))?.password("confirm", user.name, p.password).await.map_err(still_signed_in)?;
    auth::confirm(&app.hub.db, from.token.as_deref().unwrap_or_default())?;
    done()
}
/// Lets the page ask for the password before it starts a download.
async fn confirmed(Extension(session): Extension<Session>) -> Reply {
    if session.is_confirmed() { done() } else { Err(Failure(StatusCode::PRECONDITION_REQUIRED, CONFIRM.into())) }
}

/// Everybody sees where they are signed in themselves; an administrator sees all.
async fn sessions(State(app): State<Arc<App>>, Extension(now): Extension<Session>) -> Reply {
    let mut all = auth::sessions(&app.hub.db, (!now.user.admin).then_some(&now.user.id))?;
    all.iter_mut().for_each(|s| s["current"] = json!(s["id"] == now.id));
    Ok(Json(json!(all)))
}
async fn end_session(State(app): State<Arc<App>>, Extension(user): Extension<User>, Path(id): Path<String>) -> Reply {
    auth::end_session(&app.hub.db, &id, (!user.admin).then_some(&user.id))?;
    app.revoked.send_replace(());
    done()
}

async fn certificate(State(app): State<Arc<App>>) -> Reply {
    Ok(Json(app.certificate.shown().await))
}
async fn get_certificate(State(app): State<Arc<App>>, Json(wish): Json<crate::cert::Wish>) -> Reply {
    app.certificate.request(wish)?;
    done()
}
async fn forget_certificate(State(app): State<Arc<App>>) -> Reply {
    app.certificate.forget().await?;
    done()
}

async fn updates(State(app): State<Arc<App>>) -> Reply {
    Ok(Json(crate::updates::shown(&app.hub)?))
}
async fn look_for_updates(State(app): State<Arc<App>>) -> Reply {
    crate::updates::look(&app.hub).await?;
    updates(State(app)).await
}
async fn install_update(State(app): State<Arc<App>>) -> Reply {
    crate::updates::install(&app.hub)?;
    done()
}

#[derive(Deserialize)]
struct Before {
    before: Option<i64>,
    #[serde(default = "hundred")]
    limit: u32,
}
async fn read_journal(State(app): State<Arc<App>>, Query(q): Query<Before>) -> Reply {
    Ok(Json(json!(journal::list(&app.hub.db, q.before, q.limit)?)))
}

async fn users(State(app): State<Arc<App>>) -> Reply {
    Ok(Json(json!(auth::users(&app.hub.db)?)))
}
async fn add_user(State(app): State<Arc<App>>, Json(c): Json<Credentials>) -> Reply<Response> {
    let user = blocking(move || match c.guard {
        true => auth::add_guard(&app.hub.db, &c.name, &c.password),
        false => auth::add_user(&app.hub.db, &c.name, &c.password, c.admin, false),
    })
    .await?;
    Ok(noted(user.name.clone(), json!(user)))
}
/// An answer whose line in the journal says what was made.
fn noted(about: String, body: Value) -> Response {
    (Extension(About(about)), Json(body)).into_response()
}
async fn remove_user(State(app): State<Arc<App>>, Path(id): Path<String>) -> Reply {
    auth::remove_user(&app.hub.db, &id)?;
    app.revoked.send_replace(());
    // A phone that was linked by this account is nobody's now.
    app.hub.emit(Event::People);
    done()
}

/// Which widgets this person keeps on the home page, in their order. The hub only stores the list.
async fn save_widgets(State(app): State<Arc<App>>, Extension(user): Extension<User>, Json(list): Json<Vec<String>>) -> Reply {
    if list.len() > 100 || list.iter().any(|w| w.len() > 200) {
        return Err(Failure(StatusCode::BAD_REQUEST, "too many widgets".into()));
    }
    // The last one that is kept is also the last one that is told.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _in_turn = ONE.lock().unwrap();
    app.hub.db.set(&auth::widgets_key(&user.id), &list)?;
    app.hub.emit(Event::Widgets { user: user.id, widgets: list });
    done()
}

// ── Live connection ───────────────────────────────────────────────────────────

fn snapshot_of(app: &App, user: &User) -> anyhow::Result<Value> {
    let hub = &app.hub;
    if user.guard {
        let devices: Vec<_> = hub.devices().into_iter().filter(|d| is_guarded(&d.kind)).collect();
        return Ok(json!({ "type": "snapshot", "user": user, "widgets": null, "home": { "rev": 0, "home": null }, "devices": devices,
            "settings": hub.settings().shown_to_guard(), "people": [], "automations": [] }));
    }
    Ok(json!({
        "type": "snapshot",
        "user": user,
        "widgets": hub.db.get::<Value>(&auth::widgets_key(&user.id))?,
        "home": hub.home()?,
        "devices": hub.devices(),
        "settings": hub.settings().shown_to(user.admin),
        "people": presence::people(hub, &user.id)?,
        "automations": app.engine.list()?,
    }))
}

/// The live connection of a guard: only what is named here, so a new kind of event stays inside the household.
fn told_to_guards(app: &App, e: &Event) -> bool {
    match e {
        Event::Device { device } => is_guarded(&device.kind),
        Event::State { device_id, .. } => app.hub.device(device_id).is_some_and(|d| is_guarded(&d.kind)),
        Event::Notification { level, footage, .. } => level == "alarm" || footage.is_some(),
        Event::DeviceRemoved { .. } | Event::Settings | Event::Footage { .. } => true,
        _ => false,
    }
}

async fn socket(State(app): State<Arc<App>>, Extension(user): Extension<User>, from: Caller, up: WebSocketUpgrade) -> Response {
    up.max_message_size(64 << 10).on_upgrade(move |mut s| async move {
        let _ = stream(&app, &user, &from, &mut s).await;
    })
}

async fn stream(app: &App, user: &User, from: &Caller, s: &mut ws::WebSocket) -> anyhow::Result<()> {
    let over = || auth::session(&app.hub.db, from.token.as_deref().unwrap_or_default(), from.secure).is_none();
    // Subscribe first: nothing can slip between the snapshot and the stream, nor between the end of a session and here.
    let mut events = app.hub.events.subscribe();
    let mut revoked = app.revoked.subscribe();
    revoked.mark_changed();
    let text = |v: &Value| ws::Message::Text(v.to_string().into());
    s.send(text(&snapshot_of(app, user)?)).await?;
    let every = Duration::from_secs(25);
    let mut ping = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
    loop {
        tokio::select! {
            biased;
            // Signing out elsewhere or being removed ends the stream too, and at once.
            _ = revoked.changed() => if over() { return Ok(()) },
            e = events.recv() => {
                let v = match e {
                    // It may have been one of theirs until now.
                    Ok(Event::Device { device }) if user.guard && !is_guarded(&device.kind) => serde_json::to_value(Event::DeviceRemoved { id: device.id })?,
                    Ok(e) if user.guard && !told_to_guards(app, &e) => continue,
                    Ok(Event::Settings) if user.guard => json!({ "type": "settings", "settings": app.hub.settings().shown_to_guard() }),
                    // Searching, pairing and plugins are the administrators' business.
                    Ok(Event::Candidate { .. } | Event::DiscoveryDone { .. } | Event::Plugins) if !user.admin => continue,
                    Ok(Event::Widgets { user: of, .. }) if of != user.id => continue,
                    // These carry only a hint; send the new content with it.
                    Ok(Event::Settings) => json!({ "type": "settings", "settings": app.hub.settings().shown_to(user.admin) }),
                    Ok(Event::People | Event::Presence { .. }) => {
                        if let Ok(e @ Event::Presence { .. }) = &e { s.send(text(&serde_json::to_value(e)?)).await?; }
                        json!({ "type": "people", "people": presence::people(&app.hub, &user.id)? })
                    }
                    Ok(Event::Automations) => json!({ "type": "automations", "automations": app.engine.list()? }),
                    Ok(Event::Home { .. }) => json!({ "type": "home", "home": app.hub.home()? }),
                    Ok(e) => serde_json::to_value(e)?,
                    Err(RecvError::Lagged(_)) => snapshot_of(app, user)?,
                    Err(RecvError::Closed) => return Ok(()),
                };
                s.send(text(&v)).await?;
            }
            m = s.recv() => match m {
                Some(Ok(ws::Message::Close(_))) | None => return Ok(()),
                Some(m) => drop(m?),
            },
            _ = ping.tick() => {
                // Also counts as use: a tablet on the wall stays signed in.
                if over() { return Ok(()); }
                s.send(ws::Message::Ping(Bytes::new())).await?;
                // A page is not told of that one, and has to notice when nobody is there any more.
                s.send(text(&json!({ "type": "ping" }))).await?;
            }
        }
    }
}

// ── Home, settings, devices ───────────────────────────────────────────────────

#[derive(Deserialize)]
struct SaveHome {
    rev: i64,
    home: Value,
}
async fn save_home(State(app): State<Arc<App>>, Json(b): Json<SaveHome>) -> Reply {
    match app.hub.save_home(b.rev, b.home)? {
        Some(rev) => Ok(Json(json!({ "rev": rev }))),
        None => Err(Failure(StatusCode::CONFLICT, "the plan was changed on another device".into())),
    }
}

/// Takes only the settings that change.
async fn save_settings(
    State(app): State<Arc<App>>,
    Extension(session): Extension<Session>,
    from: Caller,
    Json(patch): Json<Map<String, Value>>,
) -> Reply<Response> {
    // Whatever answers there is told the passwords of all cameras.
    if patch.get("go2rtcUrl").is_some_and(|url| *url != app.hub.settings().masked().go2rtc_url) && !session.is_confirmed() {
        return Err(Failure(StatusCode::PRECONDITION_REQUIRED, CONFIRM.into()));
    }
    let which = patch.keys().cloned().collect::<Vec<_>>().join(", ");
    // Whoever has not come by HTTPS may not be able to: this would shut them out.
    if patch.get("httpsOnly") == Some(&Value::Bool(true)) && !from.secure {
        return Err(Failure(StatusCode::BAD_REQUEST, "open the hub over HTTPS first, then switch this on".into()));
    }
    // Whoever names the broker or the other hub vouches for it.
    if let Some(broker) = patch.get("mqtt").and_then(|m| m["host"].as_str()) {
        crate::adapters::pins::vouched(&app.hub, broker, "mqtt");
    }
    let bridge = patch.get("homeassistant").and_then(|h| reqwest::Url::parse(h["url"].as_str()?).ok());
    if let Some(host) = bridge.as_ref().and_then(|url| url.host_str()) {
        crate::adapters::pins::vouched(&app.hub, host, "homeassistant");
    }
    app.hub.change_settings(|now| {
        let mut all = serde_json::to_value(now)?;
        for (k, v) in patch {
            all[k] = v;
        }
        serde_json::from_value::<Settings>(all).map_err(|e| anyhow::anyhow!("settings: {e}"))?.unmask(now)
    })?;
    Ok(noted(which, json!({ "ok": true })))
}

#[derive(Deserialize)]
struct Discover {
    session: String,
    transport: String,
    kind: Option<String>,
}
async fn discover(State(app): State<Arc<App>>, Json(b): Json<Discover>) -> Reply {
    app.hub.discover(b.session, &b.transport, b.kind)?;
    done()
}

#[derive(Deserialize)]
struct AddDevice {
    session: String,
    key: String,
    name: Option<String>,
    kind: Option<String>,
    #[serde(default)]
    answers: Map<String, Value>,
}
async fn add_device(State(app): State<Arc<App>>, Json(b): Json<AddDevice>) -> Reply<Response> {
    let d = app.hub.add_device(&b.session, &b.key, b.name, b.kind, b.answers).await?;
    Ok(noted(d.name.clone(), json!(d)))
}

#[derive(Deserialize)]
struct ReplaceDevice {
    session: String,
    key: String,
    #[serde(default)]
    answers: Map<String, Value>,
}
async fn replace_device(State(app): State<Arc<App>>, Path(id): Path<String>, Json(b): Json<ReplaceDevice>) -> Reply<Response> {
    let d = app.hub.replace_device(&id, &b.session, &b.key, b.answers).await?;
    Ok(noted(d.name.clone(), json!(d)))
}

async fn makers(State(app): State<Arc<App>>) -> Reply {
    Ok(Json(app.makers.iter().map(|m| m.describe()).collect()))
}
fn maker(app: &App, id: &str) -> Reply<Arc<Made>> {
    app.makers.iter().find(|m| m.id() == id).cloned().ok_or_else(|| Failure(StatusCode::NOT_FOUND, "no such address".into()))
}
#[derive(Deserialize)]
struct Connect {
    /// An existing connection, to give it new answers.
    id: Option<String>,
    #[serde(default)]
    answers: Map<String, Value>,
}
async fn connect_maker(State(app): State<Arc<App>>, Path(id): Path<String>, Json(b): Json<Connect>) -> Reply {
    Ok(Json(maker(&app, &id)?.connect(&app.hub, b.id, b.answers).await?))
}
#[derive(Deserialize)]
struct Agreed {
    #[serde(default)]
    code: String,
}
async fn finish_maker(State(app): State<Arc<App>>, Path((id, link)): Path<(String, String)>, Json(b): Json<Agreed>) -> Reply<Response> {
    let said = maker(&app, &id)?.finish(&app.hub, &link, &b.code).await?;
    // The page asks every few seconds whether the owner has agreed.
    Ok(if said["waiting"] == true { (Extension(Unchanged), Json(said)).into_response() } else { Json(said).into_response() })
}
async fn disconnect_maker(State(app): State<Arc<App>>, Path((id, link)): Path<(String, String)>) -> Reply {
    maker(&app, &id)?.disconnect(&app.hub, &link)?;
    done()
}

/// A wallbox calls here by itself and stays (OCPP 1.6J). It has no session: it brings the id and the password that the
/// owner has given to its connection.
async fn charger(State(app): State<Arc<App>>, from: Caller, Path(id): Path<String>, headers: HeaderMap, up: WebSocketUpgrade) -> Reply<Response> {
    // Only the address is counted: whoever knows the id of the charger could keep it out otherwise. And apart from people, so that
    // a right password of one kind does not forgive wrong ones of the other.
    let attempt = Attempt::of(&app, from.ip.to_string(), format!("{} ocpp", auth::address(from.ip)), None)?;
    let made = maker(&app, "ocpp")?;
    let link = made.charger(&id, &headers);
    attempt.result(link.is_some());
    let Some(link) = link else {
        tokio::time::sleep(Duration::from_millis(700)).await;
        let refused = Failure(StatusCode::UNAUTHORIZED, "unknown charger or wrong password".into());
        return Ok(([(header::WWW_AUTHENTICATE, "Basic realm=\"ocpp\"")], refused).into_response());
    };
    let up = up.protocols(["ocpp1.6"]).max_message_size(256 << 10).max_frame_size(256 << 10);
    if up.selected_protocol().is_none() {
        return Err(Failure(StatusCode::BAD_REQUEST, "the hub speaks OCPP 1.6J only".into()));
    }
    Ok(up.on_upgrade(move |socket| async move { made.serve(link, socket).await }))
}

#[derive(Deserialize)]
struct EditDevice {
    name: Option<String>,
    kind: Option<String>,
    price: Option<f64>,
    /// New answers to what `connection` asks.
    answers: Option<Map<String, Value>>,
}
async fn edit_device(State(app): State<Arc<App>>, Path(id): Path<String>, Json(b): Json<EditDevice>) -> Reply {
    if let Some(a) = b.answers {
        app.hub.reconnect(&id, &a).await?;
    }
    if let Some(p) = b.price {
        app.hub.set_price(&id, p)?;
    }
    let d = app.hub.edit(&id, |d| {
        if let Some(n) = b.name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) {
            d.name = n.chars().take(80).collect();
        }
        if let Some(k) = b.kind {
            d.kind = k;
        }
    })?;
    Ok(Json(json!(d)))
}
async fn connection(State(app): State<Arc<App>>, Path(id): Path<String>) -> Reply {
    Ok(Json(json!(app.hub.connection(&id)?)))
}
async fn remove_device(State(app): State<Arc<App>>, Path(id): Path<String>) -> Reply {
    app.hub.remove_device(&id).await?;
    done()
}

#[derive(Deserialize)]
struct Command {
    capability: String,
    value: Value,
}
async fn command(
    State(app): State<Arc<App>>,
    Extension(user): Extension<User>,
    from: Caller,
    Path(id): Path<String>,
    Json(b): Json<Command>,
) -> Reply {
    app.hub.command_for(&user.name, &from.ip.to_string(), "command", &id, &b.capability, b.value).await?;
    done()
}

#[derive(Deserialize)]
struct Period {
    #[serde(default)]
    cap: String,
    from: i64,
    to: i64,
}
async fn history(State(app): State<Arc<App>>, Path(id): Path<String>, Query(q): Query<Period>) -> Reply {
    Ok(Json(blocking(move || stats::history(&app.hub, &id, &q.cap, q.from, q.to)).await?))
}
#[derive(Deserialize)]
struct Range {
    range: String,
    /// Any date of the calendar period; without one the period ends now.
    at: Option<chrono::NaiveDate>,
}
async fn energy(State(app): State<Arc<App>>, Query(q): Query<Range>) -> Reply {
    Ok(Json(json!(blocking(move || stats::report(&app.hub, &q.range, q.at, chrono::Local::now().naive_local())).await?)))
}
#[derive(Deserialize)]
struct Table {
    of: String,
    step: String,
    lang: String,
}
async fn energy_table(State(app): State<Arc<App>>, Query(q): Query<Range>, Query(t): Query<Table>) -> Reply<Response> {
    let now = chrono::Local::now().naive_local();
    let name = format!("attachment; filename=\"domochek-{}-{}-{}.csv\"", t.of, q.range, q.at.unwrap_or(now.date()));
    // Only known words get past this, so the name above is safe in a header.
    let text = blocking(move || stats::csv(&app.hub, &t.of, &q.range, q.at, &t.step, t.lang == "ru", now)).await?;
    Ok(([(header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()), (header::CONTENT_DISPOSITION, name)], text).into_response())
}
async fn insights(State(app): State<Arc<App>>) -> Reply {
    Ok(Json(json!(blocking(move || stats::insights(&app.hub, chrono::Local::now())).await?)))
}
async fn forecast(State(app): State<Arc<App>>) -> Reply {
    Ok(Json(weather::forecast(&app.hub).await?))
}

#[derive(Deserialize)]
struct Search {
    q: String,
}
async fn geocode(State(app): State<Arc<App>>, Query(s): Query<Search>) -> Reply {
    Ok(Json(weather::geocode(&app.hub, s.q.trim()).await?))
}

fn camera_for(app: &App, user: &User, id: &str) -> Result<crate::model::Device, Failure> {
    // For a guard anything else does not exist: a robot vacuum has a camera too.
    let d = app.hub.device(id).filter(|d| !user.guard || d.kind == "camera");
    Ok(d.ok_or_else(|| anyhow::anyhow!("no such device"))?)
}
async fn snapshot(State(app): State<Arc<App>>, Extension(user): Extension<User>, Path(id): Path<String>) -> Reply<Response> {
    let d = camera_for(&app, &user, &id)?;
    let a = app.hub.adapter(&d.adapter).ok_or_else(|| anyhow::anyhow!("the integration is not running"))?;
    let jpeg =
        tokio::time::timeout(Duration::from_secs(10), a.snapshot(&app.hub, &d)).await.map_err(|_| anyhow::anyhow!("the camera did not answer"))??;
    Ok(([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "no-store")], jpeg).into_response())
}
async fn webrtc(State(app): State<Arc<App>>, Extension(user): Extension<User>, Path(id): Path<String>, offer: String) -> Reply<String> {
    let d = camera_for(&app, &user, &id)?;
    let a = app.hub.adapter(&d.adapter).ok_or_else(|| anyhow::anyhow!("the integration is not running"))?;
    Ok(tokio::time::timeout(Duration::from_secs(15), a.webrtc(&app.hub, &d, offer))
        .await
        .map_err(|_| anyhow::anyhow!("the camera did not answer"))??)
}

// ── People, automations, notifications ────────────────────────────────────────

async fn save_person(State(app): State<Arc<App>>, Json(mut p): Json<Person>) -> Reply<Response> {
    p.validate()?;
    let name = p.name.clone();
    if p.id.is_empty() {
        (p.id, p.phone) = (new_id(), None);
        app.hub.db.put("people", &p.id, &p)?;
    } else {
        // The phone is linked by itself, not from this form.
        presence::edit(&app.hub, &p.id, |old| (old.name, old.color) = (p.name, p.color))?;
    }
    app.hub.emit(Event::People);
    Ok(noted(name, json!({ "id": p.id })))
}
async fn link_phone(State(app): State<Arc<App>>, Extension(user): Extension<User>, Path(id): Path<String>) -> Reply<Response> {
    let (key, new) = presence::link_phone(&app.hub, &id, &user.id)?;
    let said = Json(json!({ "key": key }));
    if !new {
        return Ok((Extension(Unchanged), said).into_response());
    }
    app.hub.emit(Event::People);
    Ok(said.into_response())
}
async fn unlink_phone(State(app): State<Arc<App>>, Extension(user): Extension<User>, Path(id): Path<String>) -> Reply {
    presence::may_speak_for(&app.hub, &id, &user)?;
    presence::edit(&app.hub, &id, |p| p.phone = None)?;
    app.hub.emit(Event::People);
    done()
}
/// A phone calls this by itself. It has no session there: the key in the address is what it is known by.
async fn here(State(app): State<Arc<App>>, from: Caller, Path(key): Path<String>, headers: HeaderMap) -> Reply<Response> {
    let person = presence::owner(&app.hub, &key)?.ok_or_else(|| Failure(StatusCode::NOT_FOUND, "this link is not valid any more".into()))?;
    let settings = app.hub.settings();
    if !settings.presence.enabled {
        return Err(anyhow::anyhow!("noticing arrivals by phone is switched off").into());
    }
    // Behind a proxy on another machine everybody would have the address of that machine.
    let hidden = !from.forwarded && headers.contains_key("x-forwarded-for");
    let seat = presence::seat_of(from.ip).filter(|_| !hidden);
    presence::arrive(&app.hub, &person.id, seat.ok_or_else(|| anyhow::anyhow!("this phone is not in the home network of the hub"))?)?;
    let text = if settings.lang == "ru" {
        format!("{}: дома. Хаб узнал этот телефон.", person.name)
    } else {
        format!("{} is home. The hub knows this phone.", person.name)
    };
    Ok(([(header::CACHE_CONTROL, "no-store")], text).into_response())
}
async fn remove_person(State(app): State<Arc<App>>, Path(id): Path<String>) -> Reply {
    presence::remove(&app.hub, &id)?;
    done()
}
#[derive(Deserialize)]
struct SetPresence {
    home: bool,
}
async fn set_presence(State(app): State<Arc<App>>, Extension(user): Extension<User>, Path(id): Path<String>, Json(b): Json<SetPresence>) -> Reply {
    presence::may_speak_for(&app.hub, &id, &user)?;
    presence::signal(&app.hub, &id, b.home, "manual")?;
    done()
}
#[derive(Deserialize)]
struct Limit {
    #[serde(default = "hundred")]
    limit: u32,
}
fn hundred() -> u32 {
    100
}
async fn presence_log(State(app): State<Arc<App>>, Query(q): Query<Limit>) -> Reply {
    Ok(Json(json!(presence::log(&app.hub, q.limit)?)))
}

async fn faces_status(State(app): State<Arc<App>>) -> Reply {
    Ok(Json(json!(app.faces.status())))
}
async fn learn_face(State(app): State<Arc<App>>, Path(id): Path<String>, jpeg: Bytes) -> Reply {
    app.faces.learn(id, jpeg.to_vec()).await?;
    done()
}
async fn forget_face(State(app): State<Arc<App>>, Path(id): Path<String>) -> Reply {
    crate::faces::forget(&app.hub, &id)?;
    done()
}

#[derive(Deserialize)]
struct SaveAutomation {
    #[serde(flatten)]
    rule: Automation,
    /// The rule as the browser knew it before the change; absent for a new one.
    base: Option<Automation>,
}
async fn save_automation(State(app): State<Arc<App>>, Json(SaveAutomation { mut rule, base }): Json<SaveAutomation>) -> Reply<Response> {
    if rule.id.is_empty() {
        rule.id = new_id();
    }
    if !app.engine.replace(&rule, base.as_ref())? {
        return Err(Failure(StatusCode::CONFLICT, "someone else has changed this automation, open it again".into()));
    }
    Ok(noted(rule.name.clone(), json!(rule)))
}
async fn remove_automation(State(app): State<Arc<App>>, Path(id): Path<String>) -> Reply {
    app.engine.remove(&id)?;
    done()
}
async fn run_automation(State(app): State<Arc<App>>, Extension(user): Extension<User>, Path(id): Path<String>) -> Reply {
    let a = app.engine.list()?.into_iter().find(|a| a.id == id).ok_or_else(|| anyhow::anyhow!("no such automation"))?;
    if !a.enabled && !user.admin {
        return Err(Failure(StatusCode::FORBIDDEN, "an administrator has switched this automation off".into()));
    }
    Ok(Json(json!({ "errors": app.engine.run_for(a).await })))
}

#[derive(Deserialize)]
struct Sentence {
    text: String,
    #[serde(default)]
    lang: String,
    /// The room that is open on the screen.
    room: Option<String>,
}
async fn hear(
    State(app): State<Arc<App>>,
    Extension(user): Extension<User>,
    Extension(session): Extension<Session>,
    from: Caller,
    Json(s): Json<Sentence>,
) -> Reply {
    Ok(Json(understand(&app, &user, &session, &from, s).await?))
}
const ASSISTANT_OFF: &str = "an administrator has not switched the assistant on";
async fn understand(app: &Arc<App>, user: &User, session: &Session, from: &Caller, s: Sentence) -> anyhow::Result<Value> {
    anyhow::ensure!(app.hub.settings().assistant, ASSISTANT_OFF);
    let by = Speaker { talk: &session.id, user, ip: &from.ip.to_string(), lang: &s.lang, here: s.room.as_deref() };
    Ok(json!(app.assistant.hear(&app.hub, &app.engine, by, &s.text).await?))
}

/// The languages the hub understands: `ready` when they are spoken, `understood` when they are written.
async fn languages(State(app): State<Arc<App>>) -> Reply {
    Ok(Json(json!({ "ready": app.speech.ready(), "understood": crate::assistant::languages() })))
}
#[derive(Deserialize)]
struct Spoken {
    lang: String,
    room: Option<String>,
}
/// Somebody has said a sentence. An empty recording only gets the model ready.
async fn listen(
    State(app): State<Arc<App>>,
    Extension(user): Extension<User>,
    Extension(session): Extension<Session>,
    from: Caller,
    Query(s): Query<Spoken>,
    sound: Bytes,
) -> Reply {
    let text = words_of(&app, &s.lang, &sound).await?;
    if sound.is_empty() {
        return done();
    }
    let mut reply = understand(&app, &user, &session, &from, Sentence { text: text.clone(), lang: s.lang, room: s.room }).await?;
    reply["heard"] = json!(text);
    Ok(Json(reply))
}
async fn words_of(app: &App, lang: &str, sound: &[u8]) -> anyhow::Result<String> {
    anyhow::ensure!(app.hub.settings().assistant, ASSISTANT_OFF);
    let text = app.speech.hear(lang, sound).await?;
    anyhow::ensure!(sound.is_empty() || !text.is_empty(), "I did not hear any words");
    Ok(text)
}
async fn speech_packs(State(app): State<Arc<App>>) -> Reply {
    Ok(Json(json!(app.speech.list())))
}
async fn load_speech(State(app): State<Arc<App>>, Path(id): Path<String>) -> Reply {
    app.speech.download(&id)?;
    done()
}
async fn remove_speech(State(app): State<Arc<App>>, Path(id): Path<String>) -> Reply {
    app.speech.remove(&id).await?;
    done()
}

async fn keys(State(app): State<Arc<App>>) -> Reply {
    Ok(Json(json!(auth::keys(&app.hub.db)?)))
}
#[derive(Deserialize)]
struct NewKey {
    name: String,
    can: String,
}
async fn add_key(State(app): State<Arc<App>>, Extension(user): Extension<User>, Json(k): Json<NewKey>) -> Reply<Response> {
    let key = auth::add_key(&app.hub.db, &user, &k.name, &k.can)?;
    Ok(noted(format!("{} ({})", k.name.trim(), k.can), json!({ "key": key })))
}
async fn remove_key(State(app): State<Arc<App>>, Path(id): Path<String>) -> Reply {
    auth::remove_key(&app.hub.db, &id)?;
    done()
}
/// For programs: no session, no cookie, only a key.
async fn mcp(State(app): State<Arc<App>>, from: Caller, headers: HeaderMap, body: Bytes) -> Response {
    let given = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.split_once(' '));
    let key = given.filter(|(kind, _)| kind.eq_ignore_ascii_case("bearer")).and_then(|(_, k)| auth::key(&app.hub.db, k.trim()));
    let Some(key) = key else {
        return ([(header::WWW_AUTHENTICATE, "Bearer")], Failure(StatusCode::UNAUTHORIZED, "make a key in the hub's settings".into()))
            .into_response();
    };
    // Carried through even if the program hangs up, as everything that changes something.
    let job = tokio::spawn(async move { crate::mcp::answer(&app, &key, &from.ip.to_string(), &headers, &body).await });
    match job.await {
        Ok((status, Some(said))) => (status, [(header::CACHE_CONTROL, "no-store")], Json(said)).into_response(),
        Ok((status, None)) => status.into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn automation_log(State(app): State<Arc<App>>, Query(q): Query<Limit>) -> Reply {
    Ok(Json(json!(app.engine.log(q.limit)?)))
}

async fn footage_list(State(app): State<Arc<App>>, Query(q): Query<footage::Want>) -> Reply {
    Ok(Json(json!(footage::list(&app.hub, &q)?)))
}
#[derive(Deserialize)]
struct Shown {
    /// The photo in the size of a list.
    small: Option<String>,
}
/// `57.jpg` or `57.mp4`, in parts when asked for.
async fn footage_file(
    State(app): State<Arc<App>>,
    Extension(user): Extension<User>,
    from: Caller,
    Path(file): Path<String>,
    Query(q): Query<Shown>,
    headers: HeaderMap,
) -> Reply<Response> {
    let gone = || Failure(StatusCode::NOT_FOUND, "this recording is gone".into());
    let (id, ext) = file.split_once('.').and_then(|(id, ext)| Some((id.parse::<i64>().ok()?, ext))).ok_or_else(gone)?;
    let mime = match ext {
        "jpg" => "image/jpeg",
        "mp4" => "video/mp4",
        _ => return Err(gone()),
    };
    let small = q.small.is_some() && ext == "jpg";
    let path = if small { footage::small(&app.hub, id).await } else { footage::path(&app.hub, id, ext) };
    let wanted = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).map(String::from);
    let (part, len, bytes) = tokio::task::spawn_blocking(move || -> std::io::Result<_> {
        use std::io::{Read, Seek, SeekFrom};
        let mut f = std::fs::File::open(path)?;
        let len = f.metadata()?.len();
        let part = footage::range(wanted.as_deref(), len);
        let (from, to) = match part {
            Some(Ok(ends)) => ends,
            Some(Err(())) => return Ok((part, len, vec![])),
            None => (0, len.saturating_sub(1)),
        };
        let mut bytes = vec![];
        f.seek(SeekFrom::Start(from))?;
        f.take(to + 1 - from).read_to_end(&mut bytes)?;
        Ok((part, len, bytes))
    })
    .await
    .map_err(anyhow::Error::from)?
    .map_err(|_| gone())?;
    // The administrator sees in the journal what the guards have watched. The small photos of the list are not worth a line each.
    if user.guard
        && !small
        && let Some(f) = footage::one(&app.hub, id)
    {
        let camera = app.hub.device(&f.device_id).map_or(f.device_id, |d| d.name);
        let at = chrono::DateTime::from_timestamp_millis(f.t).unwrap_or_default().with_timezone(&chrono::Local);
        let about = format!("{camera}, {}", at.format("%Y-%m-%d %H:%M:%S"));
        journal::note_once(&app.hub.db, &user.name, &from.ip.to_string(), "footage", &about);
    }
    let mut res = ([(header::CONTENT_TYPE, mime), (header::ACCEPT_RANGES, "bytes")], bytes).into_response();
    if let Some(part) = part {
        let (status, text) = match part {
            Ok((a, b)) => (StatusCode::PARTIAL_CONTENT, format!("bytes {a}-{b}/{len}")),
            Err(()) => (StatusCode::RANGE_NOT_SATISFIABLE, format!("bytes */{len}")),
        };
        *res.status_mut() = status;
        res.headers_mut().insert(header::CONTENT_RANGE, HeaderValue::from_str(&text).map_err(anyhow::Error::from)?);
    }
    Ok(res)
}

async fn notifications(State(app): State<Arc<App>>, Query(q): Query<Limit>) -> Reply {
    let c = app.hub.db.lock();
    let mut s = c
        .prepare("SELECT id, t, level, title, body, read, footage, device_id FROM notifications ORDER BY id DESC LIMIT ?1")
        .map_err(anyhow::Error::from)?;
    let rows = s.query_map([q.limit.min(500)], |r| {
        Ok(json!({ "id": r.get::<_, i64>(0)?, "t": r.get::<_, i64>(1)?, "level": r.get::<_, String>(2)?, "title": r.get::<_, String>(3)?,
            "body": r.get::<_, String>(4)?, "read": r.get::<_, bool>(5)?, "footage": r.get::<_, Option<i64>>(6)?,
            "deviceId": r.get::<_, Option<String>>(7)? }))
    });
    let rows = rows.and_then(|r| r.collect::<rusqlite::Result<Vec<_>>>()).map_err(anyhow::Error::from)?;
    Ok(Json(json!(rows)))
}
async fn read_notifications(State(app): State<Arc<App>>) -> Reply {
    // Told before the next one can be written: that one is not read yet.
    let c = app.hub.db.lock();
    c.execute("UPDATE notifications SET read=1 WHERE read=0", []).map_err(anyhow::Error::from)?;
    app.hub.emit(Event::Read);
    done()
}

// ── Plugins ───────────────────────────────────────────────────────────────────

async fn plugins(State(app): State<Arc<App>>) -> Reply {
    Ok(Json(json!(app.plugins.list())))
}
async fn install_plugin(State(app): State<Arc<App>>, zip: Bytes) -> Reply<Response> {
    let p = json!(app.plugins.install(zip).await?);
    Ok(noted(format!("{} {}", p["id"].as_str().unwrap_or_default(), p["version"].as_str().unwrap_or_default()), p))
}
#[derive(Deserialize)]
struct Approve {
    permissions: Vec<String>,
}
async fn enable_plugin(State(app): State<Arc<App>>, Path(id): Path<String>, Json(b): Json<Approve>) -> Reply {
    app.plugins.enable(&id, b.permissions).await?;
    done()
}
async fn disable_plugin(State(app): State<Arc<App>>, Path(id): Path<String>) -> Reply {
    app.plugins.disable(&id).await?;
    done()
}
async fn configure_plugin(State(app): State<Arc<App>>, Path(id): Path<String>, Json(values): Json<Map<String, Value>>) -> Reply {
    app.plugins.configure(&id, values).await?;
    done()
}
async fn uninstall_plugin(State(app): State<Arc<App>>, Path(id): Path<String>) -> Reply {
    app.plugins.uninstall(&id).await?;
    done()
}

// ── Backup ────────────────────────────────────────────────────────────────────

async fn backup(State(app): State<Arc<App>>) -> Reply<Response> {
    app.hub.flush()?;
    let path = app.hub.data_dir.join(format!("backup-{}.tmp", new_id()));
    let (a, p) = (app.clone(), path.clone());
    let (size, file) = blocking(move || {
        let made = a.hub.db.backup_to(&p);
        let file = std::fs::File::open(&p);
        // Open it can still be read, and nothing of it stays behind, whatever happens to the download.
        let _ = std::fs::remove_file(&p);
        made?;
        let file = file?;
        Ok((file.metadata()?.len(), file))
    })
    .await?;
    // Piece by piece, like the way back.
    let pieces = futures_util::stream::try_unfold(tokio::fs::File::from_std(file), |mut file| async move {
        let mut piece = vec![0; 64 << 10];
        let n = file.read(&mut piece).await?;
        piece.truncate(n);
        Ok::<_, std::io::Error>((n > 0).then_some((piece, file)))
    });
    let name = format!("attachment; filename=\"domochek-{}.db\"", chrono::Local::now().format("%Y-%m-%d"));
    let about = [
        (header::CONTENT_TYPE, "application/vnd.sqlite3".to_string()),
        (header::CONTENT_DISPOSITION, name),
        (header::CONTENT_LENGTH, size.to_string()),
    ];
    Ok((about, Body::from_stream(pieces)).into_response())
}

/// Checks the file, puts it next to the database and restarts: `main` swaps it in before opening anything.
async fn restore(State(app): State<Arc<App>>, req: Request) -> Reply {
    let dir = app.hub.data_dir.clone();
    let tmp = dir.join(format!("restore-{}.tmp", new_id()));
    // Piece by piece: a hub with little memory has no room for the whole file.
    let received = async {
        let (mut file, mut body) = (tokio::fs::File::create(&tmp).await?, req.into_limited_body().into_data_stream());
        while let Some(piece) = body.next().await {
            file.write_all(&piece.map_err(|_| anyhow::anyhow!("the file is too large, or the connection broke"))?).await?;
        }
        file.sync_all().await.map_err(anyhow::Error::from)
    };
    if let Err(e) = received.await {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    blocking(move || {
        // Opened the way the next start will do it: a file that fails there would lock the owner out.
        let opens = || {
            let db = Db::open(&tmp)?;
            db.forget_the_past(&dir.join("domochek.db"))?;
            Hub::new(db, dir.clone())?.plan().map(drop)
        };
        let check = crate::db::check_backup(&tmp).and_then(|_| opens());
        if check.is_err() {
            for more in ["tmp", "tmp-wal", "tmp-shm"] {
                let _ = std::fs::remove_file(tmp.with_extension(more));
            }
        }
        check?;
        std::fs::rename(&tmp, dir.join("restore.db"))?;
        Ok(())
    })
    .await?;
    app.stop.notify_one();
    done()
}

// ── Web UI ────────────────────────────────────────────────────────────────────

#[derive(RustEmbed)]
#[folder = "web/dist"]
#[allow_missing = true]
struct Assets;

async fn assets(method: Method, uri: Uri) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let path = uri.path().trim_start_matches('/');
    // Pages are routed in the browser: anything that is not a file is the app itself.
    let (name, file) = match Assets::get(path) {
        Some(f) => (path, f),
        None if path.starts_with("assets/") => return StatusCode::NOT_FOUND.into_response(),
        None => match Assets::get("index.html") {
            Some(f) => ("index.html", f),
            None => return (StatusCode::NOT_FOUND, "The web UI is not built. Run: cd web && npm ci && npm run build").into_response(),
        },
    };
    // Vite puts a content hash into the names under assets/.
    let cache = if name.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    let mime = mime_guess::from_path(name).first_or_octet_stream();
    ([(header::CONTENT_TYPE, mime.as_ref()), (header::CACHE_CONTROL, cache)], file.data).into_response()
}

async fn ca(State(app): State<Arc<App>>) -> Response {
    let headers = [(header::CONTENT_TYPE, "application/x-x509-ca-cert"), (header::CONTENT_DISPOSITION, "attachment; filename=\"domochek-ca.crt\"")];
    (headers, app.ca_pem.clone()).into_response()
}

/// The whole interface on a port of its own.
#[cfg(test)]
pub async fn serve(hub: Arc<Hub>, makers: Vec<Arc<Made>>) -> (Arc<App>, String) {
    let app = Arc::new(App {
        engine: crate::automation::Engine::new(hub.clone()),
        faces: crate::faces::Faces::new(hub.clone()),
        assistant: Default::default(),
        speech: crate::speech::Speech::new(hub.clone()).unwrap(),
        plugins: crate::adapters::plugin::Plugins::new(hub.clone()),
        config: Config { data: hub.data_dir.clone(), host: "domochek.local".into(), http_port: 80, https_port: 443, other_hosts: vec![] },
        certificate: crate::cert::Certificate::new(hub.clone()),
        hub,
        makers,
        ca_pem: String::new(),
        gate: Default::default(),
        hashing: Arc::new(tokio::sync::Semaphore::new(1)),
        revoked: Default::default(),
        stop: Default::default(),
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap().to_string();
    let router = router(app.clone()).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, router).await });
    (app, at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_home_names_are_accepted() {
        let config =
            Config { data: "x".into(), host: "domochek.local".into(), http_port: 80, https_port: 443, other_hosts: vec!["home.example.org".into()] };
        for good in
            ["domochek.local", "Domochek.local.:8080", "192.168.1.5:80", "[fe80::1]:443", "localhost:5173", "pi", "hub.lan", "home.example.org"]
        {
            assert!(own_host(good, &config), "{good}");
        }
        for bad in ["evil.example", "192.168.1.5.nip.io", "domochek.local.evil.com:80"] {
            assert!(!own_host(bad, &config), "{bad}");
        }
        let page = |origin, host, secure| own_page(origin, host, secure, &config);
        assert!(page("http://domochek.local:8080", "domochek.local:8080", false) && page("https://pi", "pi", true));
        // Behind a proxy that takes care of HTTPS and asks for the hub by its inner address.
        assert!(page("https://home.example.org:8443", "127.0.0.1:8080", false));
        assert!(
            !page("http://domochek.local:5173", "domochek.local:8080", false)
                && !page("https://evil.example", "domochek.local", false)
                && !page("null", "pi", false)
        );
        assert!(!page("http://domochek.local", "domochek.local", true), "a plain page may be anybody's");
    }

    #[test]
    fn a_proxy_on_this_machine_names_the_client() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        let config = |other_hosts| Config { data: "x".into(), host: "domochek.local".into(), http_port: 80, https_port: 443, other_hosts };
        let (alone, behind) = (config(vec![]), config(vec!["home.example.org".into()]));
        let mut headers = HeaderMap::new();
        assert_eq!(client(ip("127.0.0.1"), &headers, &behind), ip("127.0.0.1"));
        headers.insert("x-forwarded-for", HeaderValue::from_static("1.2.3.4, 192.168.1.7"));
        assert_eq!(client(ip("127.0.0.1"), &headers, &behind), ip("192.168.1.7"));
        assert_eq!(client(ip("192.168.1.9"), &headers, &behind), ip("192.168.1.9"));
        headers.append("x-forwarded-for", HeaderValue::from_static("192.168.1.8"));
        assert_eq!(client(ip("127.0.0.1"), &headers, &behind), ip("192.168.1.8"), "the first line was written by the caller");
        assert_eq!(client(ip("127.0.0.1"), &headers, &alone), ip("127.0.0.1"), "without a proxy a local program has made it up");
    }

    /// The routes as they are written in this very file, so that a new one is tested the moment it exists.
    fn routes() -> Vec<(&'static str, &'static str, Method)> {
        let text = include_str!("api.rs");
        let text = &text[text.find("pub fn router(").unwrap()..text.find("// ── Access").unwrap()];
        let (mut group, mut all) = ("", vec![]);
        for line in text.lines() {
            if let Some(name) = line.trim().strip_prefix("let ") {
                group = name.split(' ').next().unwrap();
            } else if line.trim() == "Router::new()" {
                group = "outside";
            }
            let Some((path, handlers)) = line.split_once(".route(\"").and_then(|(_, r)| r.split_once('"')) else { continue };
            for (word, method) in
                [("get(", Method::GET), ("post(", Method::POST), ("put(", Method::PUT), ("patch(", Method::PATCH), ("delete(", Method::DELETE)]
            {
                if handlers.contains(&format!(" {word}")) || handlers.contains(&format!(".{word}")) {
                    all.push((group, path, method));
                }
            }
        }
        all
    }

    /// Everything the hub answers, as a stranger, a member, an administrator and somebody else's web page.
    #[tokio::test(flavor = "multi_thread")]
    async fn every_route_knows_who_may_call_it() {
        let (app, at) = serve(Hub::new(Db::memory(), std::env::temp_dir().join(format!("domochek-routes-{}", new_id()))).unwrap(), vec![]).await;
        std::fs::create_dir_all(&app.hub.data_dir).unwrap();
        let db = &app.hub.db;
        let owner = auth::add_user(db, "Anna", "correct horse", true, true).unwrap();
        let member = auth::add_user(db, "Ben", "battery staple", false, false).unwrap();
        let guard = auth::add_guard(db, "Gus", "night watchman").unwrap();
        let http = reqwest::Client::new();
        let call = async |method: &Method, path: &str, headers: &[(&str, &str)]| {
            let path = if ["/ca.crt", "/ocpp", "/mcp"].iter().any(|p| path.starts_with(p)) { path.to_string() } else { format!("/api{path}") };
            let mut r = http.request(method.clone(), format!("http://{at}{}", path.replace(['{', '}'], "")));
            for (k, v) in headers {
                r = r.header(*k, *v);
            }
            r.send().await.unwrap().status().as_u16()
        };
        // A session of its own for every call: some of them end it.
        let signed_in = |u: &User, typed_long_ago: bool| {
            let token = auth::open_session(db, u, "192.168.1.7", "test", false).unwrap();
            if typed_long_ago {
                db.lock().execute("UPDATE sessions SET confirmed=0", []).unwrap();
            }
            format!("domochek={token}")
        };
        let all = routes();
        assert_eq!(all.len(), 81, "a route that is missing here was not understood by `routes`; otherwise count again");
        let open: Vec<_> =
            all.iter().filter(|(g, ..)| !["everyone", "member", "admin", "owner"].contains(g)).map(|(_, p, m)| format!("{m} {p}")).collect();
        let known =
            ["POST /setup", "POST /login", "GET /here/{key}", "POST /here/{key}", "GET /status", "GET /ca.crt", "GET /ocpp/{id}", "POST /mcp"];
        assert_eq!(open, known, "whoever opens another route to everybody has to say so here");

        // The list for people says the same: one part for each group.
        let parts: Vec<&str> = include_str!("../docs/security.md").split("\n### ").collect();
        let part = |title: &str| *parts.iter().find(|p| p.lines().next() == Some(title)).unwrap();
        for (group, path, method) in &all {
            let name = format!("{method} {path}");
            let title = match *group {
                "everyone" => "Guard",
                "member" => "Member",
                "admin" => "Administrator",
                "owner" => "Administrator who has typed the password in the last ten minutes",
                _ => "Open",
            };
            assert!(part(title).contains(&format!("`{name}`")), "{name} is missing in docs/security.md under “{title}”");
            assert_eq!(call(method, path, &[("host", "evil.example")]).await, 421, "{name} under a foreign name");
            if open.contains(&name) {
                continue;
            }
            assert_eq!(call(method, path, &[]).await, 401, "{name} without a session");
            assert_eq!(call(method, path, &[("cookie", "domochek=made-up")]).await, 401, "{name} with a made-up session");
            let ben = call(method, path, &[("cookie", &signed_in(&member, false))]).await;
            assert_eq!(ben == 403, !["everyone", "member"].contains(group), "{name} as a member: {ben}");
            let gus = call(method, path, &[("cookie", &signed_in(&guard, false))]).await;
            assert_eq!(gus == 403, *group != "everyone", "{name} as a guard: {gus}");
            let anna = call(method, path, &[("cookie", &signed_in(&owner, true))]).await;
            assert_eq!(anna == 428, *group == "owner" || name == "GET /confirm", "{name} without the password: {anna}");
            assert!(anna != 401 && anna != 403, "{name} as an administrator: {anna}");
            if *method != Method::GET {
                let page = [("cookie", &*signed_in(&owner, false)), ("origin", "http://evil.example")];
                assert_eq!(call(method, path, &page).await, 403, "{name} from another site");
            }
        }
        assert_eq!(auth::users(db).unwrap().len(), 3);
        let tried = journal::list(db, None, 500).unwrap();
        assert!(tried.iter().any(|l| l["who"] == "Ben" && l["what"] == "DELETE /users/{id}" && l["ok"] == false), "refusals are written down");
        std::fs::remove_dir_all(&app.hub.data_dir).unwrap();
    }

    #[tokio::test]
    async fn a_session_that_ends_takes_its_live_connection_along() {
        use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
        let hub = Hub::new(Db::memory(), std::env::temp_dir()).unwrap();
        let mqtt = crate::settings::Mqtt { username: "broker-user".into(), password: "broker-secret".into(), ..Default::default() };
        hub.save_settings(Settings { mqtt: Some(mqtt), ..Default::default() }).unwrap();
        let (app, at) = serve(hub, vec![]).await;
        let (anna, ben) = (
            auth::add_user(&app.hub.db, "Anna", "correct horse", true, true).unwrap(),
            auth::add_user(&app.hub.db, "Ben", "battery staple", false, false).unwrap(),
        );
        let dial = async |u: &User| {
            let token = auth::open_session(&app.hub.db, u, "", "", false).unwrap();
            let mut req = format!("ws://{at}/api/ws").into_client_request().unwrap();
            req.headers_mut().insert("cookie", format!("domochek={token}").parse().unwrap());
            tokio_tungstenite::connect_async(req).await.unwrap().0
        };
        async fn next(ws: &mut (impl futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin)) -> Option<Value> {
            use futures_util::StreamExt;
            loop {
                match tokio::time::timeout(Duration::from_secs(5), ws.next()).await.expect("nothing happens") {
                    Some(Ok(Message::Text(t))) => return Some(serde_json::from_str(&t).unwrap()),
                    Some(Ok(Message::Close(_)) | Err(_)) | None => return None,
                    _ => {}
                }
            }
        }
        let (mut hers, mut his) = (dial(&anna).await, dial(&ben).await);
        let (hers_now, his_now) = (next(&mut hers).await.unwrap(), next(&mut his).await.unwrap());
        assert!(!hers_now.to_string().contains("broker-secret") && hers_now["settings"]["mqtt"]["username"] == "broker-user");
        assert_eq!(
            (&his_now["user"]["name"], &his_now["settings"]["mqtt"], &his_now["settings"]["go2rtcUrl"]),
            (&json!("Ben"), &Value::Null, &json!(""))
        );
        // What administrators search for stays with them.
        app.hub.emit(Event::DiscoveryDone { session: "s".into(), errors: vec![] });
        app.hub.emit(Event::Automations);
        assert_eq!(
            (next(&mut hers).await.unwrap()["type"].clone(), next(&mut his).await.unwrap()["type"].clone()),
            (json!("discovery_done"), json!("automations"))
        );

        auth::remove_user(&app.hub.db, &ben.id).unwrap();
        app.revoked.send_replace(());
        app.hub.emit(Event::Automations);
        assert_eq!(next(&mut his).await, None, "a removed account hears nothing more");
        assert!(next(&mut hers).await.is_some());
    }

    #[tokio::test]
    async fn a_guard_sees_the_cameras_and_leaves_a_trace() {
        let dir = std::env::temp_dir().join(format!("domochek-guard-{}", new_id()));
        let hub = Hub::new(Db::memory(), dir.clone()).unwrap();
        hub.save_settings(Settings { lang: "ru".into(), assistant: true, currency: "RUB".into(), ..Default::default() }).unwrap();
        for (id, kind) in [("cam", "camera"), ("lamp", "light"), ("door", "lock")] {
            let (state, capabilities) = (Default::default(), vec![]);
            let (key, name) = (id.to_string(), format!("The {id}"));
            hub.insert_for_test(crate::model::Device {
                id: id.into(),
                name,
                kind: kind.into(),
                adapter: "demo".into(),
                model: None,
                key,
                config: json!({}),
                capabilities,
                price: None,
                online: true,
                last_seen: None,
                state,
            });
        }
        let (app, at) = serve(hub, vec![]).await;
        let gus = auth::add_guard(&app.hub.db, "Gus", "night watchman").unwrap();
        assert!(!gus.admin && gus.guard && auth::users(&app.hub.db).unwrap()[0].guard);

        let now = snapshot_of(&app, &gus).unwrap();
        let mut seen: Vec<&str> = now["devices"].as_array().unwrap().iter().map(|d| d["id"].as_str().unwrap()).collect();
        seen.sort();
        assert_eq!(seen, ["cam", "door"]);
        assert_eq!(
            (&now["settings"]["lang"], &now["settings"]["assistant"], &now["settings"]["currency"]),
            (&json!("ru"), &json!(false), &json!("EUR"))
        );
        let state = |id: &str| Event::State { device_id: id.into(), state: Default::default(), online: true, ts: 0 };
        let news =
            |level: &str| Event::Notification { id: 1, t: 0, level: level.into(), title: "".into(), body: "".into(), footage: None, device_id: None };
        for (e, told) in [
            (state("cam"), true),
            (state("lamp"), false),
            (news("alarm"), true),
            (news("info"), false),
            (Event::People, false),
            (Event::Automations, false),
            (Event::Home { rev: 1 }, false),
        ] {
            assert_eq!(told_to_guards(&app, &e), told, "{e:?}");
        }
        assert!(camera_for(&app, &gus, "lamp").is_err() && camera_for(&app, &gus, "cam").is_ok());

        app.hub
            .db
            .lock()
            .execute("INSERT INTO footage(id, device_id, t, label, photo, clip) VALUES(5, 'cam', 1766671380000, 'person', 1, 1)", [])
            .unwrap();
        std::fs::create_dir_all(dir.join("footage")).unwrap();
        for ext in ["jpg", "mp4"] {
            std::fs::write(footage::path(&app.hub, 5, ext), "0123456789").unwrap();
        }
        let ben = auth::add_user(&app.hub.db, "Ben", "battery staple", false, false).unwrap();
        let http = reqwest::Client::new();
        for (user, file, lines) in
            [(&ben, "5.mp4", 0), (&gus, "5.jpg?small=1", 0), (&gus, "5.mp4?small=1", 1), (&gus, "5.mp4", 1), (&gus, "5.jpg", 1)]
        {
            let token = auth::open_session(&app.hub.db, user, "", "", false).unwrap();
            let res = http.get(format!("http://{at}/api/footage/{file}")).header("cookie", format!("domochek={token}")).header("range", "bytes=2-4");
            assert_eq!(res.send().await.unwrap().text().await.unwrap(), "234");
            let log = journal::list(&app.hub.db, None, 50).unwrap();
            assert_eq!(log.len(), lines, "{file} by {}", user.name);
            if let Some(l) = log.first() {
                assert!(l["who"] == "Gus" && l["what"] == "footage" && l["about"].as_str().unwrap().starts_with("The cam, 2025-12-2"), "{l}");
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn guessing_a_password_is_slow_and_leaves_a_trace() {
        let (app, at) = serve(Hub::new(Db::memory(), std::env::temp_dir()).unwrap(), vec![]).await;
        let http = reqwest::Client::new();
        let post = async |path: &str, cookie: &str, body: Value| {
            http.post(format!("http://{at}/api{path}")).header("cookie", cookie).json(&body).send().await.unwrap()
        };
        let made = post("/setup", "", json!({ "name": "Anna", "password": "correct horse" })).await;
        assert_eq!((made.status().as_u16(), made.headers()["cache-control"].to_str().unwrap()), (200, "no-store"));
        let cookie = made.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_string();
        for wrong in 0..5 {
            let res = post(if wrong == 0 { "/confirm" } else { "/login" }, &cookie, json!({ "name": "Anna", "password": "wrong horse" })).await;
            // A mistake while confirming must not look like the end of the session.
            assert_eq!(res.status().as_u16(), if wrong == 0 { 400 } else { 401 });
        }
        assert_eq!(
            post("/login", "", json!({ "name": "Anna", "password": "correct horse" })).await.status().as_u16(),
            429,
            "even the right one waits now"
        );
        let log = journal::list(&app.hub.db, None, 10).unwrap();
        assert_eq!(log.iter().filter(|l| l["ok"] == false && l["who"] == "Anna" && l["ip"] == "127.0.0.1").count(), 5);
    }

    #[tokio::test]
    async fn hanging_up_does_not_undo_an_attempt() {
        let (app, at) = serve(Hub::new(Db::memory(), std::env::temp_dir()).unwrap(), vec![]).await;
        auth::add_user(&app.hub.db, "Anna", "correct horse", true, true).unwrap();
        let hasty = reqwest::Client::builder().timeout(Duration::from_millis(60)).build().unwrap();
        // Somebody typed the password into the field for the name.
        let body = json!({ "name": "battery staple", "password": "x" });
        hasty.post(format!("http://{at}/api/login")).json(&body).send().await.unwrap_err();
        for _ in 0..100 {
            if let Some(l) = journal::list(&app.hub.db, None, 1).unwrap().first() {
                return assert_eq!((&l["who"], &l["ok"]), (&json!("?"), &json!(false)));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the attempt was forgotten");
    }

    #[tokio::test]
    async fn the_plain_address_can_be_closed() {
        let (app, _) = serve(Hub::new(Db::memory(), std::env::temp_dir()).unwrap(), vec![]).await;
        let ask = |path: &str, from: &str, tls: bool| {
            let mut req = Request::get(path).header("host", "domochek.local:80").body(Body::empty()).unwrap();
            req.extensions_mut().insert(ConnectInfo(SocketAddr::new(from.parse().unwrap(), 5)));
            if tls {
                req.extensions_mut().insert(Https);
            }
            only_by_https(&req, &app).map(|r| (r.status().as_u16(), r.headers().get("location").map(|l| l.to_str().unwrap().to_string())))
        };
        assert_eq!(ask("/", "192.168.1.7", false), None);
        app.hub.save_settings(Settings { https_only: true, ..Default::default() }).unwrap();
        assert_eq!(ask("/devices?x=1", "192.168.1.7", false), Some((307, Some("https://domochek.local/devices?x=1".into()))));
        assert_eq!(ask("/api/status", "192.168.1.7", false).unwrap().0, 426);
        for (path, from, tls) in
            [("/", "192.168.1.7", true), ("/", "127.0.0.1", false), ("/ca.crt", "192.168.1.7", false), ("/api/here/k", "192.168.1.7", false)]
        {
            assert_eq!(ask(path, from, tls), None, "{path} from {from}");
        }
    }

    /// Somebody at a browser of their own, who has typed the password a moment ago.
    struct Browser {
        http: reqwest::Client,
        at: String,
        cookie: String,
    }
    impl Browser {
        fn of(app: &App, at: &str, user: &User) -> Self {
            let token = auth::open_session(&app.hub.db, user, "192.168.1.7", "test", false).unwrap();
            Self { http: reqwest::Client::new(), at: at.into(), cookie: format!("domochek={token}") }
        }
        fn asks(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
            self.http.request(method, format!("http://{}/api{path}", self.at)).header("cookie", &self.cookie)
        }
        async fn hears(&self, asked: reqwest::RequestBuilder) -> (u16, Value) {
            let res = asked.send().await.unwrap();
            let (status, body) = (res.status().as_u16(), res.text().await.unwrap());
            (status, serde_json::from_str(&body).unwrap_or(Value::String(body)))
        }
        async fn get(&self, path: &str) -> (u16, Value) {
            self.hears(self.asks(Method::GET, path)).await
        }
        async fn say(&self, method: Method, path: &str, body: Value) -> (u16, Value) {
            self.hears(self.asks(method, path).json(&body)).await
        }
        async fn post(&self, path: &str, body: Value) -> (u16, Value) {
            self.say(Method::POST, path, body).await
        }
        async fn delete(&self, path: &str) -> (u16, Value) {
            self.hears(self.asks(Method::DELETE, path)).await
        }
    }
    fn refused(text: &str) -> (u16, Value) {
        (400, json!({ "error": text }))
    }
    fn ok() -> (u16, Value) {
        (200, json!({ "ok": true }))
    }

    /// A hub in a folder of its own with an administrator, a member and a guard.
    async fn household(makers: bool) -> (Arc<App>, [Browser; 3]) {
        let dir = std::env::temp_dir().join(format!("domochek-api-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let hub = Hub::new(Db::memory(), dir).unwrap();
        hub.add_adapter(Arc::new(crate::adapters::demo::Demo::default()));
        let makers = if makers { crate::adapters::makers::all(&hub).unwrap() } else { vec![] };
        let (app, at) = serve(hub, makers).await;
        let db = &app.hub.db;
        let anna = auth::add_user(db, "Anna", "correct horse", true, true).unwrap();
        let ben = auth::add_user(db, "Ben", "battery staple", false, false).unwrap();
        let gus = auth::add_guard(db, "Gus", "night watchman").unwrap();
        let all = [&anna, &ben, &gus].map(|u| Browser::of(&app, &at, u));
        (app, all)
    }
    /// A virtual device of this kind, found and added as on the page.
    async fn added(app: &App, by: &Browser, kind: &str, name: Value) -> (u16, Value) {
        let mut events = app.hub.events.subscribe();
        assert_eq!(by.post("/discovery", json!({ "session": "a-search", "transport": "demo", "kind": kind })).await, ok());
        let key = loop {
            if let Event::Candidate { candidate, .. } = events.recv().await.unwrap() {
                break candidate.key;
            }
        };
        by.post("/devices", json!({ "session": "a-search", "key": key, "name": name })).await
    }
    fn lines(app: &App) -> Vec<String> {
        let text = |v: &Value| v.as_str().unwrap().to_string();
        journal::list(&app.hub.db, None, 500)
            .unwrap()
            .iter()
            .map(|l| format!("{} {} {}", text(&l["who"]), text(&l["what"]), text(&l["about"])))
            .collect()
    }

    #[tokio::test]
    async fn accounts_and_their_sessions() {
        let (app, [anna, ben, gus]) = household(false).await;
        let (_, all) = anna.get("/sessions").await;
        assert_eq!(all.as_array().unwrap().len(), 3);
        let (_, own) = ben.get("/sessions").await;
        assert_eq!((own.as_array().unwrap().len(), &own[0]["current"]), (1, &json!(true)), "a member sees only their own");
        let hers = all.as_array().unwrap().iter().find(|s| s["current"] == true).unwrap()["id"].as_str().unwrap();
        ben.delete(&format!("/sessions/{hers}")).await;
        assert_eq!(anna.get("/confirm").await, ok(), "and ends only their own");
        anna.delete(&format!("/sessions/{}", own[0]["id"].as_str().unwrap())).await;
        assert_eq!(ben.get("/devices/x/history").await, (401, json!({ "error": "please sign in" })));

        let change = |old: &str, new: &str| gus.post("/password", json!({ "old": old, "new": new }));
        assert_eq!(change("night watchman", "short").await.0, 400);
        assert_eq!(change("wrong", "day watchman").await, refused("the current password is wrong"));
        assert_eq!(change("night watchman", "day watchman").await, ok());
        assert_eq!(gus.get("/sessions").await.0, 401, "a changed password signs out everywhere");
        let again = auth::check_password(&app.hub.db, "Gus", "day watchman").unwrap().unwrap();
        let gus = Browser::of(&app, &gus.at, &again);
        assert_eq!(gus.post("/confirm", json!({ "password": "day watchman" })).await, ok());

        let made = anna.post("/users", json!({ "name": "Cleo", "password": "tall sunflower" })).await;
        assert_eq!((made.0, &made.1["admin"], &made.1["guard"]), (200, &json!(false), &json!(false)));
        let hired = anna.post("/users", json!({ "name": "Hugo", "password": "strong coffee", "guard": true })).await;
        assert_eq!((hired.0, &hired.1["guard"]), (200, &json!(true)));
        assert_eq!(anna.post("/users", json!({ "name": "Eve", "password": "123" })).await.0, 400);
        assert_eq!(anna.delete(&format!("/users/{}", made.1["id"].as_str().unwrap())).await, ok());
        let names: Vec<_> = anna.get("/users").await.1.as_array().unwrap().iter().map(|u| u["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(names, ["Anna", "Ben", "Gus", "Hugo"]);

        assert_eq!(gus.post("/logout", json!({})).await, ok());
        assert_eq!(gus.get("/sessions").await.0, 401);
        let status = async |b: &Browser| b.get("/status").await.1;
        assert_eq!((&status(&gus).await["user"], status(&gus).await.get("version")), (&Value::Null, None), "a stranger learns no version");
        assert_eq!(status(&anna).await["version"], env!("CARGO_PKG_VERSION"));
        let known = lines(&app);
        for line in ["Gus password ", "Gus logout ", "Anna POST /users Cleo", "Anna DELETE /users/{id} Cleo"] {
            assert!(known.contains(&line.to_string()), "{line} is missing in {known:?}");
        }
        let (_, two) = anna.get("/journal?limit=2").await;
        let older = anna.get(&format!("/journal?limit=2&before={}", two[1]["id"])).await.1;
        assert!(two.as_array().unwrap().len() == 2 && older[0]["id"].as_i64() < two[1]["id"].as_i64(), "{two} {older}");
        std::fs::remove_dir_all(&app.hub.data_dir).unwrap();
    }

    #[tokio::test]
    async fn a_device_from_the_search_to_the_end() {
        let (app, [anna, ben, gus]) = household(false).await;
        assert_eq!(anna.post("/discovery", json!({ "session": "a-search", "transport": "pigeons" })).await.0, 400);
        let (status, lamp) = added(&app, &anna, "light", json!("Lamp")).await;
        assert_eq!((status, &lamp["name"], &lamp["kind"]), (200, &json!("Lamp"), &json!("light")));
        let at = |more: &str| format!("/devices/{}{more}", lamp["id"].as_str().unwrap());
        assert_eq!(ben.post(&at("/command"), json!({ "capability": "on", "value": true })).await, ok());
        assert_eq!(app.hub.device(lamp["id"].as_str().unwrap()).unwrap().state["on"], true);
        assert_eq!(ben.post(&at("/command"), json!({ "capability": "wings", "value": true })).await.0, 400);
        assert_eq!(gus.post(&at("/command"), json!({ "capability": "on", "value": false })).await.0, 403);
        let (_, edited) = anna.say(Method::PATCH, &at(""), json!({ "name": "  Desk lamp ", "kind": "plug" })).await;
        assert_eq!((&edited["name"], &edited["kind"]), (&json!("Desk lamp"), &json!("plug")));
        let (_, same) = anna.say(Method::PATCH, &at(""), json!({ "name": "  " })).await;
        assert_eq!(same["name"], "Desk lamp", "an empty name changes nothing");
        assert_eq!(anna.say(Method::PATCH, &at(""), json!({ "answers": { "host": "x" } })).await, refused("this device has no connection settings"));
        assert_eq!(anna.get(&at("/connection")).await, (200, json!([])));

        let (_, meter) = added(&app, &anna, "water_meter", Value::Null).await;
        let water = format!("/devices/{}", meter["id"].as_str().unwrap());
        assert_eq!(anna.say(Method::PATCH, &water, json!({ "price": 2.5 })).await.1["price"], 2.5);
        assert_eq!(anna.say(Method::PATCH, &water, json!({ "price": -1 })).await, refused("prices must be numbers"));
        app.hub.sample();
        let hour = crate::hub::now_ms() - 3_600_000;
        let (status, past) = ben.get(&format!("{water}/history?cap=water&from={hour}&to={}", hour + 7_200_000)).await;
        assert!(status == 200 && past.to_string().len() > 10, "{past}");
        for range in ["day", "month&at=2026-02-28"] {
            assert_eq!(ben.get(&format!("/energy?range={range}")).await.0, 200, "{range}");
        }
        assert_eq!(ben.get("/energy?range=century").await.0, 400);
        assert!(ben.get("/insights").await.1.is_array());
        let table = |of: &str| ben.asks(Method::GET, &format!("/energy.csv?range=day&at=2026-02-28&of={of}&step=hour&lang=ru")).send();
        let sheet = table("water").await.unwrap();
        assert_eq!(sheet.headers()["content-disposition"], "attachment; filename=\"domochek-water-day-2026-02-28.csv\"");
        assert!(
            sheet.headers()["content-type"] == "text/csv; charset=utf-8" && sheet.text().await.unwrap().contains(';'),
            "as a Russian Excel wants it"
        );
        assert_eq!(table("x\"y").await.unwrap().status().as_u16(), 400);

        let (_, other) = added(&app, &anna, "light", json!("New lamp")).await;
        let mut events = app.hub.events.subscribe();
        assert_eq!(anna.post("/discovery", json!({ "session": "a-search", "transport": "demo", "kind": "light" })).await, ok());
        let Event::Candidate { candidate, .. } = events.recv().await.unwrap() else { panic!("nothing was found") };
        let (status, new) = anna.post(&at("/replace"), json!({ "session": "a-search", "key": candidate.key })).await;
        assert_eq!((status, &new["id"], &new["name"]), (200, &lamp["id"], &json!("Desk lamp")), "the same place and name");
        assert_eq!(anna.delete(&format!("/devices/{}", other["id"].as_str().unwrap())).await, ok());
        assert_eq!(anna.delete(&at("")).await, ok());
        assert_eq!(anna.delete(&at("")).await, refused("no such device"));
        assert_eq!(app.hub.devices().len(), 1);
        let known = lines(&app);
        for line in ["Anna POST /devices Lamp", "Anna POST /devices/{id}/replace Desk lamp", "Anna DELETE /devices/{id} New lamp"] {
            assert!(known.contains(&line.to_string()), "{line} is missing in {known:?}");
        }
        std::fs::remove_dir_all(&app.hub.data_dir).unwrap();
    }

    #[tokio::test]
    async fn a_guard_sees_through_a_camera_and_nothing_else() {
        let (app, [anna, _, gus]) = household(false).await;
        let (_, cam) = added(&app, &anna, "camera", json!("Gate")).await;
        let (_, vacuum) = added(&app, &anna, "vacuum", json!("Robot")).await;
        let of = |d: &Value, what: &str| format!("/devices/{}/{what}", d["id"].as_str().unwrap());
        let shot = gus.asks(Method::GET, &of(&cam, "snapshot")).send().await.unwrap();
        assert_eq!((shot.headers()["content-type"].to_str().unwrap(), shot.headers()["cache-control"].to_str().unwrap()), ("image/jpeg", "no-store"));
        assert!(shot.bytes().await.unwrap().starts_with(&[0xff, 0xd8]));
        for what in ["snapshot", "webrtc"] {
            let method = if what == "snapshot" { Method::GET } else { Method::POST };
            assert_eq!(gus.hears(gus.asks(method.clone(), &of(&vacuum, what))).await, refused("no such device"));
            app.hub.edit(cam["id"].as_str().unwrap(), |d| d.adapter = "gone".into()).unwrap();
            assert_eq!(gus.hears(gus.asks(method, &of(&cam, what))).await, refused("the integration is not running"));
            app.hub.edit(cam["id"].as_str().unwrap(), |d| d.adapter = "demo".into()).unwrap();
        }
        assert_eq!(gus.hears(gus.asks(Method::POST, &of(&cam, "webrtc")).body("offer")).await.0, 400, "a virtual camera has no live picture");

        std::fs::create_dir_all(app.hub.data_dir.join("footage")).unwrap();
        let sql = "INSERT INTO footage(id, device_id, t, label, photo, clip) VALUES(5, ?1, 1766671380000, 'person', 1, 1)";
        app.hub.db.lock().execute(sql, [cam["id"].as_str().unwrap()]).unwrap();
        std::fs::write(footage::path(&app.hub, 5, "mp4"), "0123456789").unwrap();
        assert_eq!(gus.get("/footage").await.1[0]["id"], 5);
        let part = async |file: &str, range: &str| {
            let res = gus.asks(Method::GET, &format!("/footage/{file}")).header("range", range).send().await.unwrap();
            let which = res.headers().get("content-range").map(|v| v.to_str().unwrap().to_string());
            (res.status().as_u16(), which, res.text().await.unwrap())
        };
        assert_eq!(part("5.mp4", "bytes=7-").await, (206, Some("bytes 7-9/10".into()), "789".into()));
        assert_eq!(part("5.mp4", "bytes=20-").await, (416, Some("bytes */10".into()), String::new()));
        assert_eq!(part("5.mp4", "seconds=1").await, (200, None, "0123456789".into()));
        for gone in ["5.jpg", "5.txt", "6.mp4", "five.mp4", "5"] {
            assert_eq!(gus.get(&format!("/footage/{gone}")).await, (404, json!({ "error": "this recording is gone" })), "{gone}");
        }
        std::fs::remove_dir_all(&app.hub.data_dir).unwrap();
    }

    #[tokio::test]
    async fn the_plan_and_the_settings() {
        let (app, [anna, _, _]) = household(false).await;
        let plan = crate::plan::sample(&[]);
        let (status, first) = anna.say(Method::PUT, "/home", json!({ "rev": 0, "home": plan })).await;
        assert_eq!((status, &first["rev"]), (200, &json!(1)), "{first}");
        let late = anna.say(Method::PUT, "/home", json!({ "rev": 0, "home": plan })).await;
        assert_eq!(late, (409, json!({ "error": "the plan was changed on another device" })));

        let set = |patch: Value| anna.say(Method::PUT, "/settings", patch);
        assert_eq!(set(json!({ "lang": "ru", "currency": "RUB" })).await, ok());
        assert_eq!((&*app.hub.settings().lang, &*app.hub.settings().currency), ("ru", "RUB"));
        assert!(set(json!({ "historyDays": "many" })).await.1["error"].as_str().unwrap().starts_with("settings: "));
        assert_eq!(set(json!({ "httpsOnly": true })).await, refused("open the hub over HTTPS first, then switch this on"));
        assert!(!app.hub.settings().https_only);
        let both = json!({ "mqtt": { "host": "broker.lan" }, "homeassistant": { "url": "https://bridge.lan:8123", "token": "t" } });
        assert_eq!(set(both).await, ok());
        let now = app.hub.settings();
        assert_eq!((&*now.mqtt.as_ref().unwrap().host, &*now.homeassistant.as_ref().unwrap().token), ("broker.lan", "t"));
        assert_eq!(set(json!({ "go2rtcUrl": "http://192.168.1.9:1984" })).await, ok());
        app.hub.db.lock().execute("UPDATE sessions SET confirmed=0", []).unwrap();
        assert_eq!(
            set(json!({ "go2rtcUrl": "http://evil.lan" })).await,
            (428, json!({ "error": CONFIRM })),
            "it is told the passwords of the cameras"
        );
        assert_eq!(set(json!({ "go2rtcUrl": "http://192.168.1.9:1984", "lang": "en" })).await, ok(), "the same again needs none");
        assert_eq!(app.hub.settings().go2rtc_url, "http://192.168.1.9:1984");
        assert!(lines(&app).contains(&"Anna PUT /settings currency, lang".to_string()), "{:?}", lines(&app));
        assert_eq!(anna.get("/weather").await, (200, Value::Null), "nobody is asked while forecasts are off");

        let (status, now) = anna.get("/certificate").await;
        assert!(status == 200 && now["name"].is_null() && now["step"].is_null(), "{now}");
        app.hub.db.lock().execute("UPDATE sessions SET confirmed=?1", [crate::hub::now_ms()]).unwrap();
        let wish = json!({ "name": "hub", "dns": "duckdns", "token": "t", "terms": false });
        assert!(anna.say(Method::PUT, "/certificate", wish).await.1["error"].as_str().unwrap().contains("accept its terms"));
        assert_eq!(anna.delete("/certificate").await, ok(), "there is nothing to forget, and that is fine");
        std::fs::remove_dir_all(&app.hub.data_dir).unwrap();
    }

    #[tokio::test]
    async fn people_and_their_phones() {
        let (app, [anna, ben, _]) = household(false).await;
        assert_eq!(anna.post("/people", json!({ "name": " " })).await, refused("enter a name of up to 60 characters"));
        let (_, made) = anna.post("/people", json!({ "name": "Ann", "color": 1, "phone": { "key": "guess" } })).await;
        let id = made["id"].as_str().unwrap().to_string();
        assert_eq!(anna.post("/people", json!({ "id": id, "name": "Anna", "color": 2 })).await.1["id"], *id);
        let person = |app: &App| presence::people(&app.hub, "").unwrap()[0].clone();
        assert_eq!((&person(&app)["name"], &person(&app)["color"], &person(&app)["phone"]), (&json!("Anna"), &json!(2), &Value::Null));
        let at = |what: &str| format!("/people/{id}/{what}");
        assert_eq!(ben.post(&at("presence"), json!({ "home": true })).await, ok(), "she has no phone here, so anybody may say it");
        assert_eq!(ben.get("/presence?limit=5").await.1[0]["source"], "manual");

        let (_, linked) = anna.post(&at("phone"), json!({})).await;
        let key = linked["key"].as_str().unwrap().to_string();
        assert_eq!(anna.post(&at("phone"), json!({})).await.1, linked, "her page looks at the key again");
        let log = json!(journal::list(&app.hub.db, None, 50).unwrap()).to_string();
        assert_eq!(log.matches("POST /people/{id}/phone").count(), 1, "nothing was linked by that");
        assert_eq!(ben.post(&at("presence"), json!({ "home": false })).await, refused("this phone was linked from another account"));
        assert_eq!(ben.delete(&at("phone")).await, refused("this phone was linked from another account"));
        // A phone calls without any session.
        let call = async |key: &str| anna.hears(anna.http.get(format!("http://{}/api/here/{key}", anna.at))).await;
        assert_eq!(call("guess").await, (404, json!({ "error": "this link is not valid any more" })));
        assert_eq!(call(&key).await, refused("noticing arrivals by phone is switched off"));
        let on = crate::settings::Presence { enabled: true, ..Default::default() };
        app.hub.save_settings(Settings { presence: on, ..Default::default() }).unwrap();
        assert_eq!(call(&key).await, refused("this phone is not in the home network of the hub"), "this machine is no phone in the Wi-Fi");
        assert_eq!(anna.delete(&at("phone")).await, ok());
        assert_eq!(call(&key).await.0, 404);

        assert_eq!(anna.get("/faces").await.1["status"], "off");
        assert_eq!(anna.hears(anna.asks(Method::POST, &at("faces")).body("jpeg")).await, refused("switch on face recognition first"));
        app.hub.db.lock().execute("INSERT INTO faces(person_id, data) VALUES(?1, x'00')", [&id]).unwrap();
        assert_eq!((person(&app)["faces"].clone(), anna.delete(&at("faces")).await), (json!(1), ok()));
        assert_eq!(person(&app)["faces"], 0);
        assert_eq!(anna.delete(&format!("/people/{id}")).await, ok());
        assert_eq!(presence::people(&app.hub, "").unwrap().len(), 0);
        assert!(lines(&app).contains(&"Anna DELETE /people/{id} Anna".to_string()), "a removed person still has a name in the journal");
        std::fs::remove_dir_all(&app.hub.data_dir).unwrap();
    }

    #[tokio::test]
    async fn rules_messages_and_widgets() {
        let (app, [anna, ben, _]) = household(false).await;
        let rule = json!({ "name": "Good night", "enabled": true, "actions": [{ "type": "notify", "text": "Sleep well" }] });
        let (status, saved) = anna.post("/automations", rule.clone()).await;
        assert_eq!(status, 200);
        let mut next = saved.clone();
        (next["enabled"], next["base"]) = (json!(false), saved.clone());
        assert_eq!(anna.post("/automations", next.clone()).await.1["enabled"], false);
        let late = anna.post("/automations", next).await;
        assert_eq!(late, (409, json!({ "error": "someone else has changed this automation, open it again" })));
        assert_eq!(anna.post("/automations", json!({ "name": "Empty", "enabled": true, "actions": [] })).await, refused("add at least one action"));
        let at = format!("/automations/{}", saved["id"].as_str().unwrap());
        let run = format!("{at}/run");
        assert_eq!(ben.post(&run, json!({})).await, (403, json!({ "error": "an administrator has switched this automation off" })));
        assert_eq!(anna.post(&run, json!({})).await, (200, json!({ "errors": [] })));
        assert_eq!(ben.post("/automations/none/run", json!({})).await, refused("no such automation"));
        assert_eq!(ben.get("/automations/log").await.1.as_array().unwrap().len(), 1);
        let (_, told) = ben.get("/notifications?limit=1").await;
        assert_eq!((&told[0]["body"], &told[0]["read"]), (&json!("Sleep well"), &json!(false)), "{told}");
        assert_eq!(ben.post("/notifications/read", json!({})).await, ok());
        assert_eq!(ben.get("/notifications").await.1[0]["read"], true);
        assert_eq!(anna.delete(&at).await, ok());
        assert!(app.engine.list().unwrap().is_empty());

        assert_eq!(ben.say(Method::PUT, "/widgets", json!(vec!["w"; 101])).await, refused("too many widgets"));
        assert_eq!(ben.say(Method::PUT, "/widgets", json!(["energy", "doors"])).await, ok());
        let his = auth::users(&app.hub.db).unwrap().into_iter().find(|u| u.name == "Ben").unwrap();
        assert_eq!(snapshot_of(&app, &his).unwrap()["widgets"], json!(["energy", "doors"]));
        std::fs::remove_dir_all(&app.hub.data_dir).unwrap();
    }

    #[tokio::test]
    async fn the_assistant_listens_only_when_it_is_on() {
        let (app, [anna, ben, _]) = household(false).await;
        let sentence = json!({ "text": "what is on?", "lang": "en" });
        assert_eq!(ben.post("/assistant", sentence.clone()).await, refused(ASSISTANT_OFF));
        let speak = |lang: &str, sound: Vec<u8>| ben.hears(ben.asks(Method::POST, &format!("/speech?lang={lang}")).body(sound));
        assert_eq!(speak("en", vec![0; 2]).await, refused(ASSISTANT_OFF));
        app.hub.save_settings(Settings { assistant: true, ..Default::default() }).unwrap();
        let (status, said) = ben.post("/assistant", sentence).await;
        assert!(status == 200 && !said["text"].as_str().unwrap().is_empty(), "{said}");
        assert_eq!(speak("en", vec![0; 2]).await, refused("this language is not downloaded yet"));
        let (_, languages) = ben.get("/speech").await;
        assert!(languages["ready"] == json!([]) && languages["understood"].to_string().contains("ru"), "{languages}");
        assert_eq!(anna.get("/speech/packs").await.1[0]["state"], "none");
        assert_eq!(anna.post("/speech/packs/xx", json!({})).await, refused("no such language"));
        assert_eq!(anna.delete("/speech/packs/ru-en").await, ok(), "what is not there is easily taken away");

        let (_, key) = anna.post("/keys", json!({ "name": "Desk", "can": "read" })).await;
        assert!(key["key"].as_str().unwrap().len() > 20);
        let (_, keys) = anna.get("/keys").await;
        assert!(keys[0]["name"] == "Desk" && !keys.to_string().contains(key["key"].as_str().unwrap()), "shown once and never again: {keys}");
        assert_eq!(anna.delete(&format!("/keys/{}", keys[0]["id"].as_str().unwrap())).await, ok());
        assert!(lines(&app).contains(&"Anna DELETE /keys/{id} Desk".to_string()));
        std::fs::remove_dir_all(&app.hub.data_dir).unwrap();
    }

    #[tokio::test]
    async fn makers_and_plugins() {
        let (app, [anna, _, _]) = household(true).await;
        let (_, all) = anna.get("/makers").await;
        assert!(all.as_array().unwrap().iter().any(|m| m["id"] == "ocpp" && m["links"] == json!([])));
        assert_eq!(anna.post("/makers/nobody", json!({})).await, (404, json!({ "error": "no such address" })));
        let given = json!({ "answers": { "charger": "CP1", "password": "short" } });
        assert_eq!(anna.post("/makers/ocpp", given).await.0, 400);
        let given = json!({ "answers": { "charger": "CP1", "password": "long enough for it" } });
        let (status, linked) = anna.post("/makers/ocpp", given).await;
        assert_eq!(status, 200, "{linked}");
        let (_, all) = anna.get("/makers").await;
        let link = all.as_array().unwrap().iter().find(|m| m["id"] == "ocpp").unwrap()["links"][0].clone();
        assert!(!all.to_string().contains("long enough"), "a password never comes back");
        let at = format!("/makers/ocpp/{}", link["id"].as_str().unwrap());
        assert_eq!(anna.post(&at, json!({ "code": "x" })).await.0, 400, "nothing waits for a code");
        // The charger has to know its password, and a browser is no charger.
        let ring = async |password: &str, protocol: &str| {
            let url = format!("http://{}/ocpp/CP1", anna.at);
            let ask = anna.http.get(url).basic_auth("CP1", Some(password)).header("connection", "upgrade").header("upgrade", "websocket");
            let ask = ask.header("sec-websocket-version", "13").header("sec-websocket-key", "x").header("sec-websocket-protocol", protocol);
            let res = ask.send().await.unwrap();
            (res.status().as_u16(), res.headers().get("www-authenticate").map(|v| v.to_str().unwrap().to_string()))
        };
        assert_eq!(ring("long enough for it", "ocpp2.0.1").await, (400, None));
        assert_eq!(ring("a guess", "ocpp1.6").await, (401, Some("Basic realm=\"ocpp\"".into())));
        assert_eq!(anna.delete(&at).await, ok());

        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
        let files = [("plugin.json", include_str!("../plugins/wled/plugin.json")), ("main.py", include_str!("../plugins/wled/main.py"))];
        for (name, text) in files {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            std::io::Write::write_all(&mut zip, text.as_bytes()).unwrap();
        }
        let zip = zip.finish().unwrap().into_inner();
        assert_eq!(anna.hears(anna.asks(Method::POST, "/plugins").body("no zip")).await.0, 400);
        let (status, plugin) = anna.hears(anna.asks(Method::POST, "/plugins").body(zip)).await;
        assert_eq!((status, &plugin["enabled"]), (200, &json!(false)), "{plugin}");
        assert_eq!(anna.get("/plugins").await.1[0]["id"], "wled");
        assert_eq!(anna.post("/plugins/wled/enable", json!({ "permissions": [] })).await.0, 400, "not without what it asks for");
        assert_eq!(anna.say(Method::PUT, "/plugins/wled/settings", json!({ "interval": "9" })).await, ok());
        assert_eq!(anna.get("/plugins").await.1[0]["values"]["interval"], "9");
        assert_eq!(anna.post("/plugins/wled/disable", json!({})).await, ok());
        assert_eq!(anna.delete("/plugins/wled").await, ok());
        assert_eq!(anna.get("/plugins").await.1, json!([]));
        assert!(lines(&app).contains(&format!("Anna POST /plugins wled {}", plugin["version"].as_str().unwrap())));
        std::fs::remove_dir_all(&app.hub.data_dir).unwrap();
    }

    #[tokio::test]
    async fn a_backup_comes_back() {
        let (app, [anna, _, _]) = household(false).await;
        added(&app, &anna, "light", json!("Lamp")).await;
        let res = anna.asks(Method::GET, "/backup").send().await.unwrap();
        assert!(res.headers()["content-disposition"].to_str().unwrap().starts_with("attachment; filename=\"domochek-20"));
        let length: usize = res.headers()["content-length"].to_str().unwrap().parse().unwrap();
        let copy = res.bytes().await.unwrap();
        assert_eq!(copy.len(), length);
        let dir = &app.hub.data_dir;
        let files = || {
            std::fs::read_dir(dir)
                .unwrap()
                .map(|f| f.unwrap().file_name().into_string().unwrap())
                .filter(|f| f.contains("tmp") || f.contains("restore"))
                .collect::<Vec<_>>()
        };
        assert!(files().is_empty(), "no copy stays behind");
        let restore = |body: Vec<u8>| anna.hears(anna.asks(Method::POST, "/restore").body(body));
        assert_eq!(restore(b"holiday photos".to_vec()).await.0, 400);
        let mut torn = copy.to_vec();
        torn.truncate(length / 2);
        assert_ne!(restore(torn).await.0, 200);
        assert!(files().is_empty(), "nothing of a file that is no backup stays: {:?}", files());
        assert!(tokio::time::timeout(Duration::from_millis(50), app.stop.notified()).await.is_err(), "and the hub goes on");
        assert_eq!(restore(copy.to_vec()).await, ok());
        assert_eq!(files(), ["restore.db"]);
        tokio::time::timeout(Duration::from_secs(1), app.stop.notified()).await.expect("the hub starts anew with it");
        let db = Db::open(&dir.join("restore.db")).unwrap();
        assert_eq!(db.list::<Value>("devices").unwrap()[0]["name"], "Lamp");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The live connection of a member and of a guard, event by event.
    #[tokio::test]
    async fn everybody_hears_what_concerns_them() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
        let (app, [anna, ben, gus]) = household(false).await;
        let (_, door) = added(&app, &anna, "lock", json!("Door")).await;
        let dial = async |b: &Browser| {
            let mut req = format!("ws://{}/api/ws", b.at).into_client_request().unwrap();
            req.headers_mut().insert("cookie", b.cookie.parse().unwrap());
            tokio_tungstenite::connect_async(req).await.unwrap().0
        };
        async fn next(ws: &mut (impl futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin)) -> Value {
            loop {
                if let Message::Text(t) = tokio::time::timeout(Duration::from_secs(5), ws.next()).await.expect("nothing happens").unwrap().unwrap() {
                    return serde_json::from_str(&t).unwrap();
                }
            }
        }
        let (mut his, mut watch) = (dial(&ben).await, dial(&gus).await);
        assert_eq!((&next(&mut his).await["devices"][0]["name"], &next(&mut watch).await["home"]["home"]), (&json!("Door"), &Value::Null));
        app.hub.save_settings(Settings { currency: "RUB".into(), ..Default::default() }).unwrap();
        let (to_ben, to_gus) = (next(&mut his).await, next(&mut watch).await);
        assert_eq!((&to_ben["settings"]["currency"], &to_gus["settings"]["currency"]), (&json!("RUB"), &json!("EUR")));
        let (_, made) = anna.post("/people", json!({ "name": "Anna" })).await;
        assert_eq!(next(&mut his).await["people"][0]["home"], Value::Null);
        presence::signal(&app.hub, made["id"].as_str().unwrap(), true, "manual").unwrap();
        let (came, now) = (next(&mut his).await, next(&mut his).await);
        assert_eq!((&came["type"], &came["home"], &now["people"][0]["home"]), (&json!("presence"), &json!(true), &json!(true)));
        app.hub.save_home(0, crate::plan::sample(&[])).unwrap();
        assert_eq!(next(&mut his).await["home"]["rev"], 1);
        // More at once than anybody can be told one by one: then everything as it is now.
        let turned = |on: bool| app.hub.report(door["id"].as_str().unwrap(), Map::from_iter([("lock".into(), json!(on))]));
        (0..5000).for_each(|i| turned(i % 2 == 0));
        while next(&mut his).await["type"] != "snapshot" {}
        // Whoever is called by a wrong name hears nothing at all.
        his.send(Message::Close(None)).await.unwrap();
        loop {
            let heard = next(&mut watch).await;
            if heard["type"] == "snapshot" {
                break assert_eq!(heard["widgets"], Value::Null, "still only what a guard may see");
            }
            assert!(["state", "device"].contains(&heard["type"].as_str().unwrap()), "{heard}");
        }
        std::fs::remove_dir_all(&app.hub.data_dir).unwrap();
    }

    #[tokio::test]
    async fn the_page_itself() {
        let (app, [anna, ..]) = household(false).await;
        let ask = |method: Method, path: &str| anna.http.request(method, format!("http://{}{path}", anna.at)).send();
        let page = ask(Method::GET, "/devices/any").await.unwrap();
        let policy = page.headers()["content-security-policy"].to_str().unwrap().to_string();
        assert!(policy.contains(&format!("ws://{}", anna.at)) && page.headers()["x-content-type-options"] == "nosniff", "{policy}");
        // The page is built apart from the hub, and a hub without one says how to get it.
        if std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/web/dist/index.html")).exists() {
            assert_eq!(
                (page.headers()["cache-control"].to_str().unwrap(), page.headers()["content-type"].to_str().unwrap()),
                ("no-cache", "text/html")
            );
        } else {
            assert!(page.status() == 404 && page.text().await.unwrap().contains("npm run build"));
        }
        assert_eq!(ask(Method::GET, "/assets/gone.js").await.unwrap().status().as_u16(), 404);
        assert_eq!(ask(Method::POST, "/").await.unwrap().status().as_u16(), 405);
        assert_eq!(ask(Method::GET, "/ca.crt").await.unwrap().headers()["content-type"], "application/x-x509-ca-cert");
        assert_eq!(anna.get("/nowhere").await, (404, json!({ "error": "no such address" })));
        std::fs::remove_dir_all(&app.hub.data_dir).unwrap();
    }

    #[tokio::test]
    async fn a_network_that_is_down_is_no_trouble_of_the_hub() {
        let refused = reqwest::Client::new().get("http://127.0.0.1:1").send().await.unwrap_err();
        assert_eq!(Failure::from(anyhow::Error::from(refused).context("gone")).0, StatusCode::BAD_REQUEST);
        let full = std::io::Error::other("disk");
        assert_eq!(Failure::from(anyhow::Error::from(full).context("not saved")).0, StatusCode::INTERNAL_SERVER_ERROR);
    }
}

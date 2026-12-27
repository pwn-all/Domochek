mod adapters;
mod api;
mod assistant;
mod auth;
mod automation;
mod cert;
mod db;
mod faces;
mod footage;
mod hub;
mod journal;
mod mcp;
mod model;
mod models;
mod net;
mod plan;
mod presence;
mod recorder;
mod settings;
mod speech;
mod stats;
mod sun;
mod updates;
mod weather;

use anyhow::{Context, Result};
use axum::{Extension, Router};
use hub::Hub;
use std::{net::SocketAddr, path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::Notify;

pub struct Config {
    pub data: PathBuf,
    pub host: String,
    pub http_port: u16,
    pub https_port: u16,
    /// Extra names the hub is reached by, for example through a reverse proxy.
    pub other_hosts: Vec<String>,
}

impl Config {
    fn from_env() -> Result<Self> {
        let var = |k: &str, default: &str| std::env::var(k).unwrap_or_else(|_| default.into());
        let port = |k: &str, default: &str| var(k, default).parse::<u16>().with_context(|| format!("{k} must be a port number"));
        Ok(Self {
            data: var("DOMOCHEK_DATA", "data").into(),
            host: var("DOMOCHEK_HOST", "domochek.local"),
            http_port: port("DOMOCHEK_HTTP_PORT", "8080")?,
            https_port: port("DOMOCHEK_HTTPS_PORT", "8443")?,
            other_hosts: var("DOMOCHEK_OTHER_HOSTS", "").split(',').map(|h| h.trim().to_string()).filter(|h| !h.is_empty()).collect(),
        })
    }
}

pub struct App {
    pub hub: Arc<Hub>,
    pub engine: Arc<automation::Engine>,
    pub faces: Arc<faces::Faces>,
    pub assistant: assistant::Assistant,
    pub speech: Arc<speech::Speech>,
    pub plugins: Arc<adapters::plugin::Plugins>,
    pub makers: Vec<Arc<adapters::makers::Made>>,
    pub config: Config,
    pub ca_pem: String,
    pub certificate: Arc<cert::Certificate>,
    /// Who is trying to sign in, and how many passwords may be hashed at once.
    pub gate: auth::Gate,
    pub hashing: Arc<tokio::sync::Semaphore>,
    /// Rings when a session has ended, so that its live connection ends at once.
    pub revoked: tokio::sync::watch::Sender<()>,
    pub stop: Notify,
}

/// How long somebody may take to say what they want.
const PATIENCE: Duration = Duration::from_secs(15);

fn main() -> Result<()> {
    // systemd grants the right to use ports 80 and 443. Keep it here: programs the hub starts must not inherit it,
    // and bubblewrap refuses to run with it. Per thread, so this comes before the runtime starts its own.
    unsafe { libc::prctl(libc::PR_CAP_AMBIENT, libc::PR_CAP_AMBIENT_CLEAR_ALL, 0, 0, 0) };
    // The database holds device passwords: only this user may read what the hub writes.
    unsafe { libc::umask(0o077) };
    run()
}

#[tokio::main]
async fn run() -> Result<()> {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,mdns_sd=error".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();
    // Two TLS back ends end up in the dependency tree; rustls refuses to guess between them.
    // ring instead of aws-lc: it cross-compiles for the Pi without extra tools.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();

    let config = Config::from_env()?;
    std::fs::create_dir_all(&config.data).with_context(|| format!("create {}", config.data.display()))?;
    let db_path = config.data.join("domochek.db");
    db::sweep(&config.data);
    let restored = db::restore(&config.data)?;
    if restored {
        tracing::info!("restored from a backup; the previous database is kept as before-restore.db for two weeks");
    }

    let db = db::Db::open(&db_path)?;
    adapters::pins::load(&db)?;
    let hub = Hub::new(db, config.data.clone())?;
    if restored {
        hub.notify("warning", "The backup is in place", "Accounts and passwords are those of the backup. Look through the list of accounts.");
    }
    // Before any device speaks: a leak that began while the hub was off is news.
    let engine = automation::Engine::new(hub.clone());
    tokio::spawn(engine.clone().run());
    tokio::spawn(footage::run(hub.clone()));
    hub.add_adapter(Arc::new(adapters::demo::Demo::default()));
    hub.add_adapter(Arc::new(adapters::mqtt::Mqtt::default()));
    hub.add_adapter(Arc::new(adapters::homeassistant::HomeAssistant::default()));
    hub.add_adapter(Arc::new(adapters::shelly::Shelly::default()));
    hub.add_adapter(Arc::new(adapters::camera::Camera::default()));
    #[cfg(feature = "bluetooth")]
    hub.add_adapter(Arc::new(adapters::bluetooth::Bluetooth::default()));

    let makers = adapters::makers::all(&hub)?;
    makers.iter().for_each(|m| hub.add_adapter(m.clone()));

    let plugins = adapters::plugin::Plugins::new(hub.clone());
    let starting = plugins.clone();
    tokio::spawn(async move { starting.start_enabled().await });

    tokio::spawn(presence::run(hub.clone()));
    let faces = faces::Faces::new(hub.clone());
    tokio::spawn(faces.clone().run());
    tokio::spawn(housekeeping(hub.clone()));
    tokio::spawn(updates::run(hub.clone()));

    let mut ips = net::addresses();
    let mut made = hub::now_ms();
    let certs = net::certificates(&config.data, &config.host, &ips)?;
    let certificate = cert::Certificate::new(hub.clone());
    certificate.set_own(&certs.chain_pem, &certs.key_pem)?;
    tokio::spawn(certificate.clone().keep());
    let (http, https) = (config.http_port, config.https_port);
    let _mdns = net::announce(&config.host, http, https).inspect_err(|e| tracing::warn!("{} will not resolve: {e:#}", config.host)).ok();
    let app = Arc::new(App {
        hub: hub.clone(),
        engine,
        faces,
        assistant: Default::default(),
        speech: speech::Speech::new(hub.clone())?,
        plugins: plugins.clone(),
        makers,
        ca_pem: certs.ca_pem,
        certificate: certificate.clone(),
        config,
        gate: Default::default(),
        hashing: Arc::new(tokio::sync::Semaphore::new(2)),
        revoked: Default::default(),
        stop: Notify::new(),
    });

    let router = api::router(app.clone());
    let handle = axum_server::Handle::new();
    // [::] also takes IPv4, but does not exist where IPv6 is switched off.
    let any: std::net::IpAddr = if std::net::TcpListener::bind("[::]:0").is_ok() { [0u16; 8].into() } else { [0u8; 4].into() };
    let listen = |port| SocketAddr::from((any, port));
    let service = |r: Router| r.into_make_service_with_connect_info::<SocketAddr>();
    #[allow(deprecated)]
    let mut tls = rustls::ServerConfig::builder().with_no_client_auth().with_cert_resolver(certificate.clone());
    tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let tls = axum_server::tls_rustls::RustlsConfig::from_config(Arc::new(tls));
    // A hub may run for years, and its certificate names the addresses it had when it was made.
    let on = app.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let now = net::addresses();
            if now == ips && net::is_good(made, hub::now_ms()) {
                continue;
            }
            let at = hub::now_ms();
            let renewal = net::certificates(&on.config.data, &on.config.host, &now);
            match renewal.and_then(|c| certificate.set_own(&c.chain_pem, &c.key_pem)) {
                Ok(()) => (ips, made) = (now, at),
                Err(e) => tracing::error!("renewing the certificate: {e:#}"),
            }
        }
    });
    let mut plain = axum_server::bind(listen(http)).handle(handle.clone()).first_request_timeout(PATIENCE);
    let mut secure = axum_server::bind_rustls(listen(https), tls).handle(handle.clone()).first_request_timeout(PATIENCE);
    // A thousand connections that say nothing would leave no room for anybody else.
    plain.http_builder().http1().header_read_timeout(PATIENCE);
    secure.http_builder().http1().header_read_timeout(PATIENCE);
    let plain = plain.serve(service(router.clone()));
    let secure = secure.serve(service(router.layer(Extension(api::Https))));
    tracing::info!("open http://{}:{http} (or https on port {https})", app.config.host);
    tracing::info!("fingerprint of the hub's certificate: {}", net::fingerprint(&app.ca_pem)?);

    let stopper = async {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
            _ = app.stop.notified() => {}
        }
        handle.graceful_shutdown(Some(Duration::from_secs(2)));
        Ok::<_, anyhow::Error>(())
    };
    let served = tokio::try_join!(
        async { plain.await.with_context(|| format!("port {http}")) },
        async { secure.await.with_context(|| format!("port {https}")) },
        stopper
    );
    plugins.shutdown_all().await;
    // A device may have been connected anew within the last minute.
    if let Err(e) = adapters::pins::keep(&hub.db) {
        tracing::error!("saving certificates: {e:#}");
    }
    hub.flush()?;
    served.map(drop)
}

async fn housekeeping(hub: Arc<Hub>) {
    let mut tick = tokio::time::interval(Duration::from_secs(60));
    let mut minute = 0u64;
    loop {
        tick.tick().await;
        hub.sample();
        if let Err(e) = adapters::pins::keep(&hub.db) {
            tracing::error!("saving certificates: {e:#}");
        }
        // Writing every five minutes is gentle on an SD card; a clean stop loses nothing.
        if minute % 5 == 4
            && let Err(e) = hub.flush()
        {
            tracing::error!("saving history: {e:#}");
        }
        if minute.is_multiple_of(360) {
            let s = hub.settings();
            if let Err(e) = recorder::prune(&hub.db, hub::now_ms(), s.history_days, s.presence.history_days) {
                tracing::error!("cleaning up history: {e:#}");
            }
            if let Err(e) = auth::prune(&hub.db) {
                tracing::error!("cleaning up sessions: {e:#}");
            }
            footage::tidy(&hub);
            db::drop_replaced(&hub.data_dir, Duration::from_secs(14 * 86_400));
        }
        minute += 1;
    }
}

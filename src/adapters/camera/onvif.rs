use super::{CAMERA, Credentials, body, candidate, parse_url, sight::Sight, xml};
use crate::model::{Candidate, Device};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{SecondsFormat, Utc};
use reqwest::{Client, Url};
use sha1::{Digest, Sha1};
use std::{collections::HashSet, net::SocketAddr, sync::Mutex, time::Duration};
use tokio::{
    net::UdpSocket,
    sync::mpsc::Sender,
    time::{Instant, timeout_at},
};

pub(super) async fn discover(target: SocketAddr, found: Sender<Candidate>) -> Result<()> {
    let id = message_id();
    let probe = format!(
        r#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" xmlns:a="http://schemas.xmlsoap.org/ws/2004/08/addressing" xmlns:d="http://schemas.xmlsoap.org/ws/2005/04/discovery" xmlns:dn="http://www.onvif.org/ver10/network/wsdl">
<s:Header><a:MessageID>urn:uuid:{id}</a:MessageID><a:To>urn:schemas-xmlsoap-org:ws:2005:04:discovery</a:To><a:Action>http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</a:Action></s:Header>
<s:Body><d:Probe><d:Types>dn:NetworkVideoTransmitter</d:Types></d:Probe></s:Body></s:Envelope>"#
    );
    let sock = UdpSocket::bind("0.0.0.0:0").await?;
    sock.send_to(probe.as_bytes(), target).await?;
    let mut buffer = vec![0; 65536];
    let end = Instant::now() + Duration::from_secs(4);
    let mut seen = HashSet::new();
    for _ in 0..512 {
        let Ok(result) = timeout_at(end, sock.recv_from(&mut buffer)).await else { break };
        let (n, peer) = result?;
        if seen.contains(&peer.ip()) {
            continue;
        }
        let Ok(msg) = xml::parse(&buffer[..n]) else { continue };
        for address in msg.addresses {
            if let Ok(url) = parse_url(&address, &["http", "https"])
                && url.host_str() == Some(peer.ip().to_string().as_str())
            {
                found.send(candidate(Some(&url))).await?;
                seen.insert(peer.ip());
                break;
            }
        }
    }
    Ok(())
}

fn message_id() -> String {
    let mut b = rand::random::<[u8; 16]>();
    b[6] = (b[6] & 15) | 0x40;
    b[8] = (b[8] & 63) | 0x80;
    let h = hex::encode(b);
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn security(cred: &Credentials) -> String {
    if cred.username.is_empty() {
        return String::new();
    }
    let created = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
    let nonce = rand::random::<[u8; 16]>();
    let digest = Sha1::new().chain_update(nonce).chain_update(&created).chain_update(&cred.password).finalize();
    let user = escape(&cred.username);
    let password = STANDARD.encode(digest);
    let nonce = STANDARD.encode(nonce);
    format!(
        r#"<wsse:Security s:mustUnderstand="1" xmlns:wsse="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd" xmlns:wsu="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd">
<wsse:UsernameToken><wsse:Username>{user}</wsse:Username>
<wsse:Password Type="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-username-token-profile-1.0#PasswordDigest">{password}</wsse:Password>
<wsse:Nonce EncodingType="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-soap-message-security-1.0#Base64Binary">{nonce}</wsse:Nonce>
<wsu:Created>{created}</wsu:Created></wsse:UsernameToken></wsse:Security>"#
    )
}

async fn soap(client: &Client, url: &Url, cred: &Credentials, method: &str, params: &str) -> Result<xml::Fields> {
    let (service, action) = match method {
        "GetCapabilities" => ("device", method.into()),
        "CreatePullPointSubscription" => ("events", format!("EventPortType/{method}Request")),
        "PullMessages" => ("events", format!("PullPointSubscription/{method}Request")),
        _ => ("media", method.into()),
    };
    let ns = format!("http://www.onvif.org/ver10/{service}/wsdl");
    let mut header = security(cred);
    if service == "events" {
        // Several makers find the subscription by this header only.
        header += &format!(
            r#"<a:Action xmlns:a="http://www.w3.org/2005/08/addressing">{ns}/{action}</a:Action><a:To xmlns:a="http://www.w3.org/2005/08/addressing">{}</a:To>"#,
            escape(url.as_str())
        );
    }
    let message = format!(
        r#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" xmlns:t="{ns}" xmlns:tt="http://www.onvif.org/ver10/schema">
<s:Header>{header}</s:Header><s:Body><t:{method}>{params}</t:{method}></s:Body></s:Envelope>"#
    );
    let response = client
        .post(url.clone())
        .header("Content-Type", format!("application/soap+xml; charset=utf-8; action=\"{ns}/{action}\""))
        .body(message)
        .send()
        .await
        .map_err(|_| anyhow::anyhow!(CAMERA))?;
    xml::parse(&body(response, 1024 * 1024, CAMERA).await?)
}

fn same_host(base: &Url, value: &str, schemes: &[&str]) -> Result<Url> {
    let u = parse_url(value, schemes)?;
    ensure!(u.host_str() == base.host_str(), "Use a stream address on the same host as the camera.");
    Ok(u)
}

async fn uri(client: &Client, media: &Url, cred: &Credentials, token: &str, snapshot: bool) -> Result<Url> {
    let (method, setup, schemes) = if snapshot {
        ("GetSnapshotUri", "", ["http", "https"])
    } else {
        (
            "GetStreamUri",
            "<t:StreamSetup><tt:Stream>RTP-Unicast</tt:Stream><tt:Transport><tt:Protocol>RTSP</tt:Protocol></tt:Transport></t:StreamSetup>",
            ["rtsp", "rtsps"],
        )
    };
    let params = format!("{setup}<t:ProfileToken>{}</t:ProfileToken>", escape(token));
    let reply = soap(client, media, cred, method, &params).await?;
    same_host(media, &reply.uri.context(CAMERA)?, &schemes)
}

pub(super) struct Found {
    pub stream: Url,
    pub sub: Option<Url>,
    pub snapshot: Option<Url>,
    pub events: Option<Url>,
}

/// How long one subscription is used. It ends by itself a minute later, so none has to be renewed or cancelled.
const SUBSCRIBED: Duration = Duration::from_secs(9 * 60);
/// Hears what the camera notices for the time of one subscription. `heard` collects what it can tell apart.
pub(super) async fn listen(sight: &Sight, d: &Device, heard: &Mutex<HashSet<&'static str>>) -> Result<()> {
    let url = &parse_url(d.config["events"].as_str().context(CAMERA)?, &["http", "https"])?;
    let cred = &super::credentials(&d.config)?;
    // The camera holds each question open until something happens.
    let client = crate::net::client().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(35)).build()?;
    let end = Instant::now() + SUBSCRIBED;
    let reply = soap(&client, url, cred, "CreatePullPointSubscription", "<t:InitialTerminationTime>PT10M</t:InitialTerminationTime>").await?;
    let mut address = parse_url(&reply.subscription.context(CAMERA)?, &["http", "https"])?;
    // Cameras behind a router name the address they know; the password goes only to the one the owner entered.
    address.set_host(url.host_str())?;
    while Instant::now() < end {
        let asked = Instant::now();
        let reply = soap(&client, &address, cred, "PullMessages", "<t:Timeout>PT20S</t:Timeout><t:MessageLimit>50</t:MessageLimit>").await?;
        for seen in reply.seen {
            heard.lock().unwrap().insert(seen.label);
            sight.says(&d.id, seen);
        }
        // Not every camera waits as it was asked to.
        tokio::time::sleep(Duration::from_secs(1).saturating_sub(asked.elapsed())).await;
    }
    Ok(())
}

pub(super) async fn profiles(client: &Client, url: Url, cred: &Credentials) -> Result<Found> {
    let reply = soap(client, &url, cred, "GetCapabilities", "<t:Category>All</t:Category>").await?;
    let events = reply.events.as_deref().and_then(|e| same_host(&url, e, &["http", "https"]).ok());
    let media = same_host(&url, &reply.media.context(CAMERA)?, &["http", "https"])?;
    let mut profiles = soap(client, &media, cred, "GetProfiles", "").await?.profiles;
    profiles.sort_by_key(|(_, width)| std::cmp::Reverse(*width));
    let (main, _) = profiles.first().context(CAMERA)?;
    let stream = uri(client, &media, cred, main, false).await?;
    let sub = async {
        let (small, _) = profiles.last()?;
        if small == main {
            return None;
        }
        uri(client, &media, cred, small, false).await.ok()
    };
    let (sub, snapshot) = tokio::join!(sub, uri(client, &media, cred, main, true));
    Ok(Found { stream, sub, snapshot: snapshot.ok(), events })
}

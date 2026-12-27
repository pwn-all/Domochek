//! How browsers find and trust the hub: domochek.local over mDNS, and HTTPS from a private authority.
//! PWA installation and notifications need HTTPS, and no public authority signs `.local` names.

use anyhow::{Context, Result};
use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DnType, ExtendedKeyUsagePurpose, GeneralSubtree, IsCa, Issuer, KeyPair, KeyUsagePurpose,
    NameConstraints, SanType,
};
use std::{net::IpAddr, path::Path};
use time::{Duration, OffsetDateTime};

/// iOS refuses server certificates valid for longer than 398 days.
const LEAF_DAYS: i64 = 390;

pub struct Certificates {
    pub ca_pem: String,
    pub chain_pem: String,
    pub key_pem: String,
}

/// Whether an authority from an earlier start may vouch for the name the hub has now.
fn permits(ca_pem: &str, host: &str) -> Result<bool> {
    use x509_parser::prelude::GeneralName;
    let (_, pem) = x509_parser::pem::parse_x509_pem(ca_pem.as_bytes())?;
    let ca = pem.parse_x509()?;
    let Some(limits) = ca.name_constraints()?.and_then(|c| c.value.permitted_subtrees.as_ref()) else { return Ok(true) };
    let under = |name: &str| host == name || host.strip_suffix(name).is_some_and(|rest| rest.ends_with('.'));
    Ok(host.parse::<IpAddr>().is_ok() || limits.iter().any(|t| matches!(t.base, GeneralName::DNSName(name) if under(name))))
}

/// Creates the authority once, and a fresh server certificate at every start.
pub fn certificates(dir: &Path, host: &str, ips: &[IpAddr]) -> Result<Certificates> {
    let (ca_path, key_path) = (dir.join("ca.crt"), dir.join("ca.key"));
    let other = std::fs::read_to_string(&ca_path).is_ok_and(|pem| !permits(&pem, host).unwrap_or(true));
    if other {
        tracing::warn!("The hub is called {host} now. Its new certificate authority has to be trusted anew on every device.");
    }
    let read = || {
        let pem = std::fs::read_to_string(&ca_path).context("read ca.crt")?;
        let key = KeyPair::from_pem(&std::fs::read_to_string(&key_path).context("read ca.key")?)?;
        anyhow::Ok((Issuer::from_ca_cert_pem(&pem, key)?, pem))
    };
    // A power cut may have left half a file of the first start.
    if other || read().is_err() {
        let key = KeyPair::generate()?;
        let mut p = CertificateParams::default();
        p.distinguished_name.push(DnType::CommonName, format!("Domochek ({host})"));
        p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        p.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        p.not_before = OffsetDateTime::now_utc() - Duration::days(1);
        p.not_after = OffsetDateTime::now_utc() + Duration::days(3650);
        // Good for web servers only, not for mail or for signing in.
        p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        // Even if this key leaks it can only vouch for the home network, never for a bank.
        let v4 = |a, b, c, d, n| GeneralSubtree::IpAddress(CidrSubnet::from_v4_prefix([a, b, c, d], n));
        p.name_constraints = Some(NameConstraints {
            permitted_subtrees: vec![
                GeneralSubtree::DnsName("local".into()),
                v4(10, 0, 0, 0, 8),
                v4(172, 16, 0, 0, 12),
                v4(192, 168, 0, 0, 16),
                v4(100, 64, 0, 0, 10),
                GeneralSubtree::IpAddress(CidrSubnet::from_addr_prefix("fc00::".parse::<IpAddr>()?, 7)),
                // The name the owner has given the hub may end in .lan or .home.
                GeneralSubtree::DnsName(host.into()),
            ],
            excluded_subtrees: vec![],
        });
        write_private(&key_path, &key.serialize_pem())?;
        std::fs::write(&ca_path, p.self_signed(&key)?.pem())?;
    }
    let (issuer, ca_pem) = read()?;

    let key = KeyPair::generate()?;
    let mut p = CertificateParams::new(vec![host.to_string()])?;
    p.distinguished_name.push(DnType::CommonName, host);
    p.subject_alt_names.extend(ips.iter().filter(|ip| is_private(ip)).map(|ip| SanType::IpAddress(*ip)));
    p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    p.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    p.use_authority_key_identifier_extension = true;
    p.not_before = OffsetDateTime::now_utc() - Duration::days(1);
    p.not_after = OffsetDateTime::now_utc() + Duration::days(LEAF_DAYS);
    let leaf = p.signed_by(&key, &issuer)?;
    Ok(Certificates { chain_pem: leaf.pem() + &ca_pem, ca_pem, key_pem: key.serialize_pem() })
}

/// Is a certificate from then still one to show? Not after 90 days, and not when the clock was wrong until just now: a hub without a
/// battery for it starts in the past.
pub fn is_good(made: i64, now: i64) -> bool {
    (-43_200_000..90 * 86_400_000).contains(&(now - made))
}

/// What people compare before they trust the authority: SHA-256 of `ca.crt`, the way other programs show it.
pub fn fingerprint(pem: &str) -> Result<String> {
    use rustls::pki_types::{CertificateDer, pem::PemObject};
    use sha2::{Digest, Sha256};
    let der = CertificateDer::from_pem_slice(pem.as_bytes())?;
    Ok(Sha256::digest(&der).iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":"))
}

fn write_private(path: &Path, text: &str) -> Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?.write_all(text.as_bytes())?;
    Ok(())
}

fn is_private(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_private() || (v.octets()[0] == 100 && v.octets()[1] & 0xC0 == 64),
        IpAddr::V6(v) => v.is_unique_local(),
    }
}

/// Is this address one of the home network, a VPN into it included, or of this machine?
pub fn at_home(ip: IpAddr) -> bool {
    let near = |v: &std::net::Ipv6Addr| addresses().iter().any(|own| matches!(own, IpAddr::V6(o) if o.segments()[..4] == v.segments()[..4]));
    ip.is_loopback()
        || is_private(&ip)
        || match ip {
            IpAddr::V4(v) => v.is_link_local(),
            IpAddr::V6(v) => v.is_unicast_link_local() || near(&v),
        }
}

/// Answers `host` (such as domochek.local) on the local network and announces the web UI.
/// The returned daemon must be kept alive.
pub fn announce(host: &str, http: u16, https: u16) -> Result<mdns_sd::ServiceDaemon> {
    let daemon = mdns_sd::ServiceDaemon::new()?;
    // Phones that come over IPv6 could not be recognised in the network, and every home has IPv4.
    daemon.disable_interface(mdns_sd::IfKind::IPv6)?;
    for (kind, port) in [("_http._tcp.local.", http), ("_https._tcp.local.", https)] {
        let info = mdns_sd::ServiceInfo::new(kind, "Domochek", &format!("{host}."), (), port, None)?.enable_addr_auto();
        daemon.register(info)?;
    }
    Ok(daemon)
}

/// Every client that checks certificates against the public authorities starts here. Android shows its list of them only to
/// Java, so there the hub brings its own.
pub fn client() -> reqwest::ClientBuilder {
    let client = reqwest::Client::builder();
    #[cfg(target_os = "android")]
    #[allow(deprecated)]
    let client = {
        let ring = std::sync::Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ClientConfig::builder_with_provider(ring).with_safe_default_protocol_versions().expect("ring speaks TLS");
        let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        client.tls_backend_preconfigured(config.with_root_certificates(roots).with_no_client_auth())
    };
    client
}

/// The addresses this machine is reached at, from the kernel's view of which one it would use to reach the LAN.
pub fn routed() -> Vec<IpAddr> {
    let probe = |bind: &str, to: &str| {
        let s = std::net::UdpSocket::bind(bind).ok()?;
        s.connect(to).ok()?; // sends nothing: UDP connect only picks the route
        Some(s.local_addr().ok()?.ip())
    };
    let routed = [probe("0.0.0.0:0", "192.0.2.1:9"), probe("[::]:0", "[2001:db8::1]:9")];
    routed.into_iter().flatten().filter(|ip| !ip.is_unspecified()).collect()
}

/// The same, and where none leads out, whatever this machine has.
pub fn addresses() -> Vec<IpAddr> {
    let mut routed = routed();
    // A network of its own without a way out has no such route, though the way over IPv6 may be open.
    if !routed.iter().any(IpAddr::is_ipv4) {
        let own = if_addrs::get_if_addrs().unwrap_or_default().into_iter().filter(|i| !i.is_loopback() && !i.is_link_local());
        let alone = routed.is_empty();
        routed.extend(own.map(|i| i.ip()).filter(|ip| is_private(ip) && (alone || ip.is_ipv4())));
    }
    routed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_internet_is_not_at_home() {
        let home = |ip: &str| at_home(ip.parse().unwrap());
        assert!(["127.0.0.1", "192.168.1.7", "10.0.0.2", "169.254.3.4", "100.100.1.1", "::1", "fe80::1", "fd00::5"].into_iter().all(home));
        assert!(!["8.8.8.8", "172.32.0.1", "2a00:1450::1", "0.0.0.0"].into_iter().any(home));
    }

    #[test]
    fn a_certificate_from_a_wrong_clock_is_not_kept() {
        let day = 86_400_000;
        assert!(is_good(100 * day, 100 * day) && is_good(100 * day, 189 * day) && is_good(100 * day, 100 * day - 3_600_000));
        assert!(!is_good(100 * day, 190 * day) && !is_good(100 * day, 99 * day), "too old, and from the future");
    }

    #[test]
    fn authority_is_kept_and_leaf_is_renewed() {
        let dir = std::env::temp_dir().join(format!("domochek-ca-{}", crate::hub::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ip = "192.168.1.5".parse().unwrap();
        let a = certificates(&dir, "domochek.local", &[ip]).unwrap();
        let b = certificates(&dir, "domochek.local", &[ip]).unwrap();
        assert_eq!(a.ca_pem, b.ca_pem);
        assert_ne!(a.chain_pem, b.chain_pem);
        let print = std::process::Command::new("openssl")
            .current_dir(&dir)
            .args(["x509", "-in", "ca.crt", "-noout", "-fingerprint", "-sha256", "-ext", "extendedKeyUsage"])
            .output();
        if let Ok(print) = print {
            let print = String::from_utf8_lossy(&print.stdout).to_string();
            assert!(print.contains(&fingerprint(&a.ca_pem).unwrap()) && print.contains("Web Server Authentication"), "{print}");
        }
        // openssl is the independent judge: right names pass, others do not.
        std::fs::write(dir.join("leaf.crt"), &a.chain_pem).unwrap();
        let verify = |args: &[&str]| {
            std::process::Command::new("openssl").current_dir(&dir).arg("verify").args(["-CAfile", "ca.crt"]).args(args).arg("leaf.crt").output()
        };
        if let Ok(ok) = verify(&["-verify_hostname", "domochek.local"]) {
            assert!(ok.status.success(), "{}", String::from_utf8_lossy(&ok.stderr));
            assert!(verify(&["-verify_ip", "192.168.1.5"]).unwrap().status.success());
            assert!(!verify(&["-verify_hostname", "example.com"]).unwrap().status.success());
        }
        // Another name within `.local` is covered, any other one needs an authority that may vouch for it.
        let ca = |host: &str| certificates(&dir, host, &[ip]).unwrap().ca_pem;
        assert_eq!([ca("house.local"), ca("192.168.1.5")], [a.ca_pem.clone(), a.ca_pem.clone()]);
        let lan = ca("hub.lan");
        assert!(lan != a.ca_pem && ca("hub.lan") == lan && ca("notlocal") != lan);
        // Half a file after a power cut does not keep the hub from starting.
        std::fs::write(dir.join("ca.crt"), &lan[..90]).unwrap();
        assert!(ca("hub.lan") != lan);
        std::fs::write(dir.join("ca.key"), "").unwrap();
        ca("hub.lan");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

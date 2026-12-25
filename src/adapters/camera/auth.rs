use super::{CAMERA, Credentials};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{Client, Response, StatusCode, Url, header};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

fn hash(algorithm: &str, data: String) -> Result<String> {
    match algorithm {
        "SHA-256" => Ok(hex::encode(Sha256::digest(data))),
        // Old, but the only algorithm most cameras offer.
        "MD5" => Ok(hex::encode(md5::Md5::digest(data))),
        _ => bail!("Enable standard HTTP Digest authentication on the camera."),
    }
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn digest(mut challenge: &str, cred: &Credentials, uri: &str, cnonce: &str) -> Result<String> {
    let mut fields = HashMap::new();
    while !challenge.trim().is_empty() {
        let (key, value) = challenge.split_once('=').context(CAMERA)?;
        let value = value.trim_start();
        let (value, rest) = if let Some(inner) = value.strip_prefix('"') {
            let mut escaped = false;
            let mut end = None;
            let mut decoded = String::new();
            for (i, c) in inner.char_indices() {
                if escaped {
                    decoded.push(c);
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    end = Some(i);
                    break;
                } else {
                    decoded.push(c);
                }
            }
            (decoded, &inner[end.context(CAMERA)? + 1..])
        } else {
            let end = value.find(',').unwrap_or(value.len());
            (value[..end].trim().to_string(), &value[end..])
        };
        fields.insert(key.trim().to_ascii_lowercase(), value);
        challenge = rest.trim_start().trim_start_matches(',');
    }
    let realm = fields.get("realm").context(CAMERA)?;
    let nonce = fields.get("nonce").context(CAMERA)?;
    let algorithm = fields.get("algorithm").map_or("MD5", String::as_str).to_ascii_uppercase();
    let ha1 = hash(&algorithm, format!("{}:{realm}:{}", cred.username, cred.password))?;
    let ha2 = hash(&algorithm, format!("GET:{uri}"))?;
    let mut header = format!(
        "Digest username={}, realm={}, nonce={}, uri={}, algorithm={algorithm}",
        quote(&cred.username),
        quote(realm),
        quote(nonce),
        quote(uri)
    );
    let input = if let Some(qop) = fields.get("qop") {
        ensure!(qop.split(',').any(|q| q.trim() == "auth"), CAMERA);
        header.push_str(&format!(", qop=auth, nc=00000001, cnonce={}", quote(cnonce)));
        format!("{ha1}:{nonce}:00000001:{cnonce}:auth:{ha2}")
    } else {
        format!("{ha1}:{nonce}:{ha2}")
    };
    header.push_str(&format!(", response={}", quote(&hash(&algorithm, input)?)));
    if let Some(opaque) = fields.get("opaque") {
        header.push_str(&format!(", opaque={}", quote(opaque)));
    }
    Ok(header)
}

/// A picture or a long answer; the password goes only as the camera asks for it.
pub(super) async fn get(client: &Client, url: Url, cred: &Credentials) -> Result<Response> {
    let response = client.get(url.clone()).send().await.map_err(|_| anyhow::anyhow!(CAMERA))?;
    if response.status() != StatusCode::UNAUTHORIZED {
        return Ok(response);
    }
    let mut basic = false;
    for h in response.headers().get_all(header::WWW_AUTHENTICATE) {
        let Some((scheme, params)) = h.to_str().ok().and_then(|v| v.split_once(' ')) else { continue };
        if scheme.eq_ignore_ascii_case("Digest") && params.len() <= 8192 {
            let uri = url.query().map_or_else(|| url.path().to_string(), |q| format!("{}?{q}", url.path()));
            let auth = digest(params, cred, &uri, &hex::encode(rand::random::<[u8; 16]>()))?;
            return client.get(url).header(header::AUTHORIZATION, auth).send().await.map_err(|_| anyhow::anyhow!(CAMERA));
        }
        basic |= scheme.eq_ignore_ascii_case("Basic");
    }
    ensure!(basic, CAMERA);
    client.get(url).basic_auth(&cred.username, Some(&cred.password)).send().await.map_err(|_| anyhow::anyhow!(CAMERA))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rfc7616() {
        let cred = Credentials { username: "Mufasa".into(), password: "Circle of Life".into() };
        for (alg, expected) in
            [("MD5", "8ca523f5e9506fed4657c9700eebdbec"), ("SHA-256", "753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1")]
        {
            let challenge = format!(
                r#"realm="http-auth@example.org", qop="auth, auth-int", algorithm={alg}, nonce="7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v""#
            );
            let header = digest(&challenge, &cred, "/dir/index.html", "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ").unwrap();
            assert!(header.contains(expected));
        }
    }
}

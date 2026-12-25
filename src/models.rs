//! Large files that are downloaded once. The address and the fingerprint of every one of them are written down in the program,
//! so nobody between here and there can put another one in its place.
use anyhow::{Result, ensure};
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
    time::Duration,
};
use tokio::task::spawn_blocking;

fn fingerprint(file: &Path) -> std::io::Result<String> {
    let (mut file, mut hash, mut part) = (File::open(file)?, Sha256::new(), vec![0; 1 << 16]);
    loop {
        match file.read(&mut part)? {
            0 => return Ok(hex::encode(hash.finalize())),
            n => hash.update(&part[..n]),
        }
    }
}

/// Is this the file that is meant?
pub async fn is(file: &Path, sha256: &str) -> bool {
    let file = file.to_owned();
    spawn_blocking(move || fingerprint(&file)).await.is_ok_and(|f| f.is_ok_and(|f| f == sha256))
}

/// Downloads a file unless it is there. `got` hears how much has come with every piece.
pub async fn fetch(http: &reqwest::Client, url: &str, sha256: &str, most: u64, file: &Path, got: impl Fn(u64)) -> Result<()> {
    if is(file, sha256).await {
        return Ok(());
    }
    let res = http.get(url).timeout(Duration::from_secs(3 * 3600)).send().await?.error_for_status()?;
    let part = file.with_extension("part");
    let (mut out, mut hash, mut size) = (File::create(&part)?, Sha256::new(), 0);
    let mut body = res.bytes_stream();
    // A line that is dead for a minute will not come back by itself.
    while let Some(piece) = tokio::time::timeout(Duration::from_secs(60), body.next()).await? {
        let piece = piece?;
        size += piece.len() as u64;
        ensure!(size <= most, "the model is larger than expected");
        (out, hash) = spawn_blocking(move || {
            out.write_all(&piece)?;
            hash.update(&piece);
            Ok::<_, std::io::Error>((out, hash))
        })
        .await??;
        got(size);
    }
    let same = hex::encode(hash.finalize()) == sha256;
    if !same {
        let _ = std::fs::remove_file(&part);
    }
    ensure!(same, "the downloaded model is damaged");
    spawn_blocking(move || out.sync_all()).await??;
    Ok(std::fs::rename(part, file)?)
}

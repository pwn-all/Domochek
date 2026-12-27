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
    let part = file.with_extension("part");
    let done = into(http, url, sha256, most, &part, got).await.and_then(|()| Ok(std::fs::rename(&part, file)?));
    // Half a model is of no use, and its hundreds of megabytes would be missing for the next try.
    if done.is_err() {
        let _ = std::fs::remove_file(part);
    }
    done
}

async fn into(http: &reqwest::Client, url: &str, sha256: &str, most: u64, part: &Path, got: impl Fn(u64)) -> Result<()> {
    let res = http.get(url).timeout(Duration::from_secs(3 * 3600)).send().await?.error_for_status()?;
    let (mut out, mut hash, mut size) = (File::create(part)?, Sha256::new(), 0);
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
    ensure!(hex::encode(hash.finalize()) == sha256, "the downloaded model is damaged");
    Ok(spawn_blocking(move || out.sync_all()).await??)
}

/// Writes the small ONNX files on which the tests of faces and speech run: the library can only read them.
#[cfg(test)]
pub mod tiny {
    fn number(field: u64, n: i64) -> Vec<u8> {
        let varint = |mut n: u64| {
            let mut out = vec![];
            while n > 127 {
                out.push(n as u8 | 128);
                n >>= 7;
            }
            out.push(n as u8);
            out
        };
        [varint(field << 3), varint(n as u64)].concat()
    }
    /// Text, bytes or a message inside another one: its number and its length come first.
    fn part(field: u64, bytes: &[u8]) -> Vec<u8> {
        let mut out = number(field, bytes.len() as i64);
        out[0] |= 2;
        [&out, bytes].concat()
    }

    fn tensor(name: &str, kind: i64, dims: &[i64], raw: Vec<u8>) -> Vec<u8> {
        let dims: Vec<u8> = dims.iter().flat_map(|d| number(1, *d)).collect();
        [dims, number(2, kind), part(8, name.as_bytes()), part(9, &raw)].concat()
    }
    pub fn floats(name: &str, dims: &[i64], values: &[f32]) -> Vec<u8> {
        tensor(name, 1, dims, values.iter().flat_map(|v| v.to_le_bytes()).collect())
    }
    pub fn whole(name: &str, dims: &[i64], values: &[i64]) -> Vec<u8> {
        tensor(name, 7, dims, values.iter().flat_map(|v| v.to_le_bytes()).collect())
    }
    pub fn yes(name: &str) -> Vec<u8> {
        tensor(name, 9, &[], vec![1])
    }

    /// Its attributes are whole numbers; `axis`, `to` and `keepdims` stand alone, the others are lists.
    pub fn node(op: &str, inputs: &[&str], output: &str, attributes: &[(&str, &[i64])]) -> Vec<u8> {
        let inputs: Vec<u8> = inputs.iter().flat_map(|i| part(1, i.as_bytes())).collect();
        let attributes = attributes.iter().flat_map(|(name, values)| {
            let alone = ["axis", "to", "keepdims"].contains(name);
            let (field, kind) = if alone { (3, 2) } else { (8, 7) };
            let values: Vec<u8> = values.iter().flat_map(|v| number(field, *v)).collect();
            part(5, &[part(1, name.as_bytes()), values, number(20, kind)].concat())
        });
        [inputs, part(2, output.as_bytes()), part(4, op.as_bytes()), attributes.collect()].concat()
    }

    /// `inputs`: name, kind (1: with a fraction, 7: whole) and size, which may stay open.
    pub fn model(inputs: &[(&str, i64, &[i64])], nodes: &[Vec<u8>], tensors: &[Vec<u8>], outputs: &[&str]) -> Vec<u8> {
        let input = |(name, kind, dims): &(&str, i64, &[i64])| {
            let dims: Vec<u8> = dims.iter().flat_map(|d| part(1, &number(1, *d))).collect();
            let shape = if dims.is_empty() { vec![] } else { part(2, &dims) };
            part(11, &[part(1, name.as_bytes()), part(2, &part(1, &[number(1, *kind), shape].concat()))].concat())
        };
        let nodes = nodes.iter().flat_map(|n| part(1, n));
        let graph = nodes.chain(tensors.iter().flat_map(|t| part(5, t))).chain(inputs.iter().flat_map(input));
        let graph: Vec<u8> = graph.chain(outputs.iter().flat_map(|o| part(12, &part(1, o.as_bytes())))).collect();
        [number(1, 8), part(7, &graph), part(8, &number(2, 13))].concat()
    }
}

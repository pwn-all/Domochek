//! Lines of text over one TCP connection that questions, orders and news share, for devices that allow only one or two
//! and close it when nothing is said.
use super::*;
use std::sync::Weak;
use tokio::{
    net::TcpStream,
    time::{Instant, timeout_at},
};

/// What a line is about, and what it says about it.
pub type Split = fn(&str) -> Option<(&str, &str)>;
pub type Said = HashMap<String, String>;

pub struct Lines {
    split: Split,
    /// By address. Whoever talks keeps the connection open, so nothing is left behind when a device is removed.
    open: tokio::sync::Mutex<HashMap<String, Weak<Talk>>>,
}

pub struct Talk {
    stream: TcpStream,
    split: Split,
    heard: tokio::sync::Mutex<Heard>,
    /// Something is different from what was said before, whoever has read it.
    changed: Notify,
}
#[derive(Default)]
struct Heard {
    rest: Vec<u8>,
    said: Said,
}

impl Lines {
    pub fn new(split: Split) -> Self {
        Self { split, open: Default::default() }
    }
    pub async fn to(&self, link: &Link, port: u16) -> Result<Arc<Talk>> {
        let at = link.at(port)?;
        let mut open = self.open.lock().await;
        if let Some(talk) = open.get(&at).and_then(Weak::upgrade) {
            return Ok(talk);
        }
        let stream = timeout(Duration::from_secs(3), TcpStream::connect(&at)).await.ok().and_then(Result::ok).context(SILENT)?;
        let talk = Arc::new(Talk { stream, split: self.split, heard: Default::default(), changed: Notify::new() });
        open.retain(|_, t| t.strong_count() > 0);
        open.insert(at, Arc::downgrade(&talk));
        // The next question usually follows at once, and these devices do not like a new connection right after the last.
        let stay = talk.clone();
        tokio::spawn(async move {
            sleep(Duration::from_secs(5)).await;
            drop(stay);
        });
        Ok(talk)
    }
}

impl Talk {
    /// Says all of it and returns what was heard until it is quiet again.
    pub async fn ask<S: AsRef<str>>(&self, commands: &[S]) -> Result<Said> {
        let mut heard = self.heard.lock().await;
        for command in commands {
            let line = format!("{}\r", command.as_ref());
            let mut line = line.as_bytes();
            while !line.is_empty() {
                self.stream.writable().await.ok().context(SILENT)?;
                match self.stream.try_write(line) {
                    Ok(n) => line = &line[n..],
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(_) => bail!(SILENT),
                }
            }
            sleep(Duration::from_millis(60)).await;
        }
        let (mut fresh, end) = (Said::new(), Instant::now() + Duration::from_secs(4));
        let mut until = Instant::now() + Duration::from_secs(3);
        while let Ok(more) = timeout_at(until.min(end), self.stream.readable()).await {
            more.ok().context(SILENT)?;
            let (before, new) = (heard.rest.len(), self.take(&mut heard)?);
            // The rest follows at once, but only if this was not a false alarm.
            if !new.is_empty() || heard.rest.len() != before {
                until = Instant::now() + Duration::from_millis(400);
            }
            fresh.extend(new);
        }
        ensure!(!fresh.is_empty(), SILENT);
        Ok(fresh)
    }
    /// Everything that is known, as soon as some of it has changed.
    pub async fn news(&self) -> Result<Said> {
        loop {
            tokio::select! {
                _ = self.changed.notified() => return Ok(self.heard.lock().await.said.clone()),
                more = self.stream.readable() => {
                    more.ok().context(SILENT)?;
                    self.take(&mut *self.heard.lock().await)?;
                }
            }
        }
    }
    /// The complete lines that have arrived.
    fn take(&self, heard: &mut Heard) -> Result<Said> {
        let mut buffer = [0; 4096];
        match self.stream.try_read(&mut buffer) {
            Ok(0) => bail!(SILENT),
            Ok(n) => heard.rest.extend_from_slice(&buffer[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(_) => bail!(SILENT),
        }
        let (mut fresh, mut changed) = (Said::new(), false);
        while let Some(end) = heard.rest.iter().position(|b| matches!(b, b'\r' | b'\n')) {
            let line: Vec<u8> = heard.rest.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            if let Some((about, what)) = (self.split)(line.trim()) {
                changed |= heard.said.insert(about.to_string(), what.to_string()).is_none_or(|was| was != what);
                fresh.insert(about.to_string(), what.to_string());
            }
        }
        ensure!(heard.rest.len() < 1 << 16 && heard.said.len() < 1000, "The answer is too long.");
        if changed {
            self.changed.notify_one();
        }
        Ok(fresh)
    }
}

//! Reolink's own HTTP interface (Camera HTTP API User Guide v8). `GetEvents`, which knows the bell, is newer than the guide.
use super::{
    CAMERA, Credentials, body,
    brands::REFUSED,
    home, jpeg,
    sight::{Seen, Sight, label},
};
use crate::model::Device;
use anyhow::{Error, Result, anyhow};
use reqwest::{Client, Url};
use serde_json::{Value, json};
use std::{collections::HashSet, sync::Mutex as StdMutex, time::Duration};
use tokio::{
    sync::Mutex,
    time::{Instant, sleep},
};

/// The codes the hub acts on; `SILENT` is its own.
const SILENT: i64 = 0;
const FULL: i64 = -5;
const SIGNED_OUT: i64 = -6;
const WRONG: i64 = -7;

fn sentence(code: i64) -> Error {
    match code {
        FULL => anyhow!("Too many programs are signed in to the camera. Restart it or try again in an hour."),
        WRONG => anyhow!(REFUSED),
        _ => anyhow!(CAMERA),
    }
}

/// A camera and the one session the hub has with it: it allows only a few.
pub(super) struct Reolink {
    client: Client,
    base: Url,
    cred: Credentials,
    channel: u64,
    token: Mutex<Option<(String, Instant)>>,
}

impl Reolink {
    /// Channels are counted from 1 here and in the addresses of the video, but from 0 in the commands.
    pub fn new(base: Url, cred: Credentials, channel: u64) -> Result<Self> {
        Ok(Self { client: home(Duration::from_secs(5))?, base, cred, channel: channel - 1, token: Mutex::default() })
    }

    async fn post(&self, cmd: &str, token: Option<&str>, param: Value) -> Result<Value, i64> {
        let mut url = self.base.join("/api.cgi").map_err(|_| SILENT)?;
        url.query_pairs_mut().append_pair("cmd", cmd).extend_pairs(token.map(|t| ("token", t)));
        let mut ask = json!([{"cmd": cmd, "param": param}]);
        if cmd == "GetEvents" {
            ask[0]["action"] = json!(0);
        }
        let answer = self.client.post(url).json(&ask).timeout(Duration::from_secs(8)).send().await.map_err(|_| SILENT)?;
        let bytes = body(answer, 256 * 1024, CAMERA).await.map_err(|_| SILENT)?;
        let mut said: Value = serde_json::from_slice(&bytes).map_err(|_| SILENT)?;
        match said[0]["error"]["rspCode"].as_i64() {
            Some(code) => Err(code),
            None if said[0]["cmd"] == cmd => Ok(said[0]["value"].take()),
            None => Err(SILENT),
        }
    }

    async fn token(&self) -> Result<String, i64> {
        let mut slot = self.token.lock().await;
        if let Some((token, _)) = slot.as_ref().filter(|(_, until)| Instant::now() < *until) {
            return Ok(token.clone());
        }
        if let Some((old, _)) = slot.take() {
            let _ = self.post("Logout", Some(&old), json!({})).await;
        }
        let user = json!({"User": {"Version": "0", "userName": self.cred.username, "password": self.cred.password}});
        let said = self.post("Login", None, user).await?;
        let token = said["Token"]["name"].as_str().ok_or(SILENT)?.to_string();
        let lease = said["Token"]["leaseTime"].as_u64().unwrap_or(3600).clamp(60, 86_400);
        *slot = Some((token.clone(), Instant::now() + Duration::from_secs(lease * 4 / 5)));
        Ok(token)
    }
    /// The camera has forgotten this session, for example because it was restarted.
    async fn forget(&self, token: &str) {
        self.token.lock().await.as_mut().filter(|(t, _)| t == token).into_iter().for_each(|(_, until)| *until = Instant::now());
    }
    pub async fn sign_in(&self) -> Result<()> {
        self.token().await.map(drop).map_err(sentence)
    }
    pub async fn sign_out(&self) {
        if let Some((token, _)) = self.token.lock().await.take() {
            let _ = self.post("Logout", Some(&token), json!({})).await;
        }
    }

    async fn ask(&self, cmd: &str) -> Result<Value, i64> {
        let param = json!({"channel": self.channel});
        let token = self.token().await?;
        match self.post(cmd, Some(&token), param.clone()).await {
            Err(SIGNED_OUT) => {
                self.forget(&token).await;
                self.post(cmd, Some(&self.token().await?), param).await
            }
            answer => answer,
        }
    }

    pub async fn snapshot(&self) -> Result<Vec<u8>> {
        let token = self.token().await.map_err(sentence)?;
        match self.picture(&token).await {
            Ok(jpeg) => Ok(jpeg),
            Err(_) => {
                self.forget(&token).await;
                self.picture(&self.token().await.map_err(sentence)?).await
            }
        }
    }
    async fn picture(&self, token: &str) -> Result<Vec<u8>> {
        let mut url = self.base.join("/cgi-bin/api.cgi")?;
        let (channel, fresh) = (self.channel.to_string(), hex::encode(rand::random::<[u8; 8]>()));
        url.query_pairs_mut().extend_pairs([("cmd", "Snap"), ("channel", &channel), ("rs", &fresh), ("token", token)]);
        jpeg(self.client.get(url).send().await.map_err(|_| anyhow!(CAMERA))?).await
    }

    /// Asks again and again. What the camera tells over ONVIF by itself (`heard`) is left to that: it is faster, and two
    /// sources would ring the bell twice. Only what was seen here before that has to end here too.
    pub async fn watch(&self, sight: &Sight, d: &Device, heard: &StdMutex<HashSet<&'static str>>) -> Result<()> {
        let lacks = |code: &i64| ![SILENT, FULL, SIGNED_OUT, WRONG].contains(code);
        let mut news = true;
        loop {
            let mut all = vec![];
            if news {
                match self.ask("GetEvents").await {
                    Err(code) if lacks(&code) => news = false,
                    answer => all = seen(&answer.map_err(sentence)?),
                }
            }
            if !news {
                all = seen(&self.ask("GetMdState").await.map_err(sentence)?);
                match self.ask("GetAiState").await {
                    Err(code) if lacks(&code) => {}
                    answer => all.extend(seen(&answer.map_err(sentence)?)),
                }
            }
            for one in all {
                if !one.on || !heard.lock().unwrap().contains(one.label) {
                    sight.says(&d.id, one);
                }
            }
            // A press of the bell lasts only a moment.
            sleep(Duration::from_secs(2)).await;
        }
    }
}

/// What an answer to `GetEvents`, `GetAiState` or `GetMdState` says.
fn seen(v: &Value) -> Vec<Seen> {
    let mut all = vec![];
    for (kind, state) in [v, &v["ai"]].into_iter().filter_map(Value::as_object).flatten() {
        // Battery cameras call any movement “other”.
        let label = if ["md", "other"].contains(&kind.as_str()) { Some("motion") } else { label("", kind) };
        if let Some(label) = label.filter(|_| state["support"] == 1) {
            all.push(Seen { by: kind.clone(), label, on: state["alarm_state"] == 1, brief: false });
        }
    }
    if let Some(state) = v["state"].as_i64() {
        all.push(Seen { by: "md".into(), label: "motion", on: state == 1, brief: false });
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_camera_says_it_sees() {
        let list = |v: Value| seen(&v).iter().map(|s| (s.label, s.on)).collect::<Vec<_>>();
        let ai = json!({"channel":0,"dog_cat":{"alarm_state":0,"support":1},"face":{"alarm_state":0,"support":0},"people":{"alarm_state":1,"support":1},"vehicle":{"alarm_state":0,"support":1}});
        assert_eq!(list(ai.clone()), [("animal", false), ("person", true), ("vehicle", false)]);
        let news = json!({"channel":0,"ai":{"people":{"alarm_state":1,"support":1},"other":{"alarm_state":0,"support":1}},"md":{"alarm_state":1,"support":1},"visitor":{"alarm_state":1,"support":1}});
        assert_eq!(list(news), [("motion", true), ("doorbell", true), ("motion", false), ("person", true)]);
        assert_eq!(list(json!({"state": 0})), [("motion", false)]);
        assert_eq!(list(json!([1, {"ai": 5}])), []);
    }
}

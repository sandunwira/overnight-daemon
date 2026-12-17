use anyhow::{bail, Result};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use ureq::Agent;

pub trait QbitApi {
    fn ping(&mut self) -> bool;
    fn set_all(&mut self, run: bool) -> Result<()>;
    fn reset_watch(&mut self);
    fn enforce_watch(&mut self, run: bool) -> Result<()>;
}

#[derive(Deserialize)]
struct MainData {
    rid: i64,
    #[serde(default)]
    torrents: HashMap<String, MainDataTorrent>,
}

#[derive(Deserialize)]
struct MainDataTorrent {
    #[serde(default)]
    state: String,
}

fn is_paused_state(state: &str) -> bool {
    state.starts_with("paused") || state.starts_with("stopped") || state.starts_with("queued")
}

pub struct QBit {
    agent: Agent,
    base: String,
    user: String,
    password: String,
    sid: Option<String>,
    new_api: bool,
    auth_failed: bool,
    maindata_rid: Option<i64>,
    known_hashes: HashSet<String>,
}
impl QBit {
    pub fn new(base: &str, user: &str, password: &str) -> Result<Self> {
        Ok(Self {
            agent: Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(8)))
                .build()
                .into(),
            base: base.trim_end_matches('/').into(),
            user: user.into(),
            password: password.into(),
            sid: None,
            new_api: false,
            auth_failed: false,
            maindata_rid: None,
            known_hashes: HashSet::new(),
        })
    }
    fn login(&mut self) -> Result<()> {
        if self.auth_failed {
            bail!("authentication disabled")
        }
        let r = self
            .agent
            .post(&format!("{}/api/v2/auth/login", &self.base))
            .header("Referer", &self.base)
            .send_form([
                ("username", self.user.as_str()),
                ("password", self.password.as_str()),
            ])?;
        if r.status() != ureq::http::StatusCode::OK {
            self.auth_failed = true;
            bail!("login failed")
        }
        self.sid = r
            .headers()
            .get("set-cookie")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .map(str::to_string);
        Ok(())
    }
    fn req(&mut self, method: &str, path: &str) -> Result<ureq::http::Response<ureq::Body>> {
        let url = format!("{}{}", self.base, path);
        let mut r = if method == "POST" {
            self.agent
                .post(&url)
                .header("Referer", &self.base)
                .send("")?
        } else {
            self.agent.get(&url).header("Referer", &self.base).call()?
        };
        if r.status() == ureq::http::StatusCode::FORBIDDEN {
            self.login()?;
            r = if method == "POST" {
                self.agent
                    .post(&url)
                    .header("Cookie", self.sid.as_deref().unwrap_or(""))
                    .send("")?
            } else {
                self.agent
                    .get(&url)
                    .header("Cookie", self.sid.as_deref().unwrap_or(""))
                    .call()?
            };
        }
        Ok(r)
    }
    fn post_hashes(
        &mut self,
        path: &str,
        hashes: &str,
    ) -> Result<ureq::http::Response<ureq::Body>> {
        let url = format!("{}{}", self.base, path);
        let mut r = self
            .agent
            .post(&url)
            .header("Referer", &self.base)
            .send_form([("hashes", hashes)])?;
        if r.status() == ureq::http::StatusCode::FORBIDDEN {
            self.login()?;
            r = self
                .agent
                .post(&url)
                .header("Cookie", self.sid.as_deref().unwrap_or(""))
                .send_form([("hashes", hashes)])?;
        }
        Ok(r)
    }

    fn post_form(&mut self, path: &str) -> Result<ureq::http::Response<ureq::Body>> {
        self.post_hashes(path, "all")
    }

    fn torrent_verb(&self, run: bool) -> &'static str {
        match (self.new_api, run) {
            (true, true) => "start",
            (true, false) => "stop",
            (false, true) => "resume",
            (false, false) => "pause",
        }
    }
}
impl QbitApi for QBit {
    fn ping(&mut self) -> bool {
        match self.req("GET", "/api/v2/app/webapiVersion") {
            Ok(mut r) => {
                self.new_api = r
                    .body_mut()
                    .read_to_string()
                    .ok()
                    .and_then(|v| {
                        v.split('.')
                            .take(2)
                            .map(|x| x.parse().ok())
                            .collect::<Option<Vec<u32>>>()
                            .map(|v| v >= vec![2, 11])
                    })
                    .unwrap_or(false);
                true
            }
            Err(_) => false,
        }
    }
    fn set_all(&mut self, run: bool) -> Result<()> {
        self.post_form(&format!("/api/v2/torrents/{}", self.torrent_verb(run)))?;
        Ok(())
    }
    fn reset_watch(&mut self) {
        self.maindata_rid = None;
        self.known_hashes.clear();
    }
    fn enforce_watch(&mut self, run: bool) -> Result<()> {
        // qBittorrent's Web UI uses this incremental endpoint instead of a
        // WebSocket: rid=0 returns a full snapshot, later calls return only
        // what changed since that response id.
        let rid = self.maindata_rid.unwrap_or(0);
        let mut response = self.req("GET", &format!("/api/v2/sync/maindata?rid={rid}"))?;
        let body = response.body_mut().read_to_string()?;
        let data: MainData = serde_json::from_str(&body)?;
        self.maindata_rid = Some(data.rid);

        let mut affected = Vec::new();
        for (hash, torrent) in data.torrents {
            let is_new = self.known_hashes.insert(hash.clone());
            let state = torrent.state;
            let needs_action = if run {
                // Inside the window, resume only newly added torrents that
                // qBittorrent started paused; leave manual pauses untouched.
                is_new && !state.is_empty() && is_paused_state(&state)
            } else {
                // Outside the window (or with Pause All), stop new torrents
                // and ones resumed in qBittorrent's Web UI.
                is_new || (!state.is_empty() && !is_paused_state(&state))
            };
            if needs_action {
                affected.push(hash);
            }
        }
        if !affected.is_empty() {
            let verb = self.torrent_verb(run);
            log::info!(
                "{verb} {} torrent(s) from the maindata watch",
                affected.len()
            );
            self.post_hashes(&format!("/api/v2/torrents/{verb}"), &affected.join("|"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_maindata_snapshot() {
        let json =
            r#"{"rid":5,"torrents":{"abc":{"state":"downloading"},"def":{"state":"pausedDL"}}}"#;
        let data: MainData = serde_json::from_str(json).unwrap();

        assert_eq!(data.rid, 5);
        assert_eq!(data.torrents["abc"].state, "downloading");
        assert_eq!(data.torrents["def"].state, "pausedDL");
    }

    #[test]
    fn classifies_torrent_states() {
        assert!(is_paused_state("pausedDL"));
        assert!(is_paused_state("stoppedUP"));
        assert!(is_paused_state("queuedDL"));
        assert!(!is_paused_state("downloading"));
        assert!(!is_paused_state("checkingDL"));
    }
}

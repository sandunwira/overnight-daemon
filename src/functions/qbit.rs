use anyhow::{bail, Result};
use std::time::Duration;
use ureq::Agent;

pub trait QbitApi {
    fn ping(&mut self) -> bool;
    fn set_all(&mut self, run: bool) -> Result<()>;
}

pub struct QBit {
    agent: Agent,
    base: String,
    user: String,
    password: String,
    sid: Option<String>,
    new_api: bool,
    auth_failed: bool,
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
    fn post_form(&mut self, path: &str) -> Result<ureq::http::Response<ureq::Body>> {
        let url = format!("{}{}", self.base, path);
        let mut r = self
            .agent
            .post(&url)
            .header("Referer", &self.base)
            .send_form([("hashes", "all")])?;
        if r.status() == ureq::http::StatusCode::FORBIDDEN {
            self.login()?;
            r = self
                .agent
                .post(&url)
                .header("Cookie", self.sid.as_deref().unwrap_or(""))
                .send_form([("hashes", "all")])?;
        }
        Ok(r)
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
        let verb = if self.new_api {
            if run {
                "start"
            } else {
                "stop"
            }
        } else {
            if run {
                "resume"
            } else {
                "pause"
            }
        };
        self.post_form(&format!("/api/v2/torrents/{verb}"))?;
        Ok(())
    }
}

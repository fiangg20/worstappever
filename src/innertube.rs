use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::parse;

const ORIGIN: &str = "https://www.youtube.com";
const AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";
const FALLBACK_VERSION: &str = "2.20261215.01.00";
const CHANNEL_VIDEOS: &str = "EgZ2aWRlb3PyBgQKAjoA";

#[derive(Clone, Default)]
pub struct Cookies(pub Vec<(String, String)>);

impl Cookies {
    fn get(&self, name: &str) -> Option<&str> {
        self.0.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    pub fn signed_in(&self) -> bool {
        self.get("SAPISID").or_else(|| self.get("__Secure-3PAPISID")).is_some()
    }

    fn header(&self) -> String {
        if !self.signed_in() {
            return "SOCS=CAI".into();
        }
        self.0.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join("; ")
    }

    fn authorization(&self, time: u64) -> Option<String> {
        let schemes = [
            ("SAPISIDHASH", self.get("SAPISID").or_else(|| self.get("__Secure-3PAPISID"))),
            ("SAPISID1PHASH", self.get("__Secure-1PAPISID")),
            ("SAPISID3PHASH", self.get("__Secure-3PAPISID")),
        ];
        let parts: Vec<String> = schemes
            .into_iter()
            .filter_map(|(scheme, sid)| sid.map(|sid| format!("{scheme} {time}_{}", sid_hash(time, sid))))
            .collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    }
}

fn sid_hash(time: u64, sid: &str) -> String {
    sha1_smol::Sha1::from(format!("{time} {sid} {ORIGIN}")).digest().to_string()
}

struct Session {
    agent: ureq::Agent,
    version: String,
    visitor: Option<String>,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into()
}

fn scrape(page: &str, key: &str) -> Option<String> {
    let marker = format!("\"{key}\":\"");
    let start = page.find(&marker)? + marker.len();
    let end = page[start..].find('"')?;
    Some(page[start..start + end].to_string())
}

fn session() -> &'static Session {
    static SESSION: OnceLock<Session> = OnceLock::new();
    SESSION.get_or_init(|| {
        let agent = agent();
        let page = agent
            .get(ORIGIN)
            .header("User-Agent", AGENT)
            .header("Accept-Language", "en-US,en;q=0.9")
            .header("Cookie", "SOCS=CAI")
            .call()
            .ok()
            .and_then(|mut r| r.body_mut().with_config().limit(8_000_000).read_to_string().ok())
            .unwrap_or_default();
        Session {
            version: scrape(&page, "INNERTUBE_CLIENT_VERSION").unwrap_or_else(|| FALLBACK_VERSION.into()),
            visitor: scrape(&page, "VISITOR_DATA"),
            agent,
        }
    })
}

fn post(endpoint: &str, mut body: Value, cookies: &Cookies) -> Result<Value, String> {
    let session = session();
    body["context"] = json!({ "client": {
        "clientName": "WEB",
        "clientVersion": session.version,
        "hl": "en",
        "gl": "ID",
    }});
    let mut request = session
        .agent
        .post(format!("{ORIGIN}/youtubei/v1/{endpoint}?prettyPrint=false"))
        .header("User-Agent", AGENT)
        .header("Content-Type", "application/json")
        .header("Origin", ORIGIN)
        .header("X-Origin", ORIGIN)
        .header("X-Youtube-Client-Name", "1")
        .header("X-Youtube-Client-Version", &session.version)
        .header("Cookie", cookies.header());
    if let Some(visitor) = &session.visitor {
        request = request.header("X-Goog-Visitor-Id", visitor);
    }
    let time = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if let Some(auth) = cookies.authorization(time) {
        request = request.header("Authorization", auth).header("X-Goog-AuthUser", "0");
    }
    let mut response = request.send(body.to_string()).map_err(|e| match e {
        ureq::Error::StatusCode(401 | 403) => "YouTube refused the request. Sign out, then sign in again.".to_string(),
        ureq::Error::StatusCode(code) => format!("YouTube returned error {code}."),
        other => format!("Could not reach YouTube: {other}"),
    })?;
    let text = response
        .body_mut()
        .with_config()
        .limit(32_000_000)
        .read_to_string()
        .map_err(|e| format!("Could not read the reply: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("Unexpected reply: {e}"))
}

fn text<'a>(params: &'a Value, key: &str) -> Result<&'a str, String> {
    params[key].as_str().filter(|s| !s.is_empty()).ok_or_else(|| format!("Missing {key}"))
}

pub fn run(method: &str, params: &Value, cookies: &Cookies) -> Result<Value, String> {
    let needs_account = matches!(method, "rate" | "subscribe")
        || (method == "browse" && !matches!(params["id"].as_str(), Some("FEwhat_to_watch")) && params["token"].is_null());
    if needs_account && !cookies.signed_in() {
        return Err("Sign in to use this.".into());
    }
    match method {
        "browse" => {
            let body = match params["token"].as_str() {
                Some(token) => json!({ "continuation": token }),
                None => json!({ "browseId": text(params, "id")? }),
            };
            Ok(parse::feed(&post("browse", body, cookies)?))
        }
        "search" => {
            let body = match params["token"].as_str() {
                Some(token) => json!({ "continuation": token }),
                None => json!({ "query": text(params, "query")? }),
            };
            Ok(parse::feed(&post("search", body, cookies)?))
        }
        "channel" => {
            let body = match params["token"].as_str() {
                Some(token) => json!({ "continuation": token }),
                None => json!({ "browseId": text(params, "id")?, "params": CHANNEL_VIDEOS }),
            };
            Ok(parse::channel(&post("browse", body, cookies)?))
        }
        "watch" => {
            let body = json!({ "videoId": text(params, "id")? });
            Ok(parse::watch(&post("next", body, cookies)?))
        }
        "related" => {
            let body = json!({ "continuation": text(params, "token")? });
            Ok(parse::feed(&post("next", body, cookies)?))
        }
        "comments" => {
            let body = json!({ "continuation": text(params, "token")? });
            Ok(parse::comments(&post("next", body, cookies)?))
        }
        "rate" => {
            let endpoint = match text(params, "rating")? {
                "LIKE" => "like/like",
                "DISLIKE" => "like/dislike",
                _ => "like/removelike",
            };
            post(endpoint, json!({ "target": { "videoId": text(params, "id")? } }), cookies)?;
            Ok(json!({}))
        }
        "subscribe" => {
            let endpoint = if params["on"].as_bool() == Some(true) {
                "subscription/subscribe"
            } else {
                "subscription/unsubscribe"
            };
            post(endpoint, json!({ "channelIds": [text(params, "id")?] }), cookies)?;
            Ok(json!({}))
        }
        "account" => {
            if !cookies.signed_in() {
                return Ok(json!({ "signedIn": false }));
            }
            Ok(parse::account(&post("account/account_menu", json!({}), cookies)?))
        }
        _ => Err("Unknown request".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_with_sapisid() {
        assert_eq!(sid_hash(1, "abc"), sha1_smol::Sha1::from("1 abc https://www.youtube.com").digest().to_string());
        let cookies = Cookies(vec![("SAPISID".into(), "abc".into())]);
        assert!(cookies.authorization(1).unwrap().starts_with("SAPISIDHASH 1_"));
        assert!(Cookies::default().authorization(1).is_none());
    }

    #[test]
    fn scrapes_config_values() {
        assert_eq!(scrape(r#"x,"VISITOR_DATA":"Cg%3D","y""#, "VISITOR_DATA").as_deref(), Some("Cg%3D"));
    }

    #[test]
    fn account_actions_need_sign_in() {
        let out = run("rate", &json!({ "id": "a", "rating": "LIKE" }), &Cookies::default());
        assert!(out.is_err());
    }
}

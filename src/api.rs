//! The one place HTTP happens. Callers get parsed data or an `ApiError` whose
//! `kind` they can switch on; nobody else reads status codes.

use std::fmt;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::Value;
use url::form_urlencoded;

use crate::types::{EntriesPage, FeedHealthRow, QuickReadsSave, QuickReadsStatus};

/// No hung request may outlive the poll interval by much: the poller queues at
/// most one catch-up tick, and a request that dangles for minutes would hold
/// that slot the whole time.
const TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiErrorKind {
    Unauthorized,
    RateLimited,
    Server,
    Network,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApiError {
    pub kind: ApiErrorKind,
    /// The server's { error } code when it sent one ("not_connected", ...).
    /// The server owns the codes; the caller owns the English.
    pub code: Option<String>,
    pub message: String,
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ApiError {}

/// The HTTP layer, split out so tests can stand in for the network. `Err` is
/// a network-level failure; any status comes back as `Ok`.
pub trait Transport: Send + Sync {
    fn send(&self, method: &str, url: &str, bearer: &str, body: Option<&str>) -> Result<(u16, String), String>;
}

pub struct UreqTransport {
    agent: ureq::Agent,
}

impl Default for UreqTransport {
    fn default() -> Self {
        UreqTransport { agent: ureq::AgentBuilder::new().timeout(TIMEOUT).build() }
    }
}

impl Transport for UreqTransport {
    fn send(&self, method: &str, url: &str, bearer: &str, body: Option<&str>) -> Result<(u16, String), String> {
        let req = self.agent.request(method, url).set("authorization", &format!("Bearer {bearer}"));
        let result = match body {
            Some(b) => req.set("content-type", "application/json").send_string(b),
            None => req.call(),
        };
        match result {
            Ok(res) => {
                let status = res.status();
                res.into_string().map(|b| (status, b)).map_err(|e| e.to_string())
            }
            Err(ureq::Error::Status(code, res)) => Ok((code, res.into_string().unwrap_or_default())),
            Err(e) => Err(e.to_string()),
        }
    }
}

pub struct Client<T: Transport = UreqTransport> {
    server_url: String,
    token: String,
    transport: T,
}

impl Client<UreqTransport> {
    pub fn new(server_url: &str, token: &str) -> Self {
        Client::with_transport(server_url, token, UreqTransport::default())
    }
}

impl<T: Transport> Client<T> {
    pub fn with_transport(server_url: &str, token: &str, transport: T) -> Self {
        Client { server_url: server_url.to_string(), token: token.to_string(), transport }
    }

    fn request<R: DeserializeOwned>(&self, method: &str, path: &str, body: Option<Value>) -> Result<R, ApiError> {
        let url = format!("{}{path}", self.server_url);
        let body = body.map(|b| b.to_string());
        let (status, text) = self.transport.send(method, &url, &self.token, body.as_deref()).map_err(|_| ApiError {
            kind: ApiErrorKind::Network,
            code: None,
            message: format!("Could not reach {}", self.server_url),
        })?;

        if (200..300).contains(&status) {
            return serde_json::from_str(&text).map_err(|_| ApiError {
                kind: ApiErrorKind::Server,
                code: None,
                message: "The server sent a response this version cannot read.".into(),
            });
        }

        // An HTML error page from a proxy has no code; the status is enough.
        let code = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v.get("error")?.as_str().map(String::from));
        let (kind, message) = match status {
            401 => (ApiErrorKind::Unauthorized, "The server rejected this token.".to_string()),
            429 => (ApiErrorKind::RateLimited, "Rate limited; slowing down.".to_string()),
            s => (ApiErrorKind::Server, format!("The server answered {s}.")),
        };
        Err(ApiError { kind, code, message })
    }

    pub fn entries(&self, limit: usize, after: Option<&str>, folder_id: Option<&str>) -> Result<EntriesPage, ApiError> {
        let mut q = form_urlencoded::Serializer::new(String::new());
        q.append_pair("limit", &limit.to_string());
        if let Some(a) = after {
            q.append_pair("after", a);
        }
        if let Some(f) = folder_id {
            q.append_pair("folder_id", f);
        }
        self.request("GET", &format!("/v1/entries?{}", q.finish()), None)
    }

    pub fn new_count(&self, since: &str, folder_id: Option<&str>) -> Result<u64, ApiError> {
        let mut q = form_urlencoded::Serializer::new(String::new());
        q.append_pair("since", since);
        if let Some(f) = folder_id {
            q.append_pair("folder_id", f);
        }
        let v: Value = self.request("GET", &format!("/v1/entries/new-count?{}", q.finish()), None)?;
        Ok(v.get("count").and_then(Value::as_u64).unwrap_or(0))
    }

    pub fn feed_health(&self) -> Result<Vec<FeedHealthRow>, ApiError> {
        self.request("GET", "/v1/feed-health", None)
    }

    pub fn quick_reads_status(&self) -> Result<QuickReadsStatus, ApiError> {
        self.request("GET", "/v1/integrations/quickreads", None)
    }

    pub fn save_to_quick_reads(&self, entry_id: &str) -> Result<QuickReadsSave, ApiError> {
        self.request("POST", "/v1/integrations/quickreads/save", Some(serde_json::json!({ "entry_id": entry_id })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Stub {
        reply: Result<(u16, String), String>,
        seen: Mutex<Vec<(String, String, String, Option<String>)>>,
    }

    impl Stub {
        fn new(reply: Result<(u16, &str), &str>) -> Self {
            Stub {
                reply: reply.map(|(s, b)| (s, b.to_string())).map_err(String::from),
                seen: Mutex::new(vec![]),
            }
        }
    }

    impl Transport for &Stub {
        fn send(&self, method: &str, url: &str, bearer: &str, body: Option<&str>) -> Result<(u16, String), String> {
            self.seen.lock().unwrap().push((method.into(), url.into(), bearer.into(), body.map(String::from)));
            self.reply.clone()
        }
    }

    fn client(s: &Stub) -> Client<&Stub> {
        Client::with_transport("https://example.test", "bf_x", s)
    }

    #[test]
    fn requests_carry_the_token_and_parse() {
        let s = Stub::new(Ok((200, r#"{"items":[],"nextCursor":null}"#)));
        let page = client(&s).entries(50, Some("9"), Some("3")).unwrap();
        let (method, url, bearer, _) = s.seen.lock().unwrap()[0].clone();
        assert_eq!(method, "GET");
        assert_eq!(url, "https://example.test/v1/entries?limit=50&after=9&folder_id=3");
        assert_eq!(bearer, "bf_x");
        assert!(page.items.is_empty() && page.next_cursor.is_none());
    }

    #[test]
    fn new_count_and_quick_reads_status() {
        let s = Stub::new(Ok((200, r#"{"count":7}"#)));
        assert_eq!(client(&s).new_count("42", None).unwrap(), 7);
        assert!(s.seen.lock().unwrap()[0].1.ends_with("/v1/entries/new-count?since=42"));

        let s = Stub::new(Ok((200, r#"{"available":true,"connected":true,"account":"a@b.test"}"#)));
        let st = client(&s).quick_reads_status().unwrap();
        assert!(st.available && st.connected);
    }

    #[test]
    fn save_posts_the_entry_id() {
        let s = Stub::new(Ok((200, r#"{"alreadySaved":true,"readerUrl":null}"#)));
        assert!(client(&s).save_to_quick_reads("12").unwrap().already_saved);
        let (method, url, _, body) = s.seen.lock().unwrap()[0].clone();
        assert_eq!((method.as_str(), body.as_deref()), ("POST", Some(r#"{"entry_id":"12"}"#)));
        assert!(url.ends_with("/v1/integrations/quickreads/save"));
    }

    #[test]
    fn error_kinds_and_codes() {
        let kind = |reply| client(&Stub::new(reply)).entries(50, None, None).unwrap_err();
        assert_eq!(kind(Ok((401, r#"{"error":"unauthorized"}"#))).kind, ApiErrorKind::Unauthorized);
        assert_eq!(kind(Ok((429, "slow down"))).kind, ApiErrorKind::RateLimited);
        assert_eq!(kind(Err("fetch failed")).kind, ApiErrorKind::Network);
        let e = client(&Stub::new(Ok((400, r#"{"error":"not_connected"}"#)))).save_to_quick_reads("1").unwrap_err();
        assert_eq!((e.kind, e.code.as_deref()), (ApiErrorKind::Server, Some("not_connected")));
    }
}

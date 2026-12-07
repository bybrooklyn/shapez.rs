//! `ClientAPI`: the puzzle DLC's backend at api.shapez.io. Each request
//! runs on a thread of its own (in a browser, as a `fetch`) and is polled
//! ([`Pending::poll`]) where upstream awaits its promise.

use std::sync::Mutex;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use shapez_render::translations::{has, t};
use shapez_sim::save::json;
use shapez_sim::save::value::{Object, Value};

/// `getEndpoint()`.
pub const ENDPOINT: &str = "https://api.shapez.io";
/// The `x-api-key` header upstream sends.
const API_KEY: &str = "d5c54aaa491f200709afff082c153ef2";
/// `timeoutPromise(fetch(...), 15000)`.
const TIMEOUT_MS: u64 = 15000;

/// `clientApi.token`: the session token (one per app).
static TOKEN: Mutex<Option<String>> = Mutex::new(None);

/// `isLoggedIn()`.
pub fn is_logged_in() -> bool {
    TOKEN
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|t| !t.is_empty())
}

pub fn token() -> Option<String> {
    TOKEN.lock().unwrap().clone()
}

/// `this.token = token` (after the token dialog), or a log out.
pub fn set_token(token: Option<String>) {
    *TOKEN.lock().unwrap() = token;
}

/// `localStorage.getItem("dev_api_auth_token")`: a token given up front
/// skips the token dialog.
pub fn dev_token() -> Option<String> {
    std::env::var("SHAPEZ_API_TOKEN").ok()
}

/// A request in flight: its promise.
#[derive(Debug)]
pub struct Pending(Receiver<Result<Value, String>>);

impl Pending {
    /// A promise that is already settled.
    pub fn settled(result: Result<Value, String>) -> Pending {
        let (tx, rx) = channel();
        let _ = tx.send(result);
        Pending(rx)
    }

    /// The result once the request has settled.
    pub fn poll(&self) -> Option<Result<Value, String>> {
        match self.0.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("TypeError: Failed to fetch".into())),
        }
    }
}

/// `_request(endpoint, { method, body })`: a non-200 status, a body that
/// isn't JSON or a `{ error }` reply rejects (the error translated from
/// `backendErrors` when it has a text there).
pub fn request(endpoint: &str, post: bool, body: Option<Value>) -> Pending {
    let (tx, rx) = channel();
    let url = format!("{ENDPOINT}{endpoint}");
    let token = token();
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(move || {
        let _ = tx.send(fetch(&url, post, body, token));
    });
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(async move {
        let _ = tx.send(web_fetch(&url, post, body, token).await);
    });
    Pending(rx)
}

/// `fetch` itself, in the browser build.
#[cfg(target_arch = "wasm32")]
async fn web_fetch(
    url: &str,
    post: bool,
    body: Option<Value>,
    token: Option<String>,
) -> Result<Value, String> {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;
    let failed = |_| "TypeError: Failed to fetch".to_string();
    let init = web_sys::RequestInit::new();
    init.set_method(if post { "POST" } else { "GET" });
    let headers = web_sys::Headers::new().map_err(failed)?;
    headers.set("x-api-key", API_KEY).map_err(failed)?;
    headers
        .set("Content-Type", "application/json")
        .map_err(failed)?;
    if !post {
        headers.set("Cache-Control", "no-cache").map_err(failed)?;
    }
    if let Some(token) = &token {
        headers.set("x-token", token).map_err(failed)?;
    }
    init.set_headers(&headers);
    init.set_signal(Some(&web_sys::AbortSignal::timeout_with_u32(
        TIMEOUT_MS as u32,
    )));
    if let (true, Some(b)) = (post, &body) {
        init.set_body(&json::stringify(b).into());
    }
    let request = web_sys::Request::new_with_str_and_init(url, &init).map_err(failed)?;
    let window = web_sys::window().ok_or("TypeError: Failed to fetch")?;
    let response: web_sys::Response = JsFuture::from(window.fetch_with_request(&request))
        .await
        .map_err(|e| {
            let timed_out = e
                .dyn_ref::<js_sys::Error>()
                .is_some_and(|e| e.name() == "TimeoutError");
            if timed_out {
                format!("timeout of {TIMEOUT_MS} ms exceeded")
            } else {
                "TypeError: Failed to fetch".to_string()
            }
        })?
        .dyn_into()
        .map_err(failed)?;
    if response.status() != 200 {
        return Err(format!(
            "bad-status: {} / {}",
            response.status(),
            response.status_text()
        ));
    }
    let text = JsFuture::from(response.text().map_err(failed)?)
        .await
        .map_err(failed)?
        .as_string()
        .unwrap_or_default();
    settle(&text)
}

#[cfg(not(target_arch = "wasm32"))]
fn fetch(
    url: &str,
    post: bool,
    body: Option<Value>,
    token: Option<String>,
) -> Result<Value, String> {
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_millis(TIMEOUT_MS)))
            .build(),
    );
    let response = if post {
        let mut req = agent
            .post(url)
            .header("x-api-key", API_KEY)
            .header("Content-Type", "application/json");
        if let Some(token) = &token {
            req = req.header("x-token", token);
        }
        // `body: undefined` sends nothing.
        match body {
            Some(b) => req.send(json::stringify(&b)),
            None => req.send_empty(),
        }
    } else {
        let mut req = agent
            .get(url)
            .header("x-api-key", API_KEY)
            .header("Content-Type", "application/json")
            .header("Cache-Control", "no-cache");
        if let Some(token) = &token {
            req = req.header("x-token", token);
        }
        req.call()
    };
    let mut response = response.map_err(|e| match e {
        ureq::Error::Timeout(_) => format!("timeout of {TIMEOUT_MS} ms exceeded"),
        // `fetch` rejects with a TypeError on a network failure.
        _ => "TypeError: Failed to fetch".to_string(),
    })?;
    let status = response.status();
    if status.as_u16() != 200 {
        return Err(format!(
            "bad-status: {} / {}",
            status.as_u16(),
            status.canonical_reason().unwrap_or("")
        ));
    }
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|_| "TypeError: Failed to fetch".to_string())?;
    settle(&text)
}

/// A 200 reply's body: its JSON, or its `{ error }` as the rejection.
fn settle(text: &str) -> Result<Value, String> {
    let data = json::parse(text).map_err(|e| format!("SyntaxError: {e}"))?;
    if let Some(error) = data.as_object().and_then(|o| o.get("error"))
        && truthy(error)
    {
        let key = match error {
            Value::String(s) => s.clone(),
            other => json::stringify(other),
        };
        let path = format!("backendErrors.{key}");
        return Err(if has(&path) { t(&path) } else { key });
    }
    Ok(data)
}

/// JS truthiness.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => *n != 0.0 && !n.is_nan(),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// Every `api*` call but the login rejects with `not-logged-in` first.
fn logged_in(endpoint: &str, post: bool, body: Option<Value>) -> Pending {
    if !is_logged_in() {
        return Pending::settled(Err("not-logged-in".into()));
    }
    request(endpoint, post, body)
}

fn object(pairs: Vec<(&str, Value)>) -> Value {
    let mut o = Object::new();
    for (k, v) in pairs {
        o.insert(k.to_string(), v);
    }
    Value::Object(o)
}

/// `apiListPuzzles(category)`: `new`, `top-rated`, `mine` and the rest.
pub fn list_puzzles(category: &str) -> Pending {
    logged_in(&format!("/v1/puzzles/list/{category}"), false, None)
}

/// `apiSearchPuzzles(lastSearchOptions)`: `{ searchTerm, difficulty,
/// duration, includeCompleted }`.
pub fn search_puzzles(
    search_term: &str,
    difficulty: &str,
    duration: &str,
    include_completed: bool,
) -> Pending {
    logged_in(
        "/v1/puzzles/search",
        true,
        Some(object(vec![
            ("searchTerm", Value::String(search_term.into())),
            ("difficulty", Value::String(difficulty.into())),
            ("duration", Value::String(duration.into())),
            ("includeCompleted", Value::Bool(include_completed)),
        ])),
    )
}

/// `apiDownloadPuzzle(id)` and `apiDownloadPuzzleByKey(shortKey)`: the
/// same endpoint.
pub fn download_puzzle(id_or_key: &str) -> Pending {
    logged_in(&format!("/v1/puzzles/download/{id_or_key}"), false, None)
}

/// `apiDeletePuzzle(id)`.
pub fn delete_puzzle(id: i64) -> Pending {
    logged_in(
        &format!("/v1/puzzles/delete/{id}"),
        true,
        Some(Value::Object(Object::new())),
    )
}

/// `apiReportPuzzle(id, reason)`.
pub fn report_puzzle(id: i64, reason: &str) -> Pending {
    logged_in(
        &format!("/v1/puzzles/report/{id}"),
        true,
        Some(object(vec![("reason", Value::String(reason.into()))])),
    )
}

/// `apiCompletePuzzle(id, { time, liked })`.
pub fn complete_puzzle(id: i64, time: f64, liked: bool) -> Pending {
    logged_in(
        &format!("/v1/puzzles/complete/{id}"),
        true,
        Some(object(vec![
            ("time", Value::Number(time)),
            ("liked", Value::Bool(liked)),
        ])),
    )
}

/// `apiSubmitPuzzle({ title, shortKey, data })`: `data` goes as its JSON
/// text.
pub fn submit_puzzle(title: &str, short_key: &str, data: &Value) -> Pending {
    logged_in(
        "/v1/puzzles/submit",
        true,
        Some(object(vec![
            ("title", Value::String(title.into())),
            ("shortKey", Value::String(short_key.into())),
            ("data", Value::String(json::stringify(data))),
        ])),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_reject_until_logged_in() {
        set_token(None);
        let r = list_puzzles("new").poll();
        assert_eq!(r, Some(Err("not-logged-in".to_string())));
        set_token(Some("x".into()));
        assert!(is_logged_in());
        set_token(None);
    }
}

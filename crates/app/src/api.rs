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

/// Where requests go: [`ENDPOINT`], or `SHAPEZ_API_ENDPOINT` in a native
/// build (upstream's dev builds talk to a local server the same way).
pub fn endpoint() -> String {
    #[cfg(not(target_arch = "wasm32"))]
    if let Ok(e) = std::env::var("SHAPEZ_API_ENDPOINT")
        && !e.is_empty()
    {
        return e.trim_end_matches('/').to_string();
    }
    ENDPOINT.to_string()
}

/// The server's own Steam sign-in (`main_menu.js`'s `ssoSignIn` link):
/// Steam's login page, which ends on shapez.io with
/// `?steam_sso_auth_token=...` in the address when the account owns the
/// game.
pub fn steam_sign_in_url() -> String {
    format!("{}/v1/noauth/steam-sso", endpoint())
}

/// The sign-in token in an address the Steam sign-in ended on
/// (`preloader.js` reads `steam_sso_auth_token=` from the query), if the
/// pasted text is one.
pub fn sso_token_from(text: &str) -> Option<String> {
    const KEY: &str = "steam_sso_auth_token=";
    let at = text.find(KEY)? + KEY.len();
    let raw: String = text[at..]
        .chars()
        .take_while(|c| !matches!(c, '&' | '#') && !c.is_whitespace())
        .collect();
    let token = percent_decode(&raw);
    (!token.is_empty()).then_some(token)
}

/// `decodeURIComponent`, keeping a malformed escape as it is.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let escaped = (bytes[i] == b'%' && i + 2 < bytes.len())
            .then(|| Some(hex(bytes[i + 1])? * 16 + hex(bytes[i + 2])?))
            .flatten();
        match escaped {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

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

/// What a request sends: nothing, JSON (`JSON.stringify(body)`) or a bare
/// string (`/v1/sso/refresh` posts the token itself).
#[derive(Debug, Clone)]
enum Body {
    None,
    Json(Value),
    Text(String),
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
    send(endpoint, post, body.map_or(Body::None, Body::Json))
}

fn send(endpoint: &str, post: bool, body: Body) -> Pending {
    let (tx, rx) = channel();
    let url = format!("{}{endpoint}", self::endpoint());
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
    body: Body,
    token: Option<String>,
) -> Result<Value, String> {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;
    let failed = |_| "TypeError: Failed to fetch".to_string();
    let init = web_sys::RequestInit::new();
    init.set_method(if post { "POST" } else { "GET" });
    let headers = web_sys::Headers::new().map_err(failed)?;
    headers.set("x-api-key", API_KEY).map_err(failed)?;
    if !matches!(body, Body::Text(_)) {
        headers
            .set("Content-Type", "application/json")
            .map_err(failed)?;
    }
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
    match (post, &body) {
        (true, Body::Json(b)) => init.set_body(&json::stringify(b).into()),
        (true, Body::Text(t)) => init.set_body(&t.as_str().into()),
        _ => {}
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
fn fetch(url: &str, post: bool, body: Body, token: Option<String>) -> Result<Value, String> {
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_millis(TIMEOUT_MS)))
            .build(),
    );
    let response = if post {
        let mut req = agent.post(url).header("x-api-key", API_KEY);
        if !matches!(body, Body::Text(_)) {
            req = req.header("Content-Type", "application/json");
        }
        if let Some(token) = &token {
            req = req.header("x-token", token);
        }
        // `body: undefined` sends nothing.
        match body {
            Body::Json(b) => req.send(json::stringify(&b)),
            Body::Text(t) => req.send(t),
            Body::None => req.send_empty(),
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

// ---- the Steam sign-in's session --------------------------------------------

/// `steam_sso.js`'s `verify`: the sign-in token is traded for a session
/// token, and that one again every two minutes while the app runs.
pub const SSO_REFRESH_SECONDS: f64 = 120.0;

/// `fetch(apiUrl + "/v1/sso/refresh", { method: "POST", body: token })`.
pub fn sso_refresh(token: &str) -> Pending {
    send("/v1/sso/refresh", true, Body::Text(token.to_string()))
}

/// The new session token in a refresh's reply (`responseText.token`).
pub fn refreshed_token(reply: &Value) -> Option<String> {
    match reply.as_object()?.get("token")? {
        Value::String(t) if !t.is_empty() => Some(t.clone()),
        _ => None,
    }
}

/// Whether a failed refresh means the session is over (the server said
/// no), not just that it couldn't be reached.
pub fn refusal(error: &str) -> bool {
    !(error.starts_with("TypeError") || error.starts_with("timeout"))
}

/// A signed-in Steam session: where it's kept and when it's next renewed.
struct Session {
    file: Option<std::path::PathBuf>,
    next: f64,
    pending: Option<Pending>,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

/// The file a Steam session is kept in between runs, beside the app
/// settings (as the browser keeps `steam_sso_auth_token`).
pub fn session_file(dir: &std::path::Path) -> std::path::PathBuf {
    dir.join("puzzle_session")
}

/// A session kept from an earlier run.
pub fn saved_session(file: &std::path::Path) -> Option<String> {
    let bytes = shapez_save::fs::read(file).ok()?;
    let token = String::from_utf8(bytes).ok()?.trim().to_string();
    (!token.is_empty()).then_some(token)
}

fn save_session(file: &Option<std::path::PathBuf>, token: &str) {
    if let Some(f) = file {
        let _ = shapez_save::fs::write_synced(f, token.as_bytes());
    }
}

/// Logged in with a session token from `/v1/sso/refresh`: it's used for
/// every call, kept on disk and renewed every two minutes.
pub fn start_session(token: String, file: Option<std::path::PathBuf>, now: f64) {
    save_session(&file, &token);
    set_token(Some(token));
    *SESSION.lock().unwrap() = Some(Session {
        file,
        next: now + SSO_REFRESH_SECONDS,
        pending: None,
    });
}

/// Forgets the running session and logs out, leaving the kept one on
/// disk (as quitting the app does).
pub fn end_session() {
    *SESSION.lock().unwrap() = None;
    set_token(None);
}

/// Whether a Steam session is running.
pub fn has_session() -> bool {
    SESSION.lock().unwrap().is_some()
}

/// `setInterval(verify, 120000)`: renews the session when it's due. A
/// reply without a token logs out and forgets the session (upstream's
/// `?sso_logout`); a network failure keeps it for the next try.
pub fn tick(now: f64) {
    let mut guard = SESSION.lock().unwrap();
    let Some(session) = guard.as_mut() else {
        return;
    };
    if session.pending.is_none() && now >= session.next {
        session.next = now + SSO_REFRESH_SECONDS;
        if let Some(t) = token() {
            session.pending = Some(sso_refresh(&t));
        }
    }
    let Some(result) = session.pending.as_ref().and_then(Pending::poll) else {
        return;
    };
    session.pending = None;
    let over = match &result {
        Ok(reply) => match refreshed_token(reply) {
            Some(t) => {
                save_session(&session.file, &t);
                set_token(Some(t));
                false
            }
            None => true,
        },
        Err(e) => refusal(e),
    };
    if over {
        if let Some(f) = &session.file {
            let _ = shapez_save::fs::remove_file(f);
        }
        *guard = None;
        drop(guard);
        set_token(None);
    }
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

    #[test]
    fn the_steam_sign_in_token_comes_out_of_the_address() {
        assert_eq!(
            sso_token_from("https://shapez.io/?steam_sso_auth_token=ab%2Bc_d&x=1"),
            Some("ab+c_d".to_string())
        );
        assert_eq!(
            sso_token_from("  shapez.io?steam_sso_auth_token=xyz#top\n"),
            Some("xyz".to_string())
        );
        assert_eq!(sso_token_from("just-a-token"), None);
        assert_eq!(sso_token_from("?steam_sso_auth_token="), None);
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz%41"), "%zzA");
    }

    #[test]
    fn only_a_reached_server_ends_a_session() {
        assert!(!refusal("TypeError: Failed to fetch"));
        assert!(!refusal("timeout of 15000 ms exceeded"));
        assert!(refusal("bad-status: 401 / Unauthorized"));
        assert!(refusal("invalid-token"));
    }
}

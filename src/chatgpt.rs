//! Use the user's ChatGPT plan instead of an API key: Sign in with ChatGPT for open-source apps
//! (https://developers.openai.com/siwc/token-sharing-open-source), then streamed Responses requests.
//!
//! The browser does the sign-in; Caprec only receives a code on a loopback port (OAuth with PKCE, no
//! client secret). The tokens live in `chatgpt.json`, readable only by this user, like the API keys
//! (see settings.rs for why not the Keychain). They go to OpenAI only, and never to a page.
//! A failed plan request is never retried on the API key: that would bill the user silently.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const ISSUER: &str = "https://auth.openai.com";
pub const API: &str = "https://api.openai.com/v1";
const PLAN_SCOPE: &str = "chatgpt.tokens.use.direct";
const SCOPES: &str = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
/// First-time registration uses this id; the callback then issues the one to keep.
const REGISTER: &str = "dynamic_agent_client";
const CALLBACK: &str = "/auth/callback";
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);
/// Used when the account's model list cannot be read.
pub const MODEL_DEFAULT: &str = "gpt-6.3-astra";
const MAX_STREAM: u64 = 8_000_000;
const SIGN_IN_AGAIN: &str = "Your ChatGPT sign-in has ended. Sign in again in Settings → AI.";

/// Debug builds can point at a local stand-in server; a release build always talks to OpenAI.
fn base(var: &str, real: &str) -> String {
    if cfg!(debug_assertions) && let Ok(url) = std::env::var(var) { return url }
    real.into()
}
fn auth() -> String { base("CAPREC_TEST_OPENAI_AUTH", ISSUER) }
fn api() -> String { base("CAPREC_TEST_OPENAI_API", API) }

// ---------- the saved account ----------

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
struct Account {
    /// This computer, for OpenAI: random, made once, kept across sign-ins.
    host_id: String,
    /// Issued at the first sign-in and tied to that account; kept after signing out.
    client_id: String,
    subject: String,
    email: String,
    /// Signed in, but without permission to use the plan: ask for it again next time.
    declined: bool,
    access_token: String,
    refresh_token: String,
    expires_at: u64,
}

/// Held while the account file is read and changed: refresh tokens work once, so two requests must
/// not refresh at the same time.
static ACCOUNT: Mutex<()> = Mutex::new(());

fn file() -> std::path::PathBuf { crate::settings::support_dir().join("chatgpt.json") }

fn load() -> Account {
    std::fs::read_to_string(file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn store(a: &Account) -> Result<(), String> {
    crate::settings::write_atomic(&file(), serde_json::to_string(a).map_err(|e| e.to_string())?.as_bytes(), 0o600)
}

/// What the Settings page may know: never a token.
#[derive(Serialize)]
pub struct Status { signed_in: bool, known: bool, email: String, signing_in: bool }

pub fn status() -> Status {
    let a = load();
    Status { signed_in: !a.refresh_token.is_empty(), known: !a.client_id.is_empty(), email: a.email, signing_in: SIGNING_IN.load(Ordering::SeqCst) }
}

// ---------- signing in ----------

static SIGNING_IN: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);

struct SigningIn;
impl Drop for SigningIn { fn drop(&mut self) { SIGNING_IN.store(false, Ordering::SeqCst) } }

pub fn cancel_sign_in() { CANCEL.store(true, Ordering::SeqCst) }

/// Sign in through the browser. `other`: register another ChatGPT account instead of the saved one.
pub fn sign_in(other: bool, open: impl Fn(&str) -> Result<(), String>) -> Result<(), String> {
    if SIGNING_IN.swap(true, Ordering::SeqCst) { return Err("Finish signing in in your browser, or cancel first.".into()) }
    let _signing_in = SigningIn;
    CANCEL.store(false, Ordering::SeqCst);

    let mut saved = {
        let _lock = ACCOUNT.lock().unwrap_or_else(|e| e.into_inner());
        let mut a = load();
        if a.host_id.is_empty() {
            a.host_id = format!("urn:uuid:{}", uuid4()?);
            store(&a)?;
        }
        a
    };
    let returning = !other && !saved.client_id.is_empty();
    let (state, nonce, verifier) = (random()?, random()?, random()?);
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("Could not wait for the browser: {e}"))?;
    let redirect = format!("http://127.0.0.1:{}{CALLBACK}", listener.local_addr().map_err(|e| e.to_string())?.port());

    let mut url = url::Url::parse(&format!("{}/api/accounts/authorize", auth())).map_err(|e| e.to_string())?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("client_id", if returning { &saved.client_id } else { REGISTER })
            .append_pair("ext_agent_host_id", &saved.host_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", &redirect)
            .append_pair("scope", SCOPES)
            .append_pair("resource", API)
            .append_pair("state", &state)
            .append_pair("nonce", &nonce)
            .append_pair("code_challenge_method", "S256")
            .append_pair("code_challenge", &challenge(&verifier));
        if returning {
            if !saved.email.is_empty() { q.append_pair("login_hint", &saved.email); }
            if saved.declined { q.append_pair("prompt", "consent"); }
        } else {
            q.append_pair("agent_name_hint", "Caprec");
        }
    }
    open(url.as_str())?;

    let (code, issued) = wait_for_callback(&listener, &state)?;
    let client_id = match (returning, issued) {
        (true, Some(id)) if id != saved.client_id => return Err("ChatGPT answered for another app registration. Try again.".into()),
        (true, _) => saved.client_id.clone(),
        (false, Some(id)) if id != REGISTER => id,
        (false, _) => return Err("ChatGPT did not finish registering Caprec. Try again.".into()),
    };
    if !returning {
        // Keep the new registration even if the next step fails, so a retry does not make another.
        let _lock = ACCOUNT.lock().unwrap_or_else(|e| e.into_inner());
        saved = Account { host_id: saved.host_id, client_id: client_id.clone(), ..Account::default() };
        store(&saved)?;
    }
    let (status, v) = post_form(&format!("{}/api/accounts/oauth/token", auth()), &[
        ("grant_type", "authorization_code"), ("client_id", &client_id), ("code", &code),
        ("code_verifier", &verifier), ("redirect_uri", &redirect), ("resource", API),
    ])?;
    if status != 200 { return Err(format!("ChatGPT did not complete the sign-in (HTTP {status}). Try again.")) }
    let (subject, email) = identity(v["id_token"].as_str().unwrap_or(""), &client_id, &nonce, now())?;
    if returning && !saved.subject.is_empty() && subject != saved.subject {
        return Err("That is a different ChatGPT account. Choose “Use another account” to switch.".into());
    }
    saved = Account { host_id: saved.host_id, client_id, subject, email, ..Account::default() };
    let allowed = v["scope"].as_str().unwrap_or("").split_whitespace().any(|s| s == PLAN_SCOPE);
    saved.declined = !allowed;
    if allowed { take_tokens(&mut saved, &v)? }
    let _lock = ACCOUNT.lock().unwrap_or_else(|e| e.into_inner());
    store(&saved)?;
    if allowed { Ok(()) } else { Err("You signed in, but did not allow Caprec to use your ChatGPT plan. Sign in again to allow it.".into()) }
}

/// Copy a token answer into the account: new access token, its expiry and the replacement refresh token.
fn take_tokens(a: &mut Account, v: &Value) -> Result<(), String> {
    let access = v["access_token"].as_str().filter(|t| !t.is_empty()).ok_or("ChatGPT sent no access token. Try again.")?;
    if let Some(refresh) = v["refresh_token"].as_str().filter(|t| !t.is_empty()) { a.refresh_token = refresh.into(); }
    if a.refresh_token.is_empty() { return Err("ChatGPT sent no refresh token. Try again.".into()) }
    a.access_token = access.into();
    a.expires_at = now() + v["expires_in"].as_u64().unwrap_or(3600);
    Ok(())
}

/// Wait for the browser to come back with our `state`. Anything else that reaches the port gets a 404.
fn wait_for_callback(listener: &TcpListener, state: &str) -> Result<(String, Option<String>), String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let until = Instant::now() + SIGN_IN_TIMEOUT;
    loop {
        if CANCEL.load(Ordering::SeqCst) { return Err("Sign-in cancelled.".into()) }
        if Instant::now() > until { return Err("The sign-in took too long. Try again.".into()) }
        let Ok((mut stream, _)) = listener.accept() else { std::thread::sleep(Duration::from_millis(100)); continue };
        let answer = request_target(&mut stream).and_then(|target| callback(&target, state));
        let (line, text) = if answer.is_some() { ("200 OK", "You can close this tab and go back to Caprec.") } else { ("404 Not Found", "Not found") };
        let _ = write!(stream, "HTTP/1.1 {line}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{text}", text.len());
        if let Some(answer) = answer { return answer }
    }
}

/// The path and query of a GET request.
fn request_target(stream: &mut TcpStream) -> Option<String> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut line = String::new();
    BufReader::new(stream.take(16_384)).read_line(&mut line).ok()?;
    let mut words = line.split_whitespace();
    (words.next() == Some("GET")).then(|| words.next().map(String::from)).flatten()
}

/// None: not the answer to this sign-in. Else the code and the client id issued with it.
#[allow(clippy::type_complexity)]
fn callback(target: &str, state: &str) -> Option<Result<(String, Option<String>), String>> {
    let url = url::Url::parse("http://127.0.0.1").ok()?.join(target).ok()?;
    let get = |name: &str| url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned()).filter(|v| !v.is_empty());
    if url.path() != CALLBACK || get("state").as_deref() != Some(state) { return None }
    if let Some(error) = get("error") {
        return Some(Err(if error == "access_denied" { "You did not allow Caprec to use your ChatGPT plan.".into() }
            else { "ChatGPT could not sign you in. Try again.".to_string() }));
    }
    Some(get("code").map(|code| (code, get("client_id"))).ok_or_else(|| "ChatGPT sent no sign-in code. Try again.".into()))
}

/// Who signed in: (subject, email), once the ID token is for this app and this attempt.
// shortcut: the signature is not checked. The token comes straight from OpenAI's token endpoint over
// TLS, which OpenID Connect Core 3.1.3.7 (6) accepts instead; check it if one ever arrives another way.
fn identity(id_token: &str, client_id: &str, nonce: &str, now: u64) -> Result<(String, String), String> {
    let claims = id_token.split('.').nth(1).and_then(|p| URL_SAFE_NO_PAD.decode(p).ok())
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or(Value::Null);
    let audience = &claims["aud"];
    let ours = audience == client_id || audience.as_array().is_some_and(|all| all.iter().any(|a| a == client_id));
    let subject = claims["sub"].as_str().unwrap_or("");
    if claims["iss"] != ISSUER || !ours || claims["nonce"] != nonce || claims["exp"].as_u64().unwrap_or(0) <= now || subject.is_empty() {
        return Err("ChatGPT's answer did not match this sign-in. Try again.".into());
    }
    Ok((subject.into(), claims["email"].as_str().unwrap_or("").into()))
}

/// Forget the tokens and end the session at OpenAI. Ok(false): OpenAI could not be told.
pub fn sign_out() -> Result<bool, String> {
    let _lock = ACCOUNT.lock().unwrap_or_else(|e| e.into_inner());
    let mut a = load();
    let token = std::mem::take(&mut a.refresh_token);
    a.access_token.clear();
    a.expires_at = 0;
    store(&a)?;
    Ok(token.is_empty() || revoke(&token, &a.client_id).is_some())
}

fn revoke(token: &str, client_id: &str) -> Option<()> {
    let text = agent(Duration::from_secs(15)).get(&format!("{}/.well-known/openid-configuration", auth())).call().ok()?
        .into_body().read_to_string().ok()?;
    let config: Value = serde_json::from_str(&text).ok()?;
    let url = config["revocation_endpoint"].as_str().filter(|u| u.starts_with(&format!("{}/", auth())))?;
    let (status, _) = post_form(url, &[("token", token), ("token_type_hint", "refresh_token"), ("client_id", client_id)]).ok()?;
    (status == 200).then_some(())
}

// ---------- requests ----------

/// Why a plan request failed. `fatal`: no other request will work until the user does something.
#[derive(Debug, PartialEq)]
pub struct Failed { pub fatal: bool, pub message: String }

fn soft(message: impl Into<String>) -> Failed { Failed { fatal: false, message: message.into() } }
fn fatal(message: impl Into<String>) -> Failed { Failed { fatal: true, message: message.into() } }

/// A working access token, refreshed when it is about to end or when `refused` was just turned down.
fn access_token(refused: Option<&str>) -> Result<String, Failed> {
    let _lock = ACCOUNT.lock().unwrap_or_else(|e| e.into_inner());
    let mut a = load();
    if a.refresh_token.is_empty() { return Err(fatal(SIGN_IN_AGAIN)) }
    if a.expires_at > now() + 120 && refused != Some(a.access_token.as_str()) { return Ok(a.access_token) }
    let (status, v) = post_form(&format!("{}/api/accounts/oauth/token", auth()), &[
        ("grant_type", "refresh_token"), ("client_id", &a.client_id), ("refresh_token", &a.refresh_token), ("resource", API),
    ]).map_err(soft)?;
    if status != 200 {
        if refresh_is_dead(&v) {
            (a.access_token, a.refresh_token, a.expires_at) = (String::new(), String::new(), 0);
            let _ = store(&a);
            return Err(fatal(SIGN_IN_AGAIN));
        }
        return Err(soft(format!("ChatGPT could not renew your sign-in (HTTP {status}). Try again in a moment.")));
    }
    take_tokens(&mut a, &v).map_err(soft)?;
    store(&a).map_err(soft)?;
    Ok(a.access_token)
}

/// The refresh token itself is no good, as opposed to a server or network problem.
fn refresh_is_dead(v: &Value) -> bool {
    let code = v["error"].as_str().or(v["error"]["code"].as_str()).unwrap_or("");
    matches!(code, "invalid_grant" | "invalid_refresh_token" | "token_expired" | "refresh_token_expired" | "refresh_token_invalidated" | "refresh_token_reused")
}

#[derive(Serialize, Clone)]
pub struct Model { pub slug: String, pub name: String }

/// The models this account's plan offers, in OpenAI's order.
pub fn models() -> Result<Vec<Model>, String> {
    let token = access_token(None).map_err(|e| e.message)?;
    let v = crate::dictate::read(agent(Duration::from_secs(20)).get(&format!("{}/models", api()))
        .header("authorization", &format!("Bearer {token}")).call())?;
    Ok(listed(&v))
}

fn listed(v: &Value) -> Vec<Model> {
    v["models"].as_array().into_iter().flatten().filter(|m| m["visibility"] == "list")
        .filter_map(|m| {
            let slug = m["slug"].as_str()?.to_string();
            Some(Model { name: m["display_name"].as_str().unwrap_or(&slug).into(), slug })
        }).collect()
}

/// Send a Responses request on the plan and read its stream to the end. `on_event` gets each piece of
/// text (empty for other events) and can stop the request with an error. Returns the output items.
pub fn respond(mut body: Value, timeout: Duration, mut on_event: impl FnMut(&str) -> Result<(), String>) -> Result<Vec<Value>, Failed> {
    body["store"] = false.into(); // both required on this route
    body["stream"] = true.into();
    let body = body.to_string();
    let mut refused: Option<String> = None;
    loop {
        let token = access_token(refused.as_deref())?;
        let response = agent(timeout).post(&format!("{}/responses", api()))
            .header("content-type", "application/json")
            .header("authorization", &format!("Bearer {token}"))
            .send(&body)
            .map_err(|_| soft("Could not reach ChatGPT. Check your connection."))?;
        let status = response.status().as_u16();
        if status == 200 {
            return read_stream(BufReader::new(response.into_body().into_reader().take(MAX_STREAM)), &mut on_event);
        }
        if status == 401 && refused.is_none() {
            refused = Some(token);
            continue;
        }
        return Err(problem(status, &response.into_body().read_to_string().unwrap_or_default()));
    }
}

fn read_stream(reader: impl BufRead, on_event: &mut impl FnMut(&str) -> Result<(), String>) -> Result<Vec<Value>, Failed> {
    let mut items = vec![];
    for line in reader.lines() {
        let line = line.map_err(|_| soft("The connection to ChatGPT was interrupted."))?;
        let Some(data) = line.strip_prefix("data:") else { continue };
        let Ok(event) = serde_json::from_str::<Value>(data.trim()) else { continue };
        let kind = event["type"].as_str().unwrap_or("");
        on_event(if kind == "response.output_text.delta" { event["delta"].as_str().unwrap_or("") } else { "" }).map_err(soft)?;
        match kind {
            "response.output_item.done" => items.push(event["item"].clone()),
            "response.completed" => {
                return Ok(match event["response"]["output"].as_array() {
                    Some(output) if !output.is_empty() => output.clone(),
                    _ => items,
                });
            }
            "response.incomplete" => return Err(soft("ChatGPT's answer was cut off. Try again.")),
            "response.failed" => return Err(problem(200, &json!({ "error": event["response"]["error"] }).to_string())),
            "error" => return Err(problem(200, &json!({ "error": if event["error"].is_object() { event["error"].clone() } else { event } }).to_string())),
            _ => {}
        }
    }
    Err(soft("ChatGPT's answer stopped before the end. Try again."))
}

/// Say what went wrong and what to do about it.
fn problem(status: u16, body: &str) -> Failed {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let detail: String = v["error"]["message"].as_str().or(v["detail"].as_str()).unwrap_or("").chars().take(200).collect();
    match v["error"]["code"].as_str().unwrap_or("") {
        "subscription_sharing_usage_limit_exceeded" =>
            fatal("You have reached your ChatGPT plan's limit, or the limit set for Caprec. See chatgpt.com/settings/usage, or turn off “Use my ChatGPT plan” in Settings → AI."),
        "subscription_sharing_user_not_eligible" =>
            fatal("This ChatGPT account or workspace cannot share its plan with apps. Use an API key in Settings → AI instead."),
        "subscription_sharing_usage_unavailable" | "subscription_sharing_user_unavailable" => soft("ChatGPT could not check your plan just now. Try again in a moment."),
        "subscription_sharing_invalid_user" => fatal(SIGN_IN_AGAIN),
        _ => match status {
            401 => fatal(SIGN_IN_AGAIN),
            403 => fatal(format!("ChatGPT refused the request (HTTP 403). {detail}").trim_end().to_string()),
            404 => fatal(format!("Your ChatGPT plan has no such model. Choose another in Settings → AI. {detail}").trim_end().to_string()),
            429 => soft("ChatGPT is limiting requests just now. Try again in a moment."),
            200 => soft(format!("ChatGPT could not answer. {detail}").trim_end().to_string()),
            _ => soft(format!("ChatGPT could not answer (HTTP {status}). {detail}").trim_end().to_string()),
        },
    }
}

/// Run a chat-completions request (as Ask AI and dictation clean-up build them) on the plan.
pub fn chat(body: &Value, timeout: Duration, on_event: impl FnMut(&str) -> Result<(), String>) -> Result<String, String> {
    let output = respond(from_chat(body), timeout, on_event).map_err(|e| e.message)?;
    let text = crate::live::reply_text(&output);
    if text.is_empty() { Err("ChatGPT sent an empty answer.".into()) } else { Ok(text) }
}

/// The same conversation in the Responses shape: system messages become the instructions.
fn from_chat(body: &Value) -> Value {
    let mut instructions = vec![];
    let mut input = vec![];
    for m in body["messages"].as_array().into_iter().flatten() {
        let role = m["role"].as_str().unwrap_or("user");
        if role == "system" {
            instructions.push(m["content"].as_str().unwrap_or(""));
            continue;
        }
        let kind = if role == "assistant" { "output_text" } else { "input_text" };
        let content: Vec<Value> = match &m["content"] {
            Value::Array(parts) => parts.iter().map(|p| if p["type"] == "image_url" {
                json!({ "type": "input_image", "image_url": p["image_url"]["url"] })
            } else {
                json!({ "type": kind, "text": p["text"] })
            }).collect(),
            text => vec![json!({ "type": kind, "text": text })],
        };
        input.push(json!({ "role": role, "content": content }));
    }
    json!({ "model": body["model"], "instructions": instructions.join("\n\n"), "input": input, "reasoning": { "effort": "low" } })
}

/// This route takes function tools only inside a namespace; calls still come back by their own name.
pub fn namespaced(tools: Value) -> Value {
    json!([{ "type": "namespace", "name": "desktop", "description": "See and act on the user's desktop.", "tools": tools }])
}

// ---------- small helpers ----------

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0).timeout_global(Some(timeout)).build().into()
}

fn post_form(url: &str, fields: &[(&str, &str)]) -> Result<(u16, Value), String> {
    let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(fields).finish();
    let response = agent(Duration::from_secs(30)).post(url).header("content-type", "application/x-www-form-urlencoded").send(body)
        .map_err(|_| "Could not reach ChatGPT. Check your connection.".to_string())?;
    let status = response.status().as_u16();
    let text = response.into_body().read_to_string().unwrap_or_default();
    Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
}

fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

fn random_bytes<const N: usize>() -> Result<[u8; N], String> {
    let mut b = [0u8; N];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).map_err(|e| e.to_string())?;
    Ok(b)
}

fn random() -> Result<String, String> { Ok(URL_SAFE_NO_PAD.encode(random_bytes::<32>()?)) }

fn challenge(verifier: &str) -> String { URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())) }

fn uuid4() -> Result<String, String> {
    let mut b = random_bytes::<16>()?;
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Ok(format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_matches_the_rfc_example() {
        assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        let id = uuid4().unwrap();
        assert!(id.len() == 36 && id.as_bytes()[14] == b'4' && b"89ab".contains(&id.as_bytes()[19]), "{id}");
    }

    #[test]
    fn only_the_answer_to_this_sign_in_counts() {
        assert!(callback("/auth/callback?code=c&state=other", "s").is_none());
        assert!(callback("/auth/callback?code=c", "s").is_none());
        assert!(callback("/favicon.ico?state=s&code=c", "s").is_none());
        assert!(callback("/auth/callback?error=access_denied&state=forged", "s").is_none(), "another page cannot end the sign-in");
        assert_eq!(callback("/auth/callback?code=c%2F1&state=s&client_id=oaiapp_1", "s"), Some(Ok(("c/1".into(), Some("oaiapp_1".into())))));
        assert!(callback("/auth/callback?error=access_denied&state=s", "s").unwrap().is_err());
    }

    #[test]
    fn id_tokens_must_be_for_this_app_and_attempt() {
        let token = |claims: Value| format!("h.{}.s", URL_SAFE_NO_PAD.encode(claims.to_string()));
        let good = json!({ "iss": ISSUER, "aud": "app", "nonce": "n", "exp": 100, "sub": "u", "email": "a@example.com" });
        assert_eq!(identity(&token(good.clone()), "app", "n", 50).unwrap(), ("u".into(), "a@example.com".into()));
        for (key, value) in [("iss", json!("https://evil.example")), ("aud", json!("other")), ("nonce", json!("old")), ("exp", json!(50)), ("sub", json!(""))] {
            let mut bad = good.clone();
            bad[key] = value;
            assert!(identity(&token(bad), "app", "n", 50).is_err(), "{key}");
        }
        assert!(identity("", "app", "n", 50).is_err());
    }

    #[test]
    fn chat_requests_become_responses_requests() {
        let r = from_chat(&json!({ "model": "m", "messages": [
            { "role": "system", "content": "rules" },
            { "role": "user", "content": [{ "type": "image_url", "image_url": { "url": "data:x" } }, { "type": "text", "text": "what?" }] },
            { "role": "assistant", "content": "a chart" },
            { "role": "user", "content": "which?" },
        ] }));
        assert_eq!(r["instructions"], "rules");
        assert_eq!(r["input"][0]["content"], json!([{ "type": "input_image", "image_url": "data:x" }, { "type": "input_text", "text": "what?" }]));
        assert_eq!(r["input"][1]["content"][0]["type"], "output_text");
        assert_eq!(r["input"][2]["content"][0]["text"], "which?");
    }

    fn stream(events: &[Value]) -> Result<(Vec<Value>, String), Failed> {
        let text: String = events.iter().map(|e| format!("event: x\ndata: {e}\n\n")).collect();
        let mut said = String::new();
        read_stream(text.as_bytes(), &mut |t: &str| { said.push_str(t); Ok(()) }).map(|items| (items, said))
    }

    #[test]
    fn streams_are_read_to_the_end() {
        let item = json!({ "type": "function_call", "name": "click" });
        let delta = json!({ "type": "response.output_text.delta", "delta": "Hi" });
        let done = json!({ "type": "response.output_item.done", "item": item });
        let (items, said) = stream(&[delta.clone(), done.clone(), json!({ "type": "response.completed", "response": { "output": [] } })]).unwrap();
        assert_eq!((items, said.as_str()), (vec![item], "Hi"));
        assert!(stream(&[delta, done]).is_err(), "a cut stream is not an answer");
        let limit = json!({ "type": "response.failed", "response": { "error": { "code": "subscription_sharing_usage_limit_exceeded" } } });
        assert!(stream(&[limit]).unwrap_err().fatal);
        assert!(read_stream("data: {}\n".as_bytes(), &mut |_: &str| Err("stop".into())).is_err(), "the caller can stop it");
    }

    #[test]
    fn only_a_dead_refresh_token_signs_out() {
        assert!(refresh_is_dead(&json!({ "error": "invalid_grant" })));
        assert!(refresh_is_dead(&json!({ "error": { "code": "refresh_token_reused" } })));
        assert!(!refresh_is_dead(&json!({ "error": "temporarily_unavailable" })) && !refresh_is_dead(&Value::Null));
        assert!(!problem(503, r#"{"detail":"later"}"#).fatal);
    }

    #[test]
    fn only_listed_models_are_offered() {
        let m = listed(&json!({ "models": [{ "slug": "a", "display_name": "A", "visibility": "list" }, { "slug": "b", "visibility": "hide" }] }));
        assert_eq!((m.len(), m[0].slug.as_str(), m[0].name.as_str()), (1, "a", "A"));
    }

    /// The whole path against a stand-in for OpenAI, in a throwaway home folder:
    /// `HOME=$(mktemp -d) CAPREC_TEST_OPENAI_AUTH=http://127.0.0.1:18999 CAPREC_TEST_OPENAI_API=http://127.0.0.1:18999/v1 cargo test -- --ignored plan_end_to_end`
    #[test]
    #[ignore]
    fn plan_end_to_end() {
        use std::sync::{Arc, Mutex};
        assert!(auth().starts_with("http://127.0.0.1:18999") && api().starts_with("http://127.0.0.1:18999"), "set the variables above");
        assert!(!file().exists(), "use an empty HOME");
        let log: Arc<Mutex<Vec<String>>> = Arc::default();
        let nonce: Arc<Mutex<String>> = Arc::default();
        let (seen, want) = (log.clone(), nonce.clone());
        let server = TcpListener::bind("127.0.0.1:18999").unwrap();
        std::thread::spawn(move || for stream in server.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut head, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" { break }
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") { length = n.trim().parse().unwrap(); }
                head.push_str(&line);
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let body = String::from_utf8(body).unwrap();
            let path = head.split_whitespace().nth(1).unwrap().to_string();
            let refreshes = seen.lock().unwrap().iter().filter(|l| l.contains("grant_type=refresh_token")).count();
            seen.lock().unwrap().push(format!("{path} {body}"));
            let tokens = |n: usize| {
                let claims = json!({ "iss": ISSUER, "aud": "oaiapp_1", "nonce": *want.lock().unwrap(), "exp": now() + 60, "sub": "user-1", "email": "a@example.com" });
                json!({ "access_token": format!("access-{n}"), "refresh_token": format!("refresh-{n}"), "expires_in": 3600, "scope": SCOPES,
                    "id_token": format!("h.{}.s", URL_SAFE_NO_PAD.encode(claims.to_string())) })
            };
            let (status, answer) = match path.as_str() {
                "/api/accounts/oauth/token" if body.contains("refresh_token=refresh-1") => (400, json!({ "error": "invalid_grant" }).to_string()),
                "/api/accounts/oauth/token" if body.contains("grant_type=refresh_token") => (200, tokens(refreshes + 1).to_string()),
                "/api/accounts/oauth/token" => (200, tokens(0).to_string()),
                "/v1/models" => (200, json!({ "models": [{ "slug": "m1", "display_name": "M1", "visibility": "list" }] }).to_string()),
                "/v1/responses" if head.contains("Bearer access-0") => (401, "{}".into()),
                "/v1/responses" if body.contains("over the limit") => (429, json!({ "error": { "code": "subscription_sharing_usage_limit_exceeded" } }).to_string()),
                "/v1/responses" => (200, [json!({ "type": "response.output_text.delta", "delta": "Hello" }),
                    json!({ "type": "response.completed", "response": { "output": [{ "type": "message", "content": [{ "type": "output_text", "text": "Hello" }] }] } })]
                    .iter().map(|e| format!("data: {e}\n\n")).collect()),
                "/.well-known/openid-configuration" => (200, json!({ "revocation_endpoint": "http://127.0.0.1:18999/revoke" }).to_string()),
                "/revoke" => (200, String::new()),
                _ => (404, String::new()),
            };
            write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).unwrap();
        });
        // Stands in for the browser: a forged answer first, then the real one.
        let browser = |link: &str| {
            let url = url::Url::parse(link).unwrap();
            let get = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned()).unwrap_or_default();
            *nonce.lock().unwrap() = get("nonce");
            log.lock().unwrap().push(format!("browser client_id={}", get("client_id")));
            let (back, state) = (get("redirect_uri"), get("state"));
            std::thread::spawn(move || {
                let visit = |q: String| agent(Duration::from_secs(5)).get(&format!("{back}?{q}")).call().unwrap().status().as_u16();
                assert_eq!(visit("code=evil&state=forged".into()), 404);
                assert_eq!(visit(format!("code=good&client_id=oaiapp_1&state={state}")), 200);
            });
            Ok(())
        };
        sign_in(false, browser).unwrap();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(file().metadata().unwrap().permissions().mode() & 0o777, 0o600);
        assert!(status().signed_in && status().email == "a@example.com");
        assert_eq!(models().unwrap()[0].slug, "m1");

        // The first access token is refused: refreshed once, then answered.
        let ask = |text: &str| chat(&json!({ "model": "m1", "messages": [{ "role": "user", "content": text }] }), Duration::from_secs(5), |_| Ok(()));
        assert_eq!(ask("hi").unwrap(), "Hello");
        assert!(ask("over the limit").unwrap_err().contains("limit"));
        assert_eq!(ask("hi").unwrap(), "Hello");
        assert_eq!(log.lock().unwrap().iter().filter(|l| l.contains("grant_type=refresh_token")).count(), 1);

        // A dead refresh token ends the sign-in, and the next one reuses the registration.
        let mut a = load();
        a.expires_at = 0;
        store(&a).unwrap();
        assert_eq!(ask("hi").unwrap_err(), SIGN_IN_AGAIN);
        assert!(!status().signed_in && status().known);
        sign_in(false, browser).unwrap();
        assert!(sign_out().unwrap() && !status().signed_in);
        assert!(ask("hi").is_err());
        let log = log.lock().unwrap();
        assert!(log.iter().any(|l| l == "browser client_id=dynamic_agent_client") && log.iter().any(|l| l == "browser client_id=oaiapp_1"));
        assert!(log.iter().any(|l| l.starts_with("/revoke token=refresh-0")));
    }
}

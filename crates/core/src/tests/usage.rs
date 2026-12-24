use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::TestAppContext;
use kg_domain::{
    Op, OpError, OpResult, PreferenceOp, UsageAccount, UsageOp, UsageProvider, UsageStatus,
    UsageView,
};
use serde_json::{Value, json};

use super::Fixture;
use crate::Workspace;

#[derive(Clone)]
struct Endpoint {
    url: String,
    hits: Arc<AtomicUsize>,
    heads: Arc<Mutex<Vec<String>>>,
    reply: Arc<Mutex<(u16, String, Option<String>)>>,
}

impl Endpoint {
    fn start() -> Self {
        Self::at("/wham/usage")
    }

    fn at(path: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let endpoint = Self {
            url: format!("{base}{path}"),
            hits: Arc::default(),
            heads: Arc::default(),
            reply: Arc::new(Mutex::new((200, usage_reply(), None))),
        };
        let shared = endpoint.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut head = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() <= 2 {
                        break;
                    }
                    head.push_str(&line);
                }
                shared.hits.fetch_add(1, Ordering::SeqCst);
                shared.heads.lock().unwrap().push(head);
                let (status, body, location) = shared.reply.lock().unwrap().clone();
                let location = location.map_or(String::new(), |to| format!("Location: {to}\r\n"));
                let response = format!(
                    "HTTP/1.1 {status} X\r\n{location}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        endpoint
    }

    fn answer(&self, status: u16, body: &str) {
        *self.reply.lock().unwrap() = (status, body.to_owned(), None);
    }

    fn redirect(&self, to: &str) {
        *self.reply.lock().unwrap() = (302, String::new(), Some(to.to_owned()));
    }

    fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }

    fn last_head(&self) -> String {
        self.heads
            .lock()
            .unwrap()
            .last()
            .cloned()
            .unwrap_or_default()
    }
}

/// A server that accepts a request and never answers, so only the client's timeout ends it.
fn silent() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/wham/usage", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::sleep(Duration::from_secs(3));
            drop(stream);
        }
    });
    url
}

fn usage_reply() -> String {
    json!({
        "plan_type": "plus",
        "rate_limit": {
            "primary_window": {
                "used_percent": 40.0,
                "reset_at": 1_900_000_000,
                "limit_window_seconds": 18_000
            },
            "secondary_window": {
                "used_percent": 18.4,
                "reset_at": 1_900_500_000,
                "limit_window_seconds": 604_800
            }
        }
    })
    .to_string()
}

fn jwt(payload: &Value) -> String {
    let body = kg_domain::base64::encode_url_safe_no_pad(payload.to_string().as_bytes());
    format!("eyJhbGciOiJub25lIn0.{body}.signature")
}

/// Writes a sign-in file and returns its access token, which tests check is sent and never shown.
fn sign_in(home: &Path, expires: i64) -> String {
    let access = jwt(&json!({
        "exp": expires,
        "https://api.openai.com/auth": { "chatgpt_plan_type": "plus", "chatgpt_account_id": "acct-1" },
        "https://api.openai.com/profile": { "email": "person@example.test" }
    }));
    let auth = json!({
        "tokens": { "access_token": access, "id_token": jwt(&json!({})), "account_id": "acct-1" }
    });
    std::fs::create_dir_all(home).unwrap();
    std::fs::write(home.join("auth.json"), auth.to_string()).unwrap();
    access
}

fn far_future() -> i64 {
    4_102_444_800
}

fn past() -> i64 {
    1_000_000_000
}

async fn op(cx: &mut TestAppContext, op: Op) -> Result<OpResult, OpError> {
    cx.update(|cx| crate::Workspace::dispatch(op, cx)).await
}

async fn set_enabled(cx: &mut TestAppContext, on: bool) {
    op(
        cx,
        Op::Preference(PreferenceOp::Set {
            key: "usage-limits".into(),
            value: json!(on),
        }),
    )
    .await
    .unwrap();
}

async fn show(cx: &mut TestAppContext, usage: UsageOp) -> UsageView {
    let Ok(OpResult::Usage(view)) = op(cx, Op::Usage(usage)).await else {
        panic!("usage did not answer with a view");
    };
    view
}

#[cfg(unix)]
async fn claude_view(folder: &Path, cx: &mut TestAppContext) -> UsageView {
    cx.update(|cx| crate::use_claude_path(cx, Some(folder.as_os_str().to_owned())));
    set_enabled(cx, true).await;
    show(cx, UsageOp::Refresh).await
}

#[cfg(unix)]
fn claude_account(view: &UsageView) -> &UsageAccount {
    view.accounts
        .iter()
        .find(|account| account.provider == UsageProvider::Claude)
        .unwrap()
}

fn point_at(cx: &mut TestAppContext, home: Option<&Path>, url: &str) {
    let home: Option<PathBuf> = home.map(Path::to_path_buf);
    cx.update(|cx| crate::use_codex_source(cx, home, url.to_owned()));
}

fn point_at_opencode(cx: &mut TestAppContext, data: Option<&Path>, url: &str) {
    let data: Option<PathBuf> = data.map(Path::to_path_buf);
    cx.update(|cx| crate::use_opencode_source(cx, data, url.to_owned()));
}

const OPENCODE_MIGRATION: &str = "20260805200742_import_legacy_credentials";

fn opencode_dir(fixture: &Fixture) -> PathBuf {
    let dir = fixture.dir.path().join("opencode");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn opencode2_db(dir: &Path) -> rusqlite::Connection {
    let db = rusqlite::Connection::open(dir.join("opencode.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE migration (id TEXT PRIMARY KEY);
         CREATE TABLE credential (id TEXT PRIMARY KEY, integration_id TEXT, value TEXT, active INTEGER, time_created INTEGER);",
    )
    .unwrap();
    db.execute(
        "INSERT INTO migration (id) VALUES (?1)",
        [OPENCODE_MIGRATION],
    )
    .unwrap();
    db
}

fn insert_credential(
    db: &rusqlite::Connection,
    id: &str,
    integration: &str,
    value: &Value,
    active: i64,
    created: i64,
) {
    db.execute(
        "INSERT INTO credential (id, integration_id, value, active, time_created) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![id, integration, value.to_string(), active, created],
    )
    .unwrap();
}

fn oauth_value(token: &str, org: &str, email: Option<&str>, server: &str, expires: i64) -> Value {
    json!({
        "type": "oauth",
        "methodID": "device",
        "access": token,
        "expires": expires,
        "metadata": {
            "server": server,
            "accountID": "acct-1",
            "email": email,
            "orgID": org
        }
    })
}

fn key_value(key: &str) -> Value {
    json!({ "type": "key", "key": key })
}

fn opencode1_db(
    dir: &Path,
    email: &str,
    url: &str,
    token: &str,
    expiry: Option<i64>,
    org: Option<&str>,
) -> rusqlite::Connection {
    let db = rusqlite::Connection::open(dir.join("opencode.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE account (id TEXT PRIMARY KEY, email TEXT, url TEXT, access_token TEXT, token_expiry INTEGER);
         CREATE TABLE account_state (id INTEGER PRIMARY KEY, active_account_id TEXT, active_org_id TEXT);",
    )
    .unwrap();
    db.execute(
        "INSERT INTO account (id, email, url, access_token, token_expiry) VALUES ('acct-1', ?1, ?2, ?3, ?4)",
        rusqlite::params![email, url, token, expiry],
    )
    .unwrap();
    db.execute(
        "INSERT INTO account_state (id, active_account_id, active_org_id) VALUES (1, 'acct-1', ?1)",
        [org],
    )
    .unwrap();
    db
}

fn opencode_reply() -> String {
    json!({
        "usage": {
            "rolling": { "status": "ok", "percent": 40.0, "resetsAt": "2099-01-01T05:00:00Z" },
            "weekly": { "status": "rate-limited", "percent": 18.5, "resetsAt": "2099-01-05T00:00:00Z" },
            "monthly": { "status": "ok", "percent": 7.0, "resetsAt": "2099-02-01T00:00:00Z" }
        }
    })
    .to_string()
}

fn opencode_endpoint() -> Endpoint {
    let endpoint = Endpoint::at("");
    endpoint.answer(200, &opencode_reply());
    endpoint
}

fn opencode(view: &UsageView) -> Option<&UsageAccount> {
    view.accounts
        .iter()
        .find(|account| account.provider == UsageProvider::OpenCode)
}

fn opencode_error_text(view: &UsageView) -> String {
    match &opencode(view).unwrap().status {
        UsageStatus::Error { message } => message.clone(),
        other => panic!("expected an error, got {other:?}"),
    }
}

fn advance(cx: &mut TestAppContext, by: Duration) {
    cx.update(|cx| crate::advance_usage_clock(cx, by));
}

fn cached(cx: &mut TestAppContext) -> Vec<UsageAccount> {
    cx.update(|cx| Workspace::global(cx).read(cx).usage.accounts())
}

fn codex(view: &UsageView) -> Option<&UsageAccount> {
    view.accounts
        .iter()
        .find(|account| account.provider == UsageProvider::Codex)
}

fn error_text(view: &UsageView) -> String {
    match &codex(view).unwrap().status {
        UsageStatus::Error { message } => message.clone(),
        other => panic!("expected an error, got {other:?}"),
    }
}

#[gpui::test]
async fn the_preference_is_on_until_someone_saves_it(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    let view = show(cx, UsageOp::Show).await;
    assert!(view.enabled, "usage is on when nothing is saved");
}

#[gpui::test]
async fn nothing_is_read_while_the_preference_is_off(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = Endpoint::start();
    let home = fixture.dir.path().join("codex");
    sign_in(&home, far_future());
    point_at(cx, Some(&home), &endpoint.url);
    set_enabled(cx, false).await;

    let view = show(cx, UsageOp::Show).await;
    assert!(!view.enabled);
    assert!(view.accounts.is_empty());
    let view = show(cx, UsageOp::Refresh).await;
    assert!(!view.enabled);
    assert_eq!(endpoint.hits(), 0);
}

#[gpui::test]
async fn a_signed_in_codex_reading_shows_its_windows(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = Endpoint::start();
    let home = fixture.dir.path().join("codex");
    let token = sign_in(&home, far_future());
    point_at(cx, Some(&home), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Show).await;
    assert!(view.enabled);
    let account = codex(&view).expect("codex account");
    assert_eq!(account.status, UsageStatus::Ok);
    assert_eq!(account.email.as_deref(), Some("person@example.test"));
    assert_eq!(account.plan.as_deref(), Some("plus"));
    let labels: Vec<_> = account.windows.iter().map(|w| w.label.as_str()).collect();
    assert_eq!(labels, ["5h", "7d"]);
    assert!((account.windows[0].percent - 40.0).abs() < f64::EPSILON);
    assert_eq!(account.windows[0].resets_at, Some(1_900_000_000));
    assert_eq!(endpoint.hits(), 1);

    let head = endpoint.last_head();
    assert!(head.to_ascii_lowercase().contains("authorization: bearer "));
    assert!(head.contains(&token));
    assert!(head.contains("chatgpt-account-id: acct-1"));
    assert!(!serde_json::to_string(&view).unwrap().contains(&token));
}

#[gpui::test]
async fn show_asks_again_only_after_two_minutes(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = Endpoint::start();
    let home = fixture.dir.path().join("codex");
    sign_in(&home, far_future());
    point_at(cx, Some(&home), &endpoint.url);
    set_enabled(cx, true).await;

    show(cx, UsageOp::Show).await;
    advance(cx, Duration::from_secs(60));
    show(cx, UsageOp::Show).await;
    assert_eq!(
        endpoint.hits(),
        1,
        "a reading under two minutes old is kept"
    );
    advance(cx, Duration::from_secs(61));
    show(cx, UsageOp::Show).await;
    assert_eq!(endpoint.hits(), 2);
}

#[gpui::test]
async fn refresh_waits_thirty_seconds_between_requests(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = Endpoint::start();
    let home = fixture.dir.path().join("codex");
    sign_in(&home, far_future());
    point_at(cx, Some(&home), &endpoint.url);
    set_enabled(cx, true).await;

    show(cx, UsageOp::Refresh).await;
    show(cx, UsageOp::Refresh).await;
    show(cx, UsageOp::Refresh).await;
    assert_eq!(endpoint.hits(), 1, "ten clicks are one request");
    advance(cx, Duration::from_secs(31));
    show(cx, UsageOp::Refresh).await;
    assert_eq!(endpoint.hits(), 2);
}

#[gpui::test]
async fn a_busy_answer_backs_off_one_minute_then_five(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = Endpoint::start();
    endpoint.answer(429, "{}");
    let home = fixture.dir.path().join("codex");
    sign_in(&home, far_future());
    point_at(cx, Some(&home), &endpoint.url);
    set_enabled(cx, true).await;

    show(cx, UsageOp::Refresh).await;
    assert_eq!(endpoint.hits(), 1);
    advance(cx, Duration::from_secs(59));
    show(cx, UsageOp::Refresh).await;
    assert_eq!(endpoint.hits(), 1, "no request inside the first minute");
    advance(cx, Duration::from_secs(2));
    show(cx, UsageOp::Refresh).await;
    assert_eq!(endpoint.hits(), 2);
    advance(cx, Duration::from_secs(240));
    show(cx, UsageOp::Refresh).await;
    assert_eq!(endpoint.hits(), 2, "the second back-off is five minutes");
    advance(cx, Duration::from_secs(61));
    show(cx, UsageOp::Refresh).await;
    assert_eq!(endpoint.hits(), 3);
}

#[gpui::test]
async fn a_server_error_backs_off_too(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = Endpoint::start();
    endpoint.answer(503, "{}");
    let home = fixture.dir.path().join("codex");
    sign_in(&home, far_future());
    point_at(cx, Some(&home), &endpoint.url);
    set_enabled(cx, true).await;

    show(cx, UsageOp::Refresh).await;
    show(cx, UsageOp::Refresh).await;
    assert_eq!(endpoint.hits(), 1);
    advance(cx, Duration::from_secs(61));
    show(cx, UsageOp::Refresh).await;
    assert_eq!(endpoint.hits(), 2);
}

#[gpui::test]
async fn an_expired_token_is_not_sent(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = Endpoint::start();
    let home = fixture.dir.path().join("codex");
    sign_in(&home, past());
    point_at(cx, Some(&home), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert_eq!(codex(&view).unwrap().status, UsageStatus::Expired);
    assert_eq!(endpoint.hits(), 0);
}

#[gpui::test]
async fn a_rejected_token_is_expired_and_never_refreshed(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = Endpoint::start();
    endpoint.answer(401, "{}");
    let home = fixture.dir.path().join("codex");
    let token = sign_in(&home, far_future());
    point_at(cx, Some(&home), &endpoint.url);
    set_enabled(cx, true).await;
    let before = std::fs::read_to_string(home.join("auth.json")).unwrap();

    let view = show(cx, UsageOp::Refresh).await;
    assert_eq!(codex(&view).unwrap().status, UsageStatus::Expired);
    assert_eq!(
        endpoint.hits(),
        1,
        "one request, and no refresh call after it"
    );
    assert_eq!(
        std::fs::read_to_string(home.join("auth.json")).unwrap(),
        before
    );
    assert!(!serde_json::to_string(&view).unwrap().contains(&token));
}

#[gpui::test]
async fn a_failed_refresh_keeps_the_last_reading_as_stale(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = Endpoint::start();
    let home = fixture.dir.path().join("codex");
    sign_in(&home, far_future());
    point_at(cx, Some(&home), &endpoint.url);
    set_enabled(cx, true).await;
    show(cx, UsageOp::Refresh).await;

    endpoint.answer(400, "boom");
    advance(cx, Duration::from_secs(31));
    let view = show(cx, UsageOp::Refresh).await;
    let account = codex(&view).unwrap();
    assert_eq!(account.status, UsageStatus::Stale);
    assert_eq!(account.windows.len(), 2, "the last good windows stay");
}

#[gpui::test]
async fn a_failed_first_reading_is_an_error_not_zero(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = Endpoint::start();
    endpoint.answer(400, "boom");
    let home = fixture.dir.path().join("codex");
    sign_in(&home, far_future());
    point_at(cx, Some(&home), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    let account = codex(&view).unwrap();
    assert!(matches!(account.status, UsageStatus::Error { .. }));
    assert!(account.windows.is_empty());
}

#[gpui::test]
async fn a_redirect_is_not_followed_so_the_token_stays_home(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let first = Endpoint::start();
    let second = Endpoint::start();
    first.redirect(&second.url);
    let home = fixture.dir.path().join("codex");
    let token = sign_in(&home, far_future());
    point_at(cx, Some(&home), &first.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert_eq!(error_text(&view), "Codex answered 302.");
    assert_eq!(first.hits(), 1);
    assert_eq!(second.hits(), 0, "the redirect target never sees the token");
    assert!(!serde_json::to_string(&view).unwrap().contains(&token));
}

#[gpui::test]
async fn an_oversized_reply_is_cut_off_at_one_mebibyte(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = Endpoint::start();
    let mut reply: Value = serde_json::from_str(&usage_reply()).unwrap();
    reply["padding"] = json!("x".repeat(1_100_000));
    endpoint.answer(200, &reply.to_string());
    let home = fixture.dir.path().join("codex");
    sign_in(&home, far_future());
    point_at(cx, Some(&home), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert!(matches!(
        codex(&view).unwrap().status,
        UsageStatus::Error { .. }
    ));
}

#[gpui::test]
async fn a_silent_endpoint_times_out_quickly(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let home = fixture.dir.path().join("codex");
    let token = sign_in(&home, far_future());
    point_at(cx, Some(&home), &silent());
    cx.update(|cx| crate::use_codex_timeout(cx, Duration::from_millis(300)));
    set_enabled(cx, true).await;

    let started = std::time::Instant::now();
    let view = show(cx, UsageOp::Refresh).await;
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the request was not cut off"
    );
    assert_eq!(error_text(&view), "Could not reach Codex.");
    assert!(!serde_json::to_string(&view).unwrap().contains(&token));
}

#[gpui::test]
async fn no_sign_in_means_no_account_and_no_request(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = Endpoint::start();
    point_at(cx, Some(&fixture.dir.path().join("missing")), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert!(view.enabled);
    assert!(view.accounts.is_empty());
    assert_eq!(endpoint.hits(), 0);
}

#[gpui::test]
async fn an_unset_source_reads_no_real_sign_in(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert!(view.enabled);
    assert!(
        view.accounts.is_empty(),
        "a test without a source reads nothing"
    );
}

#[gpui::test]
async fn an_api_key_sign_in_has_no_limits(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = Endpoint::start();
    let home = fixture.dir.path().join("codex");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(
        home.join("auth.json"),
        json!({ "OPENAI_API_KEY": "sk-fixture" }).to_string(),
    )
    .unwrap();
    point_at(cx, Some(&home), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert_eq!(codex(&view).unwrap().status, UsageStatus::NoLimits);
    assert_eq!(endpoint.hits(), 0);
}

#[gpui::test]
async fn an_endpoint_that_is_not_https_is_refused(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let home = fixture.dir.path().join("codex");
    sign_in(&home, far_future());
    point_at(cx, Some(&home), "http://example.test/wham/usage");
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert_eq!(error_text(&view), "Usage is only sent to the provider.");
}

#[gpui::test]
async fn turning_the_preference_off_drops_the_readings_at_once(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = Endpoint::start();
    let home = fixture.dir.path().join("codex");
    sign_in(&home, far_future());
    point_at(cx, Some(&home), &endpoint.url);
    set_enabled(cx, true).await;
    show(cx, UsageOp::Refresh).await;
    assert_eq!(cached(cx).len(), 1);

    set_enabled(cx, false).await;
    assert!(
        cached(cx).is_empty(),
        "the saved setting clears the cache without a usage op"
    );
    set_enabled(cx, true).await;
    show(cx, UsageOp::Show).await;
    assert_eq!(
        endpoint.hits(),
        2,
        "a turned-off reading is read again, not kept"
    );
}

/// A made-up `claude` that records its arguments and stdin, then prints `reply` and exits.
#[cfg(unix)]
fn fake_claude(folder: &Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;

    std::fs::create_dir_all(folder).unwrap();
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{dir}/args.txt'\npwd > '{dir}/cwd.txt'\necho start >> '{dir}/starts.txt'\ncat > '{dir}/stdin.txt'\ncat <<'REPLY'\n{body}\nREPLY\n",
        dir = folder.display(),
    );
    let path = folder.join("claude");
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    folder.to_path_buf()
}

#[cfg(unix)]
const CLAUDE_REPLY: &str = r#"{"type":"control_response","response":{"subtype":"success","request_id":"initialize","response":{"account":{"email":"person@example.test","subscriptionType":"max"}}}}
{"type":"control_response","response":{"subtype":"success","request_id":"usage","response":{"subscription_type":"max","rate_limits_available":true,"rate_limits":{"five_hour":{"utilization":37,"resets_at":"2099-01-01T05:00:00+00:00"},"seven_day":{"utilization":12,"resets_at":"2099-01-05T00:00:00+00:00"},"model_scoped":[{"display_name":"Sonnet","utilization":9,"resets_at":"2099-01-05T00:00:00+00:00"}]}}}}"#;

#[cfg(unix)]
#[gpui::test]
async fn claude_bars_come_from_the_installed_cli(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let folder = fake_claude(&fixture.dir.path().join("bin"), CLAUDE_REPLY);
    let view = claude_view(&folder, cx).await;
    let account = claude_account(&view);
    assert_eq!(account.status, UsageStatus::Ok);
    assert_eq!(account.plan.as_deref(), Some("Max"));
    let labels: Vec<_> = account.windows.iter().map(|w| w.label.as_str()).collect();
    assert_eq!(labels, ["5h", "7d", "7d · Sonnet"]);
    let stdin = std::fs::read_to_string(folder.join("stdin.txt")).unwrap();
    assert!(stdin.contains(r#""subtype":"get_usage""#));
    assert!(stdin.contains(r#""skip_behaviors":true"#));
    let args = std::fs::read_to_string(folder.join("args.txt")).unwrap();
    let args: Vec<&str> = args.lines().collect();
    let (flags, config) = args.split_at(CLAUDE_ARGS.len());
    assert_eq!(flags, CLAUDE_ARGS, "the exact flags, one per argument");
    assert_eq!(config.len(), 1, "then one path to the empty MCP config");
    let cwd = std::fs::read_to_string(folder.join("cwd.txt")).unwrap();
    let home = crate::host::program::user_home().unwrap();
    assert_eq!(
        std::fs::canonicalize(cwd.trim()).unwrap(),
        std::fs::canonicalize(home).unwrap(),
        "claude runs in the home folder, never in a project"
    );
}

#[cfg(unix)]
#[gpui::test]
async fn no_claude_on_the_path_is_a_message_not_a_crash(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let empty = fixture.dir.path().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let view = claude_view(&empty, cx).await;
    let account = claude_account(&view);
    assert_eq!(
        account.status,
        UsageStatus::Error {
            message: "Claude Code is not installed on this computer.".to_owned()
        }
    );
}

#[cfg(unix)]
#[gpui::test]
async fn a_slow_claude_is_stopped_and_says_so(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let fixture = Fixture::new(cx).await;
    let folder = fixture.dir.path().join("slow");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("claude");
    std::fs::write(&path, "#!/bin/sh\ncat > /dev/null\nsleep 30\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    cx.update(|cx| {
        crate::use_claude_path(cx, Some(folder.into_os_string()));
        crate::use_claude_timeout(cx, Duration::from_secs(1));
    });
    set_enabled(cx, true).await;

    let started = std::time::Instant::now();
    let view = show(cx, UsageOp::Refresh).await;
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the wait is cut short"
    );
    let account = claude_account(&view);
    assert_eq!(
        account.status,
        UsageStatus::Error {
            message: "Claude did not answer in time.".to_owned()
        }
    );
}

#[cfg(unix)]
#[gpui::test]
async fn a_reply_kagan_cannot_read_is_a_message(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let folder = fake_claude(&fixture.dir.path().join("bin"), "not json at all");
    let view = claude_view(&folder, cx).await;
    let account = claude_account(&view);
    assert_eq!(
        account.status,
        UsageStatus::Error {
            message: "Claude sent a reply kagan could not read.".to_owned()
        }
    );
}

#[cfg(unix)]
const CLAUDE_ARGS: &[&str] = &[
    "--output-format",
    "stream-json",
    "--verbose",
    "--input-format",
    "stream-json",
    "--no-session-persistence",
    "--setting-sources=",
    "--strict-mcp-config",
    "--mcp-config",
];

#[cfg(unix)]
#[gpui::test]
async fn two_quick_asks_start_one_claude(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let folder = fake_claude(&fixture.dir.path().join("bin"), CLAUDE_REPLY);
    cx.update(|cx| crate::use_claude_path(cx, Some(folder.clone().into_os_string())));
    set_enabled(cx, true).await;

    let first = cx.update(|cx| Workspace::dispatch(Op::Usage(UsageOp::Show), cx));
    let second = cx.update(|cx| Workspace::dispatch(Op::Usage(UsageOp::Show), cx));
    let (first, second) = futures::join!(first, second);
    first.unwrap();
    second.unwrap();
    let starts = std::fs::read_to_string(folder.join("starts.txt")).unwrap();
    assert_eq!(
        starts.lines().count(),
        1,
        "the second ask waits for the first"
    );
}

#[cfg(unix)]
#[gpui::test]
async fn antigravity_bars_come_from_agy_when_installed_and_hide_when_absent(
    cx: &mut TestAppContext,
) {
    use std::os::unix::fs::PermissionsExt as _;

    let fixture = Fixture::new(cx).await;
    let empty = fixture.dir.path().join("no-agy");
    std::fs::create_dir_all(&empty).unwrap();
    cx.update(|cx| {
        crate::use_agy_path(cx, Some(empty.clone().into_os_string()), Some(empty));
    });
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert!(
        view.accounts
            .iter()
            .all(|account| account.provider != UsageProvider::Agy),
        "missing agy shows no account"
    );

    let bin = fixture.dir.path().join("agy-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let reply = r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-weekly","window":"weekly","remaining_fraction":0.9,"reset_time":"2099-01-08T00:00:00Z"},{"id":"gemini-5h","window":"5h","remaining_fraction":0.75,"reset_time":"2099-01-01T05:00:00Z"}]}]}}}"#;
    let script = format!("#!/bin/sh\ncat <<'JSON'\n{reply}\nJSON\n");
    let program = bin.join("agy");
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    cx.update(|cx| {
        crate::use_agy_path(cx, Some(bin.into_os_string()), None);
        crate::advance_usage_clock(cx, Duration::from_secs(31));
    });

    let view = show(cx, UsageOp::Refresh).await;
    let account = view
        .accounts
        .iter()
        .find(|account| account.provider == UsageProvider::Agy)
        .expect("installed agy appears in usage accounts");
    assert_eq!(account.status, UsageStatus::Ok);
    let labels: Vec<&str> = account.windows.iter().map(|w| w.label.as_str()).collect();
    assert_eq!(labels, ["5h · Gemini", "7d · Gemini"]);
}

#[cfg(unix)]
#[gpui::test]
async fn a_slow_agy_is_stopped_and_says_so(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let fixture = Fixture::new(cx).await;
    let folder = fixture.dir.path().join("slow-agy");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("agy");
    std::fs::write(&path, "#!/bin/sh\nsleep 30\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    cx.update(|cx| {
        crate::use_agy_path(cx, Some(folder.into_os_string()), None);
        crate::use_agy_timeout(cx, Duration::from_millis(100));
    });
    set_enabled(cx, true).await;

    let started = std::time::Instant::now();
    let view = show(cx, UsageOp::Refresh).await;
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the wait is cut short"
    );
    let account = view
        .accounts
        .iter()
        .find(|account| account.provider == UsageProvider::Agy)
        .unwrap();
    assert_eq!(
        account.status,
        UsageStatus::Error {
            message: "Antigravity did not answer in time.".to_owned()
        }
    );
}

#[gpui::test]
async fn opencode_oauth_shows_three_windows_and_sends_the_org_header(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    let dir = opencode_dir(&fixture);
    let db = opencode2_db(&dir);
    insert_credential(
        &db,
        "c1",
        "opencode-go",
        &oauth_value(
            "oauth-token-1",
            "org-secret-1",
            Some("person@example.test"),
            "https://opencode.ai/console",
            far_future() * 1000,
        ),
        1,
        10,
    );
    drop(db);
    point_at_opencode(cx, Some(&dir), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    let account = opencode(&view).expect("opencode account");
    assert_eq!(account.status, UsageStatus::Ok);
    assert_eq!(account.email.as_deref(), Some("person@example.test"));
    assert_eq!(account.plan.as_deref(), Some("Go"));
    let labels: Vec<_> = account.windows.iter().map(|w| w.label.as_str()).collect();
    assert_eq!(labels, ["5h", "7d", "month"]);
    assert!((account.windows[0].percent - 40.0).abs() < f64::EPSILON);
    assert!((account.windows[1].percent - 18.5).abs() < f64::EPSILON);
    assert!((account.windows[2].percent - 7.0).abs() < f64::EPSILON);
    assert_eq!(account.windows[0].resets_at, Some(4_070_926_800));
    assert_eq!(account.windows[1].resets_at, Some(4_071_254_400));
    assert_eq!(account.windows[2].resets_at, Some(4_073_587_200));
    assert_eq!(endpoint.hits(), 1);
    let head = endpoint.last_head().to_ascii_lowercase();
    assert!(head.starts_with("get /inference/go/v1/usage "), "{head}");
    assert!(
        head.contains("authorization: bearer oauth-token-1"),
        "{head}"
    );
    assert!(head.contains("x-opencode-org-id: org-secret-1"), "{head}");
    let json = serde_json::to_string(&view).unwrap();
    assert!(!json.contains("oauth-token-1"));
    assert!(!json.contains("org-secret-1"));
}

#[gpui::test]
async fn opencode2_key_uses_the_zen_endpoint_and_wins_over_opencode(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    let dir = opencode_dir(&fixture);
    let db = opencode2_db(&dir);
    insert_credential(&db, "c1", "opencode-go", &key_value("go-key-1"), 1, 5);
    insert_credential(&db, "c2", "opencode", &key_value("other-key-1"), 1, 20);
    drop(db);
    point_at_opencode(cx, Some(&dir), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    let account = opencode(&view).expect("opencode account");
    assert_eq!(account.status, UsageStatus::Ok);
    assert_eq!(account.email, None);
    assert_eq!(account.plan.as_deref(), Some("Go"));
    let head = endpoint.last_head().to_ascii_lowercase();
    assert!(head.starts_with("get /zen/go/v1/usage "), "{head}");
    assert!(head.contains("authorization: bearer go-key-1"), "{head}");
    assert!(!head.contains("x-opencode-org-id"), "{head}");
    assert!(!serde_json::to_string(&view).unwrap().contains("go-key-1"));
}

#[gpui::test]
async fn opencode2_active_row_wins_over_a_newer_inactive_row(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    let dir = opencode_dir(&fixture);
    let db = opencode2_db(&dir);
    insert_credential(&db, "c1", "opencode-go", &key_value("active-key-1"), 1, 10);
    insert_credential(
        &db,
        "c2",
        "opencode-go",
        &key_value("inactive-key-1"),
        0,
        20,
    );
    drop(db);
    point_at_opencode(cx, Some(&dir), &endpoint.url);
    set_enabled(cx, true).await;

    show(cx, UsageOp::Refresh).await;
    let head = endpoint.last_head().to_ascii_lowercase();
    assert!(
        head.contains("authorization: bearer active-key-1"),
        "{head}"
    );
    assert!(!head.contains("inactive-key-1"), "{head}");
}

#[gpui::test]
async fn opencode2_signed_out_ignores_a_stale_auth_json(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    let dir = opencode_dir(&fixture);
    drop(opencode2_db(&dir));
    std::fs::write(
        dir.join("auth.json"),
        json!({ "opencode-go": { "type": "api", "key": "stale-key-1" } }).to_string(),
    )
    .unwrap();
    point_at_opencode(cx, Some(&dir), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert!(opencode(&view).is_none());
    assert_eq!(endpoint.hits(), 0);
}

#[gpui::test]
async fn opencode2_without_a_credential_table_is_signed_out(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    let dir = opencode_dir(&fixture);
    let db = rusqlite::Connection::open(dir.join("opencode.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE migration (id TEXT PRIMARY KEY);
         INSERT INTO migration (id) VALUES ('20260805200742_import_legacy_credentials');",
    )
    .unwrap();
    drop(db);
    point_at_opencode(cx, Some(&dir), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert!(opencode(&view).is_none());
    assert_eq!(endpoint.hits(), 0);
}

#[gpui::test]
async fn opencode1_account_shows_its_email_plan_and_windows(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    let dir = opencode_dir(&fixture);
    let db = opencode1_db(
        &dir,
        "legacy@example.test",
        "https://opencode.ai/console",
        "legacy-token-1",
        Some(far_future() * 1000),
        Some("legacy-org-1"),
    );
    drop(db);
    point_at_opencode(cx, Some(&dir), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    let account = opencode(&view).expect("opencode account");
    assert_eq!(account.status, UsageStatus::Ok);
    assert_eq!(account.email.as_deref(), Some("legacy@example.test"));
    assert_eq!(account.plan.as_deref(), Some("Go"));
    assert_eq!(account.windows.len(), 3);
    let head = endpoint.last_head().to_ascii_lowercase();
    assert!(head.starts_with("get /inference/go/v1/usage "), "{head}");
    assert!(
        head.contains("authorization: bearer legacy-token-1"),
        "{head}"
    );
    assert!(head.contains("x-opencode-org-id: legacy-org-1"), "{head}");
    let json = serde_json::to_string(&view).unwrap();
    assert!(!json.contains("legacy-token-1"));
    assert!(!json.contains("legacy-org-1"));
}

#[gpui::test]
async fn opencode1_signed_out_after_expiry_sends_no_request(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    let dir = opencode_dir(&fixture);
    let db = opencode1_db(
        &dir,
        "legacy@example.test",
        "https://opencode.ai/console",
        "legacy-token-1",
        Some(past() * 1000),
        Some("legacy-org-1"),
    );
    drop(db);
    point_at_opencode(cx, Some(&dir), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert_eq!(opencode(&view).unwrap().status, UsageStatus::Expired);
    assert_eq!(endpoint.hits(), 0);
}

#[gpui::test]
async fn opencode2_oauth_expiry_is_milliseconds(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    let dir = opencode_dir(&fixture);
    let db = opencode2_db(&dir);
    insert_credential(
        &db,
        "c1",
        "opencode-go",
        &oauth_value(
            "oauth-token-1",
            "org-1",
            None,
            "https://opencode.ai/console",
            past() * 1000,
        ),
        1,
        10,
    );
    drop(db);
    point_at_opencode(cx, Some(&dir), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert_eq!(opencode(&view).unwrap().status, UsageStatus::Expired);
    assert_eq!(endpoint.hits(), 0);
}

#[gpui::test]
async fn auth_json_is_the_fallback_and_opencode_go_wins(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    let dir = opencode_dir(&fixture);
    std::fs::write(
        dir.join("auth.json"),
        json!({
            "opencode": { "type": "api", "key": "other-key-1" },
            "opencode-go": { "type": "api", "key": "auth-go-key-1" }
        })
        .to_string(),
    )
    .unwrap();
    point_at_opencode(cx, Some(&dir), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    let account = opencode(&view).expect("opencode account");
    assert_eq!(account.status, UsageStatus::Ok);
    assert_eq!(account.plan.as_deref(), Some("Go"));
    let head = endpoint.last_head().to_ascii_lowercase();
    assert!(head.starts_with("get /zen/go/v1/usage "), "{head}");
    assert!(
        head.contains("authorization: bearer auth-go-key-1"),
        "{head}"
    );
    assert!(!head.contains("x-opencode-org-id"), "{head}");
    assert!(
        !serde_json::to_string(&view)
            .unwrap()
            .contains("auth-go-key-1")
    );
}

#[gpui::test]
async fn auth_json_uses_the_opencode_entry_without_opencode_go(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    let dir = opencode_dir(&fixture);
    std::fs::write(
        dir.join("auth.json"),
        json!({ "opencode": { "type": "api", "key": "plain-key-1" } }).to_string(),
    )
    .unwrap();
    point_at_opencode(cx, Some(&dir), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert_eq!(opencode(&view).unwrap().status, UsageStatus::Ok);
    let head = endpoint.last_head().to_ascii_lowercase();
    assert!(head.contains("authorization: bearer plain-key-1"), "{head}");
}

#[gpui::test]
async fn a_non_official_opencode_server_sends_nothing(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    let dir = opencode_dir(&fixture);
    let db = opencode2_db(&dir);
    insert_credential(
        &db,
        "c1",
        "opencode-go",
        &oauth_value(
            "oauth-token-1",
            "org-1",
            None,
            "https://evil.example/console",
            far_future() * 1000,
        ),
        1,
        10,
    );
    drop(db);
    point_at_opencode(cx, Some(&dir), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert!(opencode(&view).is_none());
    assert_eq!(endpoint.hits(), 0);
}

#[gpui::test]
async fn a_non_official_opencode1_account_sends_nothing(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    let dir = opencode_dir(&fixture);
    let db = opencode1_db(
        &dir,
        "legacy@example.test",
        "https://evil.example/console",
        "legacy-token-1",
        Some(far_future() * 1000),
        Some("legacy-org-1"),
    );
    drop(db);
    point_at_opencode(cx, Some(&dir), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert!(opencode(&view).is_none());
    assert_eq!(endpoint.hits(), 0);
}

#[gpui::test]
async fn opencode_no_data_folder_has_no_row(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    point_at_opencode(cx, Some(&fixture.dir.path().join("missing")), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert!(opencode(&view).is_none());
    assert_eq!(endpoint.hits(), 0);
}

#[gpui::test]
async fn opencode_401_is_expired(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    endpoint.answer(401, "{}");
    let dir = opencode_dir(&fixture);
    let db = opencode2_db(&dir);
    insert_credential(&db, "c1", "opencode-go", &key_value("key-token-1"), 1, 10);
    drop(db);
    point_at_opencode(cx, Some(&dir), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert_eq!(opencode(&view).unwrap().status, UsageStatus::Expired);
    assert_eq!(endpoint.hits(), 1);
    assert!(
        !serde_json::to_string(&view)
            .unwrap()
            .contains("key-token-1")
    );
}

#[gpui::test]
async fn opencode_403_is_no_limits(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    endpoint.answer(403, "{}");
    let dir = opencode_dir(&fixture);
    let db = opencode2_db(&dir);
    insert_credential(&db, "c1", "opencode-go", &key_value("key-token-1"), 1, 10);
    drop(db);
    point_at_opencode(cx, Some(&dir), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert_eq!(opencode(&view).unwrap().status, UsageStatus::NoLimits);
    assert_eq!(endpoint.hits(), 1);
}

#[gpui::test]
async fn codex_403_keeps_its_error(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = Endpoint::start();
    endpoint.answer(403, "{}");
    let home = fixture.dir.path().join("codex");
    sign_in(&home, far_future());
    point_at(cx, Some(&home), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert_eq!(error_text(&view), "Codex answered 403.");
}

#[gpui::test]
async fn opencode_busy_answers_back_off(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    endpoint.answer(429, "{}");
    let dir = opencode_dir(&fixture);
    let db = opencode2_db(&dir);
    insert_credential(&db, "c1", "opencode-go", &key_value("key-token-1"), 1, 10);
    drop(db);
    point_at_opencode(cx, Some(&dir), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert!(matches!(
        opencode(&view).unwrap().status,
        UsageStatus::Error { .. }
    ));
    assert_eq!(endpoint.hits(), 1);
    show(cx, UsageOp::Refresh).await;
    assert_eq!(
        endpoint.hits(),
        1,
        "a busy provider waits before asking again"
    );
    advance(cx, Duration::from_secs(61));
    endpoint.answer(503, "{}");
    let view = show(cx, UsageOp::Refresh).await;
    assert!(matches!(
        opencode(&view).unwrap().status,
        UsageStatus::Error { .. }
    ));
    assert_eq!(endpoint.hits(), 2);
    endpoint.answer(200, &opencode_reply());
    advance(cx, Duration::from_secs(301));
    let view = show(cx, UsageOp::Refresh).await;
    assert_eq!(opencode(&view).unwrap().status, UsageStatus::Ok);
    assert_eq!(endpoint.hits(), 3);
}

#[gpui::test]
async fn opencode_unreadable_database_is_an_error(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    let dir = opencode_dir(&fixture);
    std::fs::write(dir.join("opencode.db"), b"not a database").unwrap();
    point_at_opencode(cx, Some(&dir), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert_eq!(
        opencode_error_text(&view),
        "Could not read the OpenCode sign-in."
    );
    assert_eq!(endpoint.hits(), 0);
}

#[gpui::test]
async fn opencode_invalid_auth_file_is_an_error(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    let dir = opencode_dir(&fixture);
    std::fs::write(dir.join("auth.json"), "not json").unwrap();
    point_at_opencode(cx, Some(&dir), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert_eq!(
        opencode_error_text(&view),
        "Could not read the OpenCode sign-in."
    );
    assert_eq!(endpoint.hits(), 0);
}

#[gpui::test]
async fn opencode_other_reply_shape_is_an_error(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    endpoint.answer(200, "{}");
    let dir = opencode_dir(&fixture);
    let db = opencode2_db(&dir);
    insert_credential(&db, "c1", "opencode-go", &key_value("key-token-1"), 1, 10);
    drop(db);
    point_at_opencode(cx, Some(&dir), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert_eq!(
        opencode_error_text(&view),
        "OpenCode sent a reply kagan could not read."
    );
    assert_eq!(endpoint.hits(), 1);
}

#[gpui::test]
async fn opencode_database_bytes_are_unchanged_by_a_read(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let endpoint = opencode_endpoint();
    let dir = opencode_dir(&fixture);
    let db = opencode2_db(&dir);
    insert_credential(&db, "c1", "opencode-go", &key_value("key-token-1"), 1, 10);
    drop(db);
    let path = dir.join("opencode.db");
    let before = std::fs::read(&path).unwrap();
    point_at_opencode(cx, Some(&dir), &endpoint.url);
    set_enabled(cx, true).await;

    let view = show(cx, UsageOp::Refresh).await;
    assert_eq!(opencode(&view).unwrap().status, UsageStatus::Ok);
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

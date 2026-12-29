use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, AsyncApp, Entity};
use kg_domain::{BrowserOp, OpError, OpResult, ThreadId};

use crate::kagan::Kagan;
use crate::kagan::browser::act;
use crate::kagan::browser::agent::session::{ENDED, WAIT, require_page, touch};
use crate::kagan::browser::snapshot::{parse_console, parse_eval, parse_info};
use crate::web_page::WebPage;

const WAIT_MAX_MS: u64 = 30_000;
const WAIT_POLL: Duration = Duration::from_millis(100);

struct Wait<'a> {
    text: Option<&'a str>,
    selector: Option<&'a str>,
    timeout_ms: u64,
}

pub(super) async fn run(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    op: BrowserOp,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    match op {
        BrowserOp::Wait {
            text,
            selector,
            timeout_ms,
            tab,
            thread_id,
        } => {
            let condition = Wait {
                text: text.as_deref(),
                selector: selector.as_deref(),
                timeout_ms,
            };
            wait(kagan, handle, &thread_id, tab, condition, cx).await
        }
        BrowserOp::Console {
            clear,
            tab,
            thread_id,
        } => console(kagan, handle, &thread_id, tab, clear, cx).await,
        BrowserOp::Eval { js, tab, thread_id } => {
            eval(kagan, handle, &thread_id, tab, &js, cx).await
        }
        _ => Err(OpError::Invalid(
            "this browser verb does not inspect the page".into(),
        )),
    }
}

pub(super) fn bounded_timeout(timeout_ms: u64) -> Duration {
    Duration::from_millis(timeout_ms.min(WAIT_MAX_MS))
}

async fn wait(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    tab: Option<u32>,
    condition: Wait<'_>,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    let original = require_page(kagan, handle, thread_id, tab, cx)?.entity_id();
    let script = act::wait_check(condition.text, condition.selector);
    let timeout = bounded_timeout(condition.timeout_ms);
    let deadline = Instant::now() + timeout;
    loop {
        let page = match require_page(kagan, handle, thread_id, tab, cx) {
            Ok(page) if page.entity_id() == original => page,
            _ => return Err(OpError::NotFound(ENDED.into())),
        };
        let remaining = deadline.saturating_duration_since(Instant::now());
        let ready = match evaluate(thread_id, &page, &script, handle, remaining.min(WAIT), cx).await
        {
            Ok(raw) => parse_info(&raw).map(|(_, _, ready)| ready),
            Err(error) => Err(error),
        };
        match ready {
            Ok(true) => {
                touch(kagan, handle, thread_id, &page, cx)?;
                return Ok(OpResult::Done);
            }
            Ok(false) | Err(OpError::Failed(_)) => {}
            Err(error) => return Err(error),
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(OpError::Failed(format!(
                "wait timed out after {} ms",
                timeout.as_millis()
            )));
        }
        let pause = WAIT_POLL.min(deadline.saturating_duration_since(now));
        cx.background_executor().timer(pause).await;
    }
}

async fn evaluate(
    thread_id: &ThreadId,
    page: &Entity<WebPage>,
    script: &str,
    handle: AnyWindowHandle,
    wait: Duration,
    cx: &mut AsyncApp,
) -> Result<String, OpError> {
    #[cfg(test)]
    if let Some(reply) = super::tests::run_fake_page_eval(thread_id, script, wait) {
        return reply;
    }
    #[cfg(not(test))]
    let _ = thread_id;
    crate::kagan::browser::evaluate::evaluate(page, script, handle, wait, cx).await
}

async fn console(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    tab: Option<u32>,
    clear: bool,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    let page = require_page(kagan, handle, thread_id, tab, cx)?;
    let script = act::console(clear);
    let raw = evaluate(thread_id, &page, &script, handle, WAIT, cx).await?;
    let entries = parse_console(&raw)?;
    touch(kagan, handle, thread_id, &page, cx)?;
    Ok(OpResult::BrowserConsole(entries))
}

async fn eval(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    tab: Option<u32>,
    js: &str,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    let page = require_page(kagan, handle, thread_id, tab, cx)?;
    let script = act::eval(js);
    let raw = evaluate(thread_id, &page, &script, handle, WAIT, cx).await?;
    let value = parse_eval(&raw)?;
    touch(kagan, handle, thread_id, &page, cx)?;
    Ok(OpResult::BrowserEval(value))
}

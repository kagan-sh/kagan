use crate::HostClient;
use crate::kagan::main_window;
use gpui::{App, Global, Subscription, SystemNotification};
use kg_core::WorkspaceEvent;
use kg_domain::{NotifyLevel, NotifyReason, Op, OpResult, PreferenceOp, ThreadId, ThreadNotify};

#[cfg(all(test, unix))]
thread_local! {
    static NOTICE_DECISIONS: std::cell::RefCell<std::collections::BTreeMap<ThreadId, usize>> =
        const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };
}

#[cfg(all(test, unix))]
pub(crate) fn notice_decisions(id: &ThreadId) -> usize {
    NOTICE_DECISIONS.with(|decisions| decisions.borrow().get(id).copied().unwrap_or(0))
}

pub(super) fn init(cx: &mut App) {
    cx.set_app_identity("kagan.kg", "Kagan");
    cx.on_system_notification_response(|response, cx| {
        let Some(thread) = response.tag.strip_prefix("kagan:thread:") else {
            return;
        };
        let id = ThreadId(thread.into());
        if HostClient::global(cx).thread(&id, cx).is_none() {
            return;
        }
        let opened = HostClient::global(cx).dispatch(Op::Open, cx);
        cx.spawn(async move |cx| {
            if opened.await.is_ok() {
                cx.update(|cx| main_window::open_thread(&id, cx));
            }
        })
        .detach();
    });
}

struct NoticeWatch {
    _watch: Subscription,
}
impl Global for NoticeWatch {}

pub(super) fn watch(cx: &mut App) {
    let watch = HostClient::global(cx).subscribe_workspace_app(cx, |event, cx| match event {
        WorkspaceEvent::Notice(id, reason) => {
            if super::shows(id, cx) {
                return;
            }
            let thread = HostClient::global(cx)
                .thread(id, cx)
                .map(|thread| (thread.title, thread.notify));
            let Some((title, level)) = thread else {
                return;
            };
            let (id, reason) = (id.clone(), *reason);
            cx.spawn(async move |cx| post(id, title, level, reason, cx).await)
                .detach();
        }
        WorkspaceEvent::NotifyTest => {
            cx.show_system_notification(SystemNotification {
                tag: "kagan:test".into(),
                title: "Kagan test".into(),
                body: "Notifications from kagan reach you here.".into(),
                actions: Vec::new(),
            });
        }
        _ => {}
    });
    cx.set_global(NoticeWatch { _watch: watch });
}

pub(super) fn clear(id: &ThreadId, cx: &App) {
    cx.dismiss_system_notification(&tag(id)).detach();
}

fn tag(id: &ThreadId) -> String {
    format!("kagan:thread:{id}")
}

async fn post(
    id: ThreadId,
    title: String,
    level: ThreadNotify,
    reason: NotifyReason,
    cx: &mut gpui::AsyncApp,
) {
    let task = cx.update(|cx| {
        HostClient::global(cx).dispatch(
            Op::Preference(PreferenceOp::Get {
                key: kg_domain::prefs::NOTIFY.into(),
            }),
            cx,
        )
    });
    let global = match task.await {
        Ok(OpResult::Setting(value)) => serde_json::from_value(value).unwrap_or_default(),
        _ => NotifyLevel::default(),
    };
    if level.posts(global, reason) {
        cx.update(|cx| {
            if super::shows(&id, cx) {
                return;
            }
            cx.show_system_notification(SystemNotification {
                tag: tag(&id).into(),
                title: title.into(),
                body: String::new().into(),
                actions: Vec::new(),
            });
        });
    }
    #[cfg(all(test, unix))]
    NOTICE_DECISIONS.with(|decisions| {
        *decisions.borrow_mut().entry(id).or_insert(0) += 1;
    });
}

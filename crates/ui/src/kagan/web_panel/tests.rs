use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::ui_observe::UiObserveExt as _;
use gpui::{
    App, AppContext as _, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Styled as _, Window,
};
use kg_domain::PluginId;
use kg_plugins::PluginHost;
use serde_json::json;

use super::native::ipc::{BusyReplies, PageIpc, PageSignal, PageStop, ipc_channel};
use super::native::save;
use super::page_watch;
use crate::kagan::web_panel::native::pages::{Pages, SlotHeld, SlotMeta, find, next_seen};

#[derive(Clone, Debug)]
pub(crate) struct FakeControl {
    role: String,
    name: String,
    value: Option<String>,
    focused: bool,
    disabled: bool,
    checked: Option<bool>,
}

impl FakeControl {
    pub(crate) fn new(role: &str, name: &str) -> Self {
        Self {
            role: role.to_owned(),
            name: name.to_owned(),
            value: None,
            focused: false,
            disabled: false,
            checked: None,
        }
    }

    pub(crate) fn value(mut self, value: &str) -> Self {
        self.value = Some(value.to_owned());
        self
    }

    pub(crate) fn focused(mut self) -> Self {
        self.focused = true;
        self
    }

    pub(crate) fn disabled(mut self) -> Self {
        self.disabled = true;
        self
    }

    pub(crate) fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }
}

struct FakeState {
    url: String,
    controls: Vec<FakeControl>,
    clicked: Vec<u32>,
    scripts: Vec<String>,
    focused: bool,
    fail_snapshot: bool,
    hold: Option<FakeHold>,
}

pub(super) struct FakeHold {
    pub(super) entered: async_channel::Sender<()>,
    pub(super) release: async_channel::Receiver<()>,
}

type FakeKey = (String, String);
type FakeRef = Rc<RefCell<FakeState>>;

thread_local! {
    static FAKES: RefCell<HashMap<FakeKey, FakeRef>> = RefCell::new(HashMap::new());
    static SIMULATED: RefCell<HashSet<FakeKey>> = RefCell::new(HashSet::new());
}

pub(crate) struct FakePage {
    plugin: String,
    panel: String,
}

impl FakePage {
    pub(crate) fn clicked(&self) -> Vec<u32> {
        fake_state(&self.plugin, &self.panel).map_or_default(|state| state.borrow().clicked.clone())
    }

    pub(crate) fn scripts(&self) -> Vec<String> {
        fake_state(&self.plugin, &self.panel).map_or_default(|state| state.borrow().scripts.clone())
    }

    pub(crate) fn focused(&self) -> bool {
        fake_state(&self.plugin, &self.panel).is_some_and(|state| state.borrow().focused)
    }

    pub(crate) fn fail_snapshot(&self) {
        if let Some(state) = fake_state(&self.plugin, &self.panel) {
            state.borrow_mut().fail_snapshot = true;
        }
    }

    pub(crate) fn controls(&self, controls: Vec<FakeControl>) {
        if let Some(state) = fake_state(&self.plugin, &self.panel) {
            state.borrow_mut().controls = controls;
        }
    }

    pub(crate) fn set_url(&self, url: &str) {
        if let Some(state) = fake_state(&self.plugin, &self.panel) {
            state.borrow_mut().url = url.to_owned();
        }
    }

    pub(crate) fn hold(&self) -> (async_channel::Receiver<()>, async_channel::Sender<()>) {
        let (entered, entered_rx) = async_channel::bounded(1);
        let (release_tx, release) = async_channel::bounded(1);
        if let Some(state) = fake_state(&self.plugin, &self.panel) {
            state.borrow_mut().hold = Some(FakeHold { entered, release });
        }
        (entered_rx, release_tx)
    }

    pub(crate) fn press(&self, key: &str, window: &mut Window, cx: &mut App) -> bool {
        if fake_state(&self.plugin, &self.panel).is_none() {
            return false;
        }
        let keystroke = crate::keys::parse_key(key).expect("a test key");
        crate::kagan::page_host_key(keystroke, window, cx)
    }

    pub(crate) fn escape(&self, prevented: bool, cx: &App) -> bool {
        if prevented {
            return false;
        }
        send_to_page(
            &PluginId(self.plugin.clone()),
            &self.panel,
            PageIpc::Body(r#"["escape"]"#.into()),
            cx,
        )
    }

    pub(crate) fn tab(&self, forward: bool, cx: &App) -> bool {
        let body = if forward {
            r#"["tab","next"]"#
        } else {
            r#"["tab","prev"]"#
        };
        send_to_page(
            &PluginId(self.plugin.clone()),
            &self.panel,
            PageIpc::Body(body.into()),
            cx,
        )
    }

    pub(crate) fn accept(&self, body: &str, cx: &App) -> bool {
        let Some((sender, replies)) = cx.try_global::<Pages>().and_then(|pages| {
            pages
                .pages
                .iter()
                .find(|page| page.meta.plugin.0 == self.plugin && page.meta.panel == self.panel)
                .map(|page| (page.meta.ipc.clone(), page.meta.replies.clone()))
        }) else {
            return false;
        };
        let Ok(uri) = crate::web::page_url(&self.plugin, "ui/index.html") else {
            return false;
        };
        super::native::ipc::accept_ipc(&self.plugin, &sender, &uri, body, |script| {
            super::native::ipc::defer_busy(&replies, script);
        });
        true
    }
}

fn fake_state(plugin: &str, panel: &str) -> Option<Rc<RefCell<FakeState>>> {
    FAKES.with(|fakes| {
        fakes
            .borrow()
            .get(&(plugin.to_owned(), panel.to_owned()))
            .cloned()
    })
}

pub(super) fn simulated(plugin: &PluginId, panel: &str) -> bool {
    SIMULATED.with(|simulated| {
        simulated
            .borrow()
            .contains(&(plugin.0.clone(), panel.to_owned()))
    })
}

pub(crate) fn fake_page(plugin: &str, panel: &str) -> FakePage {
    FAKES.with(|fakes| {
        fakes.borrow_mut().insert(
            (plugin.to_owned(), panel.to_owned()),
            Rc::new(RefCell::new(FakeState {
                url: format!("kagan-plugin://{plugin}/{panel}.html"),
                controls: Vec::new(),
                clicked: Vec::new(),
                scripts: Vec::new(),
                focused: false,
                fail_snapshot: false,
                hold: None,
            })),
        );
    });
    FakePage {
        plugin: plugin.to_owned(),
        panel: panel.to_owned(),
    }
}

pub(super) fn fake_known(plugin: &PluginId, panel: &str) -> bool {
    fake_state(&plugin.0, panel).is_some()
}

pub(super) fn record_script(plugin: &PluginId, panel: &str, script: &str) {
    if let Some(state) = fake_state(&plugin.0, panel) {
        state.borrow_mut().scripts.push(script.to_owned());
    }
}

pub(super) fn record_focus(plugin: &PluginId, panel: &str) {
    if let Some(state) = fake_state(&plugin.0, panel) {
        state.borrow_mut().focused = true;
    }
}

pub(super) fn record_blur(plugin: &PluginId, panel: &str) {
    if let Some(state) = fake_state(&plugin.0, panel) {
        state.borrow_mut().focused = false;
    }
}

pub(super) fn fake_url(plugin: &PluginId, panel: &str) -> String {
    fake_state(&plugin.0, panel).map_or_default(|state| state.borrow().url.clone())
}

pub(super) fn take_hold(plugin: &PluginId, panel: &str) -> Option<FakeHold> {
    fake_state(&plugin.0, panel).and_then(|state| state.borrow_mut().hold.take())
}

fn script_ref(script: &str) -> Option<u32> {
    let marker = "const ref = ";
    let start = script.find(marker)? + marker.len();
    let end = script[start..].find(';')? + start;
    script[start..end].trim().parse().ok()
}

fn ok(url: &str) -> String {
    json!({"ok": true, "url": url, "title": ""}).to_string()
}

pub(super) fn fake_reply(plugin: &PluginId, panel: &str, script: &str) -> String {
    let Some(state) = fake_state(&plugin.0, panel) else {
        return String::new();
    };
    let mut state = state.borrow_mut();
    state.scripts.push(script.to_owned());
    let url = state.url.clone();
    if script.contains("refs.push(element)") {
        if state.fail_snapshot {
            return json!({
                "ok": false,
                "code": "failed",
                "message": "the page did not answer",
            })
            .to_string();
        }
        let controls: Vec<_> = state
            .controls
            .iter()
            .enumerate()
            .map(|(index, control)| {
                json!({
                    "ref": index + 1,
                    "role": control.role,
                    "name": control.name,
                    "value": control.value,
                    "secret": false,
                    "focused": control.focused,
                    "disabled": control.disabled,
                    "checked": control.checked,
                })
            })
            .collect();
        return json!({
            "ok": true,
            "url": url,
            "title": "",
            "controls": controls,
            "text": "",
            "truncated": false,
        })
        .to_string();
    }
    if let Some(ref_id) = script_ref(script)
        && script.contains("pointerdown")
    {
        let index = ref_id as usize;
        if index == 0 || index > state.controls.len() {
            return json!({
                "ok": false,
                "code": "not-found",
                "message": format!("ref {ref_id} is not on the page; take a fresh snapshot"),
            })
            .to_string();
        }
        state.clicked.push(ref_id);
    }
    ok(&url)
}

fn send_to_page(plugin: &PluginId, panel: &str, message: PageIpc, cx: &App) -> bool {
    let Some(page) = cx.try_global::<Pages>().and_then(|pages| {
        pages
            .pages
            .iter()
            .find(|page| page.meta.plugin == *plugin && page.meta.panel == panel)
    }) else {
        return false;
    };
    page.meta.ipc.try_send(message).is_ok()
}

// Puts a raw IPC body on the page channel. The drain, not this helper, checks the generation.
#[cfg(target_os = "macos")]
pub(crate) fn inject(plugin: &PluginId, panel: &str, raw: &str, cx: &App) -> bool {
    send_to_page(
        plugin,
        panel,
        PageIpc::Body(format!("[\"post\",{raw}]")),
        cx,
    )
}

pub(crate) fn page_failed(plugin: &PluginId, panel: &str, cx: &App) -> bool {
    send_to_page(plugin, panel, PageIpc::Stop(PageStop::Stopped), cx)
}

pub(crate) fn page_load_failed(plugin: &PluginId, panel: &str, cx: &App) -> bool {
    send_to_page(plugin, panel, PageIpc::Stop(PageStop::LoadFailed), cx)
}

pub(crate) fn serve_page(plugin: &PluginId, panel: &str, cx: &mut App) -> bool {
    let Some((file, theme, sender, signals)) = cx.try_global::<Pages>().and_then(|pages| {
        pages
            .pages
            .iter()
            .find(|page| page.meta.plugin == *plugin && page.meta.panel == panel)
            .map(|page| {
                (
                    page.meta.file.clone(),
                    page.meta.theme.clone(),
                    page.meta.ipc.clone(),
                    page.meta.signals.clone(),
                )
            })
    }) else {
        return false;
    };
    let Some(host) = PluginHost::try_global(cx) else {
        return false;
    };
    let Some(root) = host.read(cx).plugin_root(plugin) else {
        return false;
    };
    let grants = host.read(cx).fetch_hosts(plugin);
    let Ok(url) = crate::web::page_url(&plugin.0, &file) else {
        return false;
    };
    let protocol = super::native::ipc::PageProtocol {
        root,
        plugin: plugin.0.clone(),
        grants,
        theme,
        url: url.clone(),
        sender,
        signals,
    };
    let _ = protocol.respond("GET", &url);
    true
}

// Queues a page job with the open page's lifetime token, as the IPC drain does after its checks.
#[cfg(target_os = "macos")]
pub(crate) fn queue_page(plugin: &PluginId, panel: &str, raw: &str, cx: &mut App) -> bool {
    let Some((alive, plugin, panel)) = cx.try_global::<Pages>().and_then(|pages| {
        pages
            .pages
            .iter()
            .find(|page| page.meta.plugin == *plugin && page.meta.panel == panel)
            .map(|page| {
                (
                    std::sync::Arc::downgrade(&page.meta.life),
                    page.meta.plugin.clone(),
                    page.meta.panel.clone(),
                )
            })
    }) else {
        return false;
    };
    PluginHost::global(cx)
        .update(cx, |host, cx| {
            host.deliver_page(&plugin, &panel, raw, alive, cx)
        })
        .is_ok()
}

#[cfg(target_os = "macos")]
pub(crate) fn mark_stale(slot: &str, cx: &mut App) -> bool {
    let Some(index) = find(cx, slot) else {
        return false;
    };
    cx.default_global::<Pages>().pages[index].meta.generation = u64::MAX;
    true
}

pub(crate) fn page_held(slot: &str, cx: &App) -> bool {
    find(cx, slot).is_some()
}

pub(crate) fn testing_page(
    plugin: &PluginId,
    panel: &str,
    file: &str,
    slot: &str,
    shown: bool,
    cx: &mut App,
) {
    testing_page_retried(plugin, panel, file, slot, shown, true, cx);
}

pub(crate) fn testing_page_retried(
    plugin: &PluginId,
    panel: &str,
    file: &str,
    slot: &str,
    shown: bool,
    retried: bool,
    cx: &mut App,
) {
    super::forget(slot, cx);
    SIMULATED.with(|simulated| {
        simulated
            .borrow_mut()
            .insert((plugin.0.clone(), panel.to_owned()));
    });
    let generation = PluginHost::try_global(cx)
        .and_then(|host| host.read(cx).generation(plugin))
        .unwrap_or(1);
    let life = std::sync::Arc::new(());
    let alive = std::sync::Arc::downgrade(&life);
    let signals = PageSignal::default();
    let (sender, receiver) = ipc_channel();
    let ipc = sender.clone();
    let drain = page_watch::watch(
        receiver,
        signals.clone(),
        plugin.clone(),
        panel.to_owned(),
        generation,
        alive,
        cx,
    );
    save(
        cx,
        SlotHeld {
            key: slot.to_owned(),
            state: crate::web_page::WebSurfaceState::simulated(retried),
            meta: SlotMeta {
                plugin: plugin.clone(),
                panel: panel.to_owned(),
                file: file.to_owned(),
                generation,
                seen: next_seen(),
                theme: crate::web::ThemeCss::new(String::new()),
                _drain: drain,
                focus: None,
                ipc,
                replies: BusyReplies::default(),
                signals,
                life,
                shown: Some(shown),
                keyboard_focused: std::cell::Cell::new(false),
            },
        },
    );
}

pub(crate) struct TestPage {
    pub slot: String,
    pub view: bool,
    pub live: bool,
    pub shown: Option<bool>,
    pub file: String,
    pub note: Option<String>,
    pub retried: bool,
}

pub(crate) fn testing_pages(cx: &App) -> Vec<TestPage> {
    let Some(pages) = cx.try_global::<Pages>() else {
        return Vec::new();
    };
    pages
        .pages
        .iter()
        .map(|page| TestPage {
            slot: page.key.clone(),
            view: page.state.view().is_some(),
            live: page.state.is_live(),
            shown: page.meta.shown,
            file: page.meta.file.clone(),
            note: page.state.note().map(str::to_owned),
            retried: page.state.retried(),
        })
        .collect()
}

pub(crate) fn testing_set_seen(slot: &str, seen: u64, cx: &mut App) -> bool {
    let Some(index) = find(cx, slot) else {
        return false;
    };
    cx.default_global::<Pages>().pages[index].meta.seen = seen;
    true
}

struct Panel {
    note: Option<&'static str>,
    page: bool,
}

impl gpui::Render for Panel {
    fn render(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        let page = self.page.then(|| {
            gpui::div()
                .id(gpui::ElementId::Name("panel-page".into()))
                .size_full()
                .ui_observe_as(crate::ui_registry::Facts::button("panel-page"))
                .into_any_element()
        });
        gpui::div()
            .size(gpui::px(400.))
            .child(super::native::panel_body("panel", self.note, page, cx))
    }
}

fn drawn(
    cx: &mut gpui::TestAppContext,
    note: Option<&'static str>,
    page: bool,
) -> (tempfile::TempDir, gpui::VisualTestContext) {
    let data = crate::tests::kagan::theme_only(cx);
    let handle = cx.open_window(gpui::size(gpui::px(400.), gpui::px(300.)), |window, cx| {
        let view = cx.new(|_| Panel { note, page });
        kg_kit::component::Root::new(view, window, cx)
    });
    (
        data,
        gpui::VisualTestContext::from_window(handle.into(), cx),
    )
}

fn placed(window: &gpui::Window, name: &str) -> Option<(f32, f32)> {
    crate::ui_registry::find(window, &gpui::ElementId::Name(name.to_owned().into())).map(
        |element| {
            let bounds = element.bounds;
            (f32::from(bounds.origin.y), f32::from(bounds.size.height))
        },
    )
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn a_surface_verb_finds_the_panel_it_names(cx: &mut gpui::TestAppContext) {
    use kg_domain::{OpError, PluginId};

    let (_kagan, _window, _data) = crate::tests::kagan::open(cx);
    let plugin = PluginId("dev.example.board".into());
    let page = |plugin: &PluginId, panel: &str, cx: &mut gpui::TestAppContext| {
        let plugin = plugin.clone();
        let panel = panel.to_owned();
        cx.read(move |cx| super::native::page(&plugin, &panel, cx))
    };

    assert_eq!(
        page(&plugin, "board", cx),
        Err(OpError::NotFound(
            "the web panel is not open; open it with kg surface open".into()
        ))
    );
    cx.update(|cx| {
        super::testing_page(&plugin, "board", "ui/index.html", "surface-board", true, cx);
    });
    assert_eq!(
        page(&plugin, "board", cx),
        Err(OpError::Failed("the web panel has no page".into()))
    );
    assert!(matches!(
        page(&plugin, "stage", cx),
        Err(OpError::NotFound(_))
    ));
}

#[gpui::test]
fn a_warning_alone_fills_the_panel(cx: &mut gpui::TestAppContext) {
    let (_themes, mut visual) = drawn(cx, Some("Saving page data needs macOS 14 or later."), false);
    visual.update(|window, cx| {
        window.draw(cx).clear(cx);
        let (top, _) = placed(window, "web-panel-panel-note").expect("the warning is drawn");
        assert!(
            top > 100.,
            "the warning is centred in the panel, its top was {top}"
        );
    });
}

#[gpui::test]
fn a_warning_over_a_page_leaves_the_page_its_room(cx: &mut gpui::TestAppContext) {
    let (_themes, mut visual) = drawn(cx, Some("Saving page data needs macOS 14 or later."), true);
    visual.update(|window, cx| {
        window.draw(cx).clear(cx);
        let (_, note) = placed(window, "web-panel-panel-note").expect("the warning is drawn");
        let (_, page) = placed(window, "panel-page").expect("the page is drawn");
        assert!(note < 100., "the warning keeps its own height, was {note}");
        assert!(
            page > 200.,
            "the page keeps the rest of the panel, was {page}"
        );
    });
}

#[test]
fn a_page_keeps_sixty_four_requests_in_flight() {
    let requests = std::rc::Rc::new(std::cell::Cell::new(0));
    for _ in 0..crate::web::MAX_PAGE_REQUESTS {
        assert!(page_watch::try_begin(&requests));
    }
    assert!(!page_watch::try_begin(&requests));
    page_watch::finish(&requests);
    assert!(page_watch::try_begin(&requests));
    assert!(!page_watch::try_begin(&requests));
}

#[gpui::test]
fn an_empty_panel_pool_does_not_create_a_global_for_make_room(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        super::native::make_room(gpui::WindowId::from(1), cx);
        assert!(
            !cx.has_global::<Pages>(),
            "make_room created the pages global with no page ever shown"
        );
    });
}

#[test]
fn the_page_ipc_queue_holds_the_in_flight_cap_and_headroom() {
    assert_eq!(
        crate::web::PAGE_IPC_QUEUE,
        crate::web::MAX_PAGE_REQUESTS + crate::web::PAGE_IPC_HEADROOM
    );
    let (sender, receiver) = ipc_channel();
    let own = "kagan-plugin://dev.example.page/index.html";
    for _ in 0..crate::web::PAGE_IPC_QUEUE {
        super::native::ipc::accept_ipc(
            "dev.example.page",
            &sender,
            own,
            r#"["post",{"n":1}]"#,
            |_| panic!("a post inside the queue was refused"),
        );
    }
    let expected = crate::web::page_reply("7", &Err("busy".into())).unwrap();
    let mut busy = Vec::new();
    super::native::ipc::accept_ipc(
        "dev.example.page",
        &sender,
        own,
        r#"["request","7",{"ask":true}]"#,
        |script| busy.push(script),
    );
    assert_eq!(
        busy,
        vec![expected],
        "an overflowing request was not answered busy"
    );
    let mut count = 0;
    while receiver.try_recv().is_ok() {
        count += 1;
    }
    assert_eq!(count, crate::web::PAGE_IPC_QUEUE);
}

#[test]
fn a_foreign_page_message_is_not_enqueued() {
    let (sender, receiver) = async_channel::bounded::<PageIpc>(4);
    super::native::ipc::accept_ipc(
        "dev.example.page",
        &sender,
        "https://example.com/other",
        r#"["post",{"n":1}]"#,
        |_| panic!("a foreign page got a reply"),
    );
    assert!(
        receiver.try_recv().is_err(),
        "a foreign page message was queued"
    );
    super::native::ipc::accept_ipc(
        "dev.example.page",
        &sender,
        "kagan-plugin://dev.example.page/index.html",
        r#"["post",{"n":1}]"#,
        |_| panic!("an own page got a busy reply"),
    );
    assert!(matches!(receiver.try_recv(), Ok(PageIpc::Body(_))));
}

#[gpui::test]
fn host_messages_are_dropped_on_a_foreign_page_origin(cx: &mut gpui::TestAppContext) {
    let plugin = PluginId("dev.example.page".into());
    let page = fake_page("dev.example.page", "board");
    cx.update(|cx| {
        testing_page(&plugin, "board", "ui/index.html", "surface-board", true, cx);
        assert_eq!(
            super::native::deliver(&plugin, "board", r#"{"a":1}"#, cx),
            Ok(())
        );
        assert_eq!(page.scripts().len(), 1);
        page.set_url("https://example.com/other");
        assert_eq!(
            super::native::deliver(&plugin, "board", r#"{"a":2}"#, cx),
            Ok(())
        );
        let reply = Ok(json!({"thread": "t"}));
        assert_eq!(
            crate::kagan::web_panel::native::pages::reply(&plugin, "board", "7", &reply, cx),
            Ok(())
        );
        assert_eq!(
            page.scripts().len(),
            1,
            "a host message reached a page that is not the plugin's own"
        );
    });
}

#[test]
fn page_stop_notes_are_plain_and_logs_keep_the_detail() {
    let stopped = PageStop::Stopped.note();
    assert!(stopped.contains("Close and reopen"), "{stopped}");
    assert!(stopped.contains("Plugins list"), "{stopped}");
    assert!(!stopped.contains("the page stopped"), "{stopped}");
    let served = PageStop::Serve(404).note();
    assert!(served.contains("Reload the plugin in Settings"), "{served}");
    assert!(!served.contains("404"), "{served}");
    let load_failed = PageStop::LoadFailed.note();
    assert!(load_failed.contains("could not load"), "{load_failed}");
    assert!(load_failed.contains("Close and reopen"), "{load_failed}");
    assert!(load_failed.contains("reload the plugin"), "{load_failed}");
    assert_eq!(PageStop::Stopped.log(), "the page stopped");
    assert_eq!(PageStop::LoadFailed.log(), "the page could not load");
    assert_eq!(
        PageStop::Serve(404).log(),
        "the page could not be served (404)"
    );
    assert_eq!(
        PageStop::from_code(PageStop::LoadFailed.code()),
        Some(PageStop::LoadFailed)
    );
    assert_eq!(
        PageStop::from_code(PageStop::Serve(503).code()),
        Some(PageStop::Serve(503))
    );
}

#[gpui::test]
fn dropping_a_stale_page_removes_it_from_the_pool(cx: &mut gpui::TestAppContext) {
    let plugin = PluginId("dev.example.stale".into());
    cx.update(|cx| {
        testing_page(&plugin, "board", "ui/index.html", "stale-board", true, cx);
        assert!(mark_stale("stale-board", cx));
        page_watch::drop_stale(cx);
        assert!(find(cx, "stale-board").is_none());
    });
}

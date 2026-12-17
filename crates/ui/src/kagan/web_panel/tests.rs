use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::ui_observe::UiObserveExt as _;
use gpui::{
    App, AppContext as _, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Styled as _, Window,
};
use kg_domain::PluginId;
use kg_plugins::PluginHost;
use serde_json::json;

use super::native::{Pages, SlotHeld, SlotMeta, find, next_seen, save};
use super::page_watch;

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
        let keystroke = kg_core::parse_key(key).expect("a test key");
        crate::kagan::page_host_key(keystroke, window, cx)
    }

    pub(crate) fn escape(&self, prevented: bool, cx: &App) -> bool {
        if prevented {
            return false;
        }
        send_to_page(
            &PluginId(self.plugin.clone()),
            &self.panel,
            Ok(r#"["escape"]"#.into()),
            cx,
        )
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

pub(crate) fn fake_page(plugin: &str, panel: &str) -> FakePage {
    FAKES.with(|fakes| {
        fakes.borrow_mut().insert(
            (plugin.to_owned(), panel.to_owned()),
            Rc::new(RefCell::new(FakeState {
                url: format!("kagan-plugin://{plugin}/{panel}.html"),
                controls: Vec::new(),
                clicked: Vec::new(),
                scripts: Vec::new(),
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

fn send_to_page(plugin: &PluginId, panel: &str, message: Result<String, String>, cx: &App) -> bool {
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
    send_to_page(plugin, panel, Ok(format!("[\"post\",{raw}]")), cx)
}

pub(crate) fn page_failed(plugin: &PluginId, panel: &str, cx: &App) -> bool {
    send_to_page(plugin, panel, Err("the page stopped".into()), cx)
}

pub(crate) fn serve_page(plugin: &PluginId, panel: &str, cx: &mut App) -> bool {
    let Some((file, theme, sender)) = cx.try_global::<Pages>().and_then(|pages| {
        pages
            .pages
            .iter()
            .find(|page| page.meta.plugin == *plugin && page.meta.panel == panel)
            .map(|page| {
                (
                    page.meta.file.clone(),
                    page.meta.theme.clone(),
                    page.meta.ipc.clone(),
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
    let protocol = super::native::PageProtocol {
        root,
        plugin: plugin.0.clone(),
        grants,
        theme,
        url: url.clone(),
        sender,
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
    super::forget(slot, cx);
    let generation = PluginHost::try_global(cx)
        .and_then(|host| host.read(cx).generation(plugin))
        .unwrap_or(1);
    let life = std::sync::Arc::new(());
    let alive = std::sync::Arc::downgrade(&life);
    let (sender, receiver) = async_channel::bounded::<Result<String, String>>(32);
    let ipc = sender.clone();
    let drain = page_watch::watch(
        receiver,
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
            view: None,
            note: None,
            meta: SlotMeta {
                plugin: plugin.clone(),
                panel: panel.to_owned(),
                file: file.to_owned(),
                generation,
                seen: next_seen(),
                theme: crate::web::ThemeCss::new(String::new()),
                _drain: drain,
                ipc,
                life,
                shown: Some(shown),
                live: true,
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
            view: page.view.is_some(),
            live: page.meta.live,
            shown: page.meta.shown,
            file: page.meta.file.clone(),
            note: page.note.clone(),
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
    let data = tempfile::tempdir().unwrap();
    let opened = cx.update(|cx| {
        kg_core::Workspace::open(
            data.path().into(),
            std::env::current_exe().unwrap(),
            None,
            cx,
        )
    });
    cx.foreground_executor().block_test(opened).unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init_in(data.path().join("themes"), cx);
    });
    let handle = cx.open_window(gpui::size(gpui::px(400.), gpui::px(300.)), |window, cx| {
        let view = cx.new(|_| Panel { note, page });
        gpui_kit::component::Root::new(view, window, cx)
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

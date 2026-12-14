// The page is kept on a global, not in element state. Element state is dropped when the panel
// leaves the tree, and that would reload the page. A native view also keeps its last place, so a
// panel that is off screen hides the page instead of leaving it where it was.

use std::sync::Arc;

use crate::ui_observe::UiObserveExt as _;
use gpui_kit::{
    AnyElement, App, ElementId, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Refineable as _, Styled as _, WeakEntity, Window, div,
};
use gpui_shell::{
    ArgumentDescriptor, ArgumentSchema, ComponentArgument, ComponentDescriptor,
    ComponentMaterializer, ComponentPayload, ComponentRegistry, ConstructorDescriptor,
    MaterializeRequest, MethodDescriptor, RegistryError, ScriptView, anyhow,
};

use super::component_error::ComponentError;

pub(crate) const REFUSED_SCHEME: &str = "WebView only opens an http or https page.";
pub(crate) const REFUSED_HOST: &str =
    "WebView only opens 127.0.0.1, localhost, or a host this plugin may fetch.";

// The script's root fills its panel, so the panel can sit edge to edge: a web page, or a chat
// that needs the whole frame for its transcript and box.
pub(crate) fn fills_panel(view: &Entity<ScriptView>, cx: &App) -> bool {
    view.read(cx).snapshot().is_some_and(|snapshot| {
        matches!(
            snapshot.root_component_name(),
            Some("WebView" | "ThreadChat")
        )
    })
}

pub(super) fn allowed(url: &str, grants: &[kg_plugins::ViewGrant]) -> Result<(), &'static str> {
    let parsed = url::Url::parse(url).map_err(|_| REFUSED_SCHEME)?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(REFUSED_SCHEME);
    }
    let Some(host) = parsed.host_str() else {
        return Err(REFUSED_SCHEME);
    };
    let port = parsed.port_or_known_default().ok_or(REFUSED_HOST)?;
    if grants.iter().any(|grant| {
        grant.scheme.as_str() == parsed.scheme()
            && grant.host.eq_ignore_ascii_case(host)
            && grant.port == port
    }) {
        Ok(())
    } else {
        Err(REFUSED_HOST)
    }
}

pub(super) fn register(registry: &mut ComponentRegistry) -> Result<(), RegistryError> {
    registry
        .register(
            ComponentDescriptor::new("WebView", Arc::new(WebView))
                .with_constructors(vec![ConstructorDescriptor::new(
                    "WebView",
                    vec![super::string("id")],
                    |arguments| {
                        let [ComponentArgument::String(id)] = arguments else {
                            return Err("new WebView(id) expects one string".into());
                        };
                        super::nonempty(id)?;
                        Ok(ComponentPayload::new(id.clone()))
                    },
                )])
                .with_methods(vec![
                    MethodDescriptor::new(
                        "url",
                        vec![ArgumentDescriptor::new("url", ArgumentSchema::String)],
                        |arguments| match arguments {
                            [ComponentArgument::String(url)] => {
                                let url = url.clone();
                                let set: Set = Arc::new(move |props: &mut Props| {
                                    props.url = Some(url.clone());
                                });
                                Ok(ComponentPayload::new(set))
                            }
                            _ => Err("WebView.url expects one string".into()),
                        },
                    )
                    .with_documentation(
                        "Loads this http or https URL. The host must be 127.0.0.1, localhost, or a host in this plugin's powers.fetch.",
                    ),
                    MethodDescriptor::new(
                        "store",
                        vec![ArgumentDescriptor::new("keep", ArgumentSchema::Boolean)],
                        |arguments| match arguments {
                            [ComponentArgument::Boolean(keep)] => {
                                let keep = *keep;
                                let set: Set = Arc::new(move |props: &mut Props| {
                                    props.store = keep;
                                });
                                Ok(ComponentPayload::new(set))
                            }
                            _ => Err("WebView.store expects one boolean".into()),
                        },
                    )
                    .with_documentation(
                        "When true, keeps cookies and storage under this plugin's data folder across opens. Default false: private, gone when the page closes.",
                    ),
                ])
                .with_documentation(
                    "One page filling its parent. new WebView(id) takes the element id. url(url) loads an http or https address on 127.0.0.1, localhost, or a host in this plugin's powers.fetch. store(true) keeps cookies and storage under the plugin data folder. Any other address is refused, and so is a navigation that leaves those hosts.",
                ),
        )
        .map(|_| ())
}

type Set = Arc<dyn Fn(&mut Props) + Send + Sync>;
type Kept = Result<(Option<[u8; 16]>, Option<String>), String>;

struct Props {
    url: Option<String>,
    store: bool,
}

struct WebView;

impl ComponentMaterializer for WebView {
    fn materialize(&self, mut request: MaterializeRequest<'_>) -> anyhow::Result<AnyElement> {
        let id = request
            .payload()
            .downcast_ref::<String>()
            .ok_or_else(|| ComponentError::new("WebView received an incompatible id"))?
            .clone();
        let mut props = Props {
            url: None,
            store: false,
        };
        for method in request.methods() {
            if let Some(set) = method.payload().downcast_ref::<Set>() {
                set(&mut props);
            }
        }
        let url = props.url.unwrap_or_default();
        let store = props.store;
        let style = request.take_style();
        let children = request.take_children()?;
        if !children.is_empty() {
            anyhow::bail!("WebView takes no children");
        }
        request.with_window_app(move |window, cx| {
            let shown = place(&id, &url, store, window, cx);
            let mut element = frame(&id, &shown, cx);
            element.style().refine(&style);
            Ok(element.into_any_element())
        })
    }
}

struct Shown {
    note: Option<String>,
    page: Option<Entity<crate::web_page::WebPage>>,
}

fn frame(
    id: &str,
    shown: &Shown,
    cx: &App,
) -> impl gpui_kit::Styled + gpui_kit::ParentElement + gpui_kit::IntoElement {
    let fill = shown.page.is_none();
    let note = shown.note.as_deref().map(|note| {
        crate::web_page::note_banner(
            ElementId::Name(format!("webview-{id}-note").into()),
            note,
            fill,
            cx,
        )
    });
    div()
        .id(ElementId::Name(format!("webview-{id}").into()))
        .ui_container()
        .size_full()
        .min_h_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(crate::web_page::panel_body(
            note,
            shown
                .page
                .clone()
                .map(gpui_kit::IntoElement::into_any_element),
        ))
}

enum Gate {
    Empty,
    Note(&'static str),
    Open,
}

fn gate(url: &str, grants: &[kg_plugins::ViewGrant]) -> Gate {
    if url.is_empty() {
        return Gate::Empty;
    }
    if let Err(reason) = allowed(url, grants) {
        return Gate::Note(reason);
    }
    Gate::Open
}

fn place(id: &str, url: &str, store: bool, window: &mut Window, cx: &mut App) -> Shown {
    let fetched = kg_plugins::PluginHost::try_global(cx)
        .and_then(|host| host.read(cx).view_fetch(window.current_view()));
    let Some((owner, plugin, grants)) = fetched else {
        return loose(id, url, window, cx);
    };
    #[cfg(target_os = "macos")]
    let keep = store.then(|| {
        let host = kg_plugins::PluginHost::global(cx).read(cx);
        if !host.allows_page_store(&plugin) {
            return Ok((None, None));
        }
        if crate::web_page::macos_major() < 14 {
            return Ok((None, Some(crate::web_page::STORE_NEEDS_MACOS.to_owned())));
        }
        let data = host.plugin_data(&plugin);
        kg_plugins::keep_store(&data, id)
            .map(|store| (Some(store), None))
            .map_err(|error| error.to_string())
    });
    #[cfg(not(target_os = "macos"))]
    let keep = {
        let _ = (store, &plugin);
        None
    };
    owned(&owner, id, url, &grants, keep, window, cx)
}

fn loose(id: &str, url: &str, window: &mut Window, cx: &mut App) -> Shown {
    match gate(url, &[]) {
        Gate::Empty => blank(),
        Gate::Note(reason) => noted(reason),
        Gate::Open => {
            let key = ElementId::Name(format!("webview-loose-{id}-{url}").into());
            let state =
                window.use_keyed_state(key, cx, |window, cx| build(url, &[], None, window, cx));
            match state.read(cx) {
                Ok(page) => page_shown(page.clone()),
                Err(message) => Shown {
                    note: Some(message.clone()),
                    page: None,
                },
            }
        }
    }
}

fn owned(
    owner: &WeakEntity<ScriptView>,
    id: &str,
    url: &str,
    grants: &[kg_plugins::ViewGrant],
    keep: Option<Kept>,
    window: &mut Window,
    cx: &mut App,
) -> Shown {
    let index = find(cx, owner.entity_id(), id);
    match gate(url, grants) {
        Gate::Empty => {
            if let Some(index) = index {
                crate::web_page::conceal_global_at::<PageKey, PageMeta>(cx, index);
                let slot = &mut cx.default_global::<Pages>().pages[index];
                slot.view = None;
                slot.meta.page = None;
                write(cx, index, "", None);
            }
            blank()
        }
        Gate::Note(reason) => {
            if let Some(index) = index {
                crate::web_page::conceal_global_at::<PageKey, PageMeta>(cx, index);
                write(cx, index, url, Some(reason.to_owned()));
            }
            noted(reason)
        }
        Gate::Open => match keep {
            Some(Err(message)) => {
                if let Some(index) = index {
                    crate::web_page::conceal_global_at::<PageKey, PageMeta>(cx, index);
                    write(cx, index, url, Some(message.clone()));
                }
                noted(&message)
            }
            other => {
                let (store, note) = other.and_then(Result::ok).unwrap_or((None, None));
                let mut shown = open_owned(
                    Open {
                        owner: owner.clone(),
                        id,
                        url,
                        grants,
                        store,
                        index,
                    },
                    window,
                    cx,
                );
                if let Some(note) = note {
                    shown.note = Some(note.clone());
                    if let Some(index) = find(cx, owner.entity_id(), id) {
                        cx.default_global::<Pages>().pages[index].note = Some(note);
                    }
                }
                shown
            }
        },
    }
}

struct Open<'a> {
    owner: WeakEntity<ScriptView>,
    id: &'a str,
    url: &'a str,
    grants: &'a [kg_plugins::ViewGrant],
    store: Option<[u8; 16]>,
    index: Option<usize>,
}

fn blank() -> Shown {
    Shown {
        note: None,
        page: None,
    }
}

fn noted(reason: &str) -> Shown {
    Shown {
        note: Some(reason.to_owned()),
        page: None,
    }
}

fn page_shown(page: Entity<crate::web_page::WebPage>) -> Shown {
    Shown {
        note: None,
        page: Some(page),
    }
}

fn open_owned(open: Open<'_>, window: &mut Window, cx: &mut App) -> Shown {
    let Open {
        owner,
        id,
        url,
        grants,
        store,
        index,
    } = open;
    if let Some(index) = index {
        let (saved_url, saved_grants, saved_store, note, page) = {
            let slot = &cx.default_global::<Pages>().pages[index];
            (
                slot.meta.url.clone(),
                slot.meta.grants.clone(),
                slot.meta.store,
                slot.note.clone(),
                slot.meta.page.clone(),
            )
        };
        if saved_url == url && saved_grants == grants && saved_store == store {
            if let Some(page) = page {
                let view = page.read(cx).view().clone();
                crate::web_page::reveal_view(&view, cx);
                return page_shown(page);
            }
            if note.is_some() {
                return Shown { note, page: None };
            }
        } else if saved_grants == grants
            && saved_store == store
            && let Some(page) = page.clone()
        {
            page.update(cx, |page, cx| page.load_url(url, cx));
            let view = page.read(cx).view().clone();
            crate::web_page::reveal_view(&view, cx);
            write_page(cx, index, url, page.clone());
            return page_shown(page);
        } else if let Some(page) = page {
            let view = page.read(cx).view().clone();
            crate::web_page::conceal_view(&view, cx);
            let slot = &mut cx.default_global::<Pages>().pages[index];
            slot.view = None;
            slot.meta.page = None;
        }
    }
    match build(url, grants, store, window, cx) {
        Ok(page) => {
            let mut slot = held(owner, id, url, grants, store, Some(page.clone()), None);
            slot.view = Some(page.read(cx).view().clone());
            cx.default_global::<Pages>().save(index, slot);
            page_shown(page)
        }
        Err(message) => {
            let note = Some(message.clone());
            cx.default_global::<Pages>().save(
                index,
                held(owner, id, url, grants, store, None, note.clone()),
            );
            Shown { note, page: None }
        }
    }
}

fn build(
    url: &str,
    grants: &[kg_plugins::ViewGrant],
    store: Option<[u8; 16]>,
    window: &mut Window,
    cx: &mut App,
) -> Result<Entity<crate::web_page::WebPage>, String> {
    let grants = grants.to_vec();
    let url = url.to_owned();
    crate::web_page::open(window, cx, move |builder| {
        crate::web_page::with_store(builder, store)
            .with_url(&url)
            .with_navigation_handler(move |target| allowed(&target, &grants).is_ok())
    })
}

pub(super) struct PageKey {
    pub(super) owner: WeakEntity<ScriptView>,
    pub(super) id: String,
}

impl PartialEq for PageKey {
    fn eq(&self, other: &Self) -> bool {
        self.owner.entity_id() == other.owner.entity_id() && self.id == other.id
    }
}

impl Eq for PageKey {}

pub(super) struct PageMeta {
    pub(super) url: String,
    pub(super) grants: Vec<kg_plugins::ViewGrant>,
    pub(super) store: Option<[u8; 16]>,
    pub(super) page: Option<Entity<crate::web_page::WebPage>>,
}

type Held = crate::web_page::Held<PageKey, PageMeta>;
type Pages = crate::web_page::WebViewPool<PageKey, PageMeta>;

mod pages;

#[cfg(test)]
pub(crate) use pages::native_shown;
pub(crate) use pages::{drop_stores, sync_pages};

use pages::{find, held, write, write_page};

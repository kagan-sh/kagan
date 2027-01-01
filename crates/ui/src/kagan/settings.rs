use crate::design::{self, PageClose, PageHeader, geometry::forms};
use crate::kagan::settings::state::{
    ActivateItem, CONTEXT_SECTIONS, CloseSettings, EscapeSettings, FontSelect, ITEM, NextControl,
    NextItem, OpenSection, Prefs, PreviousControl, PreviousItem, SettingsState, ShortcutFilter,
};
use crate::theme::{SpaceScale as _, SpaceStep, ThemeState, TypeScale as _, space};
use crate::updater::Updater;

mod appearance;
mod command;
mod fonts;
mod general;
#[cfg(feature = "desktop")]
mod installed;
mod keyboard;
mod keymap_file;
mod layout;
mod nav;
mod open;
mod remote;
mod render;
pub(in crate::kagan) use open::{next_control, previous_control};
mod pages;
#[cfg(feature = "desktop")]
pub(super) mod plugins;
pub(super) mod project;
mod row;
pub(super) mod state;
#[cfg(feature = "desktop")]
mod suggested;
mod updates;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, ScrollHandle, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px,
};
use kg_core::Approval;
use kg_domain::{NotifyLevel, PluginId};
use kg_kit::component::input::{InputEvent, InputState};
use kg_kit::component::scroll::ScrollableElement as _;
use kg_kit::component::{ActiveTheme as _, h_flex, v_flex};

use super::Kagan;
use super::question;
use super::rules::RulesEditor;
use super::variables::Variables;
use crate::ui_observe::UiObserveExt as _;

use crate::kagan::settings::nav::state::Category;
#[cfg(feature = "desktop")]
pub(super) use crate::kagan::settings::plugins::state::Drafts;
pub(super) use keyboard::Recorder;
#[cfg(feature = "desktop")]
pub(super) use keyboard::plugin_commands;
use render::group_block;

pub(super) const CONTEXT: &str = "KaganSettings";

pub(crate) fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("escape", EscapeSettings, Some(CONTEXT)),
        KeyBinding::new("enter", ActivateItem, Some(ITEM)),
        KeyBinding::new("space", ActivateItem, Some(ITEM)),
        KeyBinding::new("down", NextItem, Some(ITEM)),
        KeyBinding::new("up", PreviousItem, Some(ITEM)),
        KeyBinding::new("enter", OpenSection, Some(CONTEXT_SECTIONS)),
        // Settings is a page: Tab walks it and never leaves it for the window's chrome.
        KeyBinding::new("tab", NextControl, Some(CONTEXT)),
        KeyBinding::new("shift-tab", PreviousControl, Some(CONTEXT)),
    ]
}

impl SettingsState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Kagan>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings"));
        // A new query starts at the first result; an empty one puts the cursor back on the section.
        let watch = cx.subscribe(&query, |this, query, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.settings.marked = None;
                this.settings.cursor = if query.read(cx).value().trim().is_empty() {
                    nav::section_position(&this.settings.section, cx)
                } else {
                    0
                };
                cx.notify();
            }
        });
        let shortcuts = cx.new(|cx| InputState::new(window, cx).placeholder("Search shortcuts"));
        let shortcuts_watch = cx.subscribe(&shortcuts, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let filter = cx.new(|_| ShortcutFilter::default());
        let filter_watch = cx.observe(&filter, |_, _, cx| cx.notify());
        // Each is saved on Enter or when the field loses focus; a bad value stays unsaved and
        // the days row's note says what it takes.
        let (branch_prefix, branch_watch) = saved_field("feat/", window, cx, |text, cx| {
            if kg_domain::prefs::valid_branch_prefix(text) {
                super::layout::save(kg_domain::prefs::BRANCH_PREFIX, text.to_owned(), cx);
            }
        });
        let (archive_days, archive_days_watch) = saved_field("30", window, cx, |text, cx| {
            if let Some(days) = text
                .parse::<u64>()
                .ok()
                .and_then(kg_domain::prefs::delete_archived_days)
            {
                super::layout::save(kg_domain::prefs::DELETE_ARCHIVED_DAYS, days, cx);
            }
        });
        let remote_uri = cx.new(|cx| InputState::new(window, cx).placeholder("kagan://pair?..."));
        let remote_alias =
            cx.new(|cx| InputState::new(window, cx).placeholder("e.g. build-server"));
        let remote_fields_watch = [remote_uri.clone(), remote_alias.clone()].map(|input| {
            cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                if matches!(
                    event,
                    InputEvent::Change | InputEvent::Focus | InputEvent::Blur
                ) {
                    cx.notify();
                }
            })
        });
        let variables = cx.new(|cx| Variables::new(None, window, cx));
        let rules = cx.new(|cx| RulesEditor::new(None, window, cx));
        let ui_font = cx.new(|_| FontSelect::default());
        let terminal_font = cx.new(|_| FontSelect::default());
        let font_watch = [
            cx.observe(&ui_font, |_, _, cx| cx.notify()),
            cx.observe(&terminal_font, |_, _, cx| cx.notify()),
        ];
        Self {
            variables,
            scroll: ScrollHandle::new(),
            approvals: 0,
            #[cfg(feature = "desktop")]
            drafts: Drafts::default(),
            keyboard: Recorder::default(),
            section: Category::default(),
            covered: None,
            marked: None,
            cursor: 0,
            query,
            _query_watch: watch,
            shortcuts,
            shortcuts_filter: filter,
            _shortcuts_watch: [shortcuts_watch, filter_watch],
            list: cx.focus_handle().tab_stop(true),
            page: cx.focus_handle(),
            branch_prefix,
            _branch_watch: branch_watch,
            archive_days,
            _archive_days_watch: archive_days_watch,
            remote_uri,
            remote_alias,
            _remote_fields_watch: remote_fields_watch,
            remote_notice: None,
            ui_font,
            terminal_font,
            _font_watch: font_watch,
            rules,
            kg_lookup: None,
            remote_watch: None,
            remote_seen: None,
            prefs_load: None,
            prefs_loading: false,
            prefs_reload: false,
        }
    }
}

fn saved_field(
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<Kagan>,
    save: impl Fn(&str, &mut Context<Kagan>) + 'static,
) -> (Entity<InputState>, Subscription) {
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    let watch = cx.subscribe_in(
        &input,
        window,
        move |_, input, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                save(input.read(cx).value().trim(), cx);
            }
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        },
    );
    (input, watch)
}

pub(super) fn state(cx: &mut App) -> Entity<Prefs> {
    cx.new(|_| Prefs {
        agent_integration: true,
        confirm_archive: false,
        notify: NotifyLevel::default(),
        plugin_status: true,
        update_check: false,
        copy_on_select: true,
        links_in_tab: false,
        chat_links_in_browser: kg_domain::prefs::CHAT_LINKS_BROWSER_DEFAULT,
        setup_guide: None,
        delete_archived: false,
        agent_ready: None,
        kg_check: None,
        loaded: false,
    })
}

pub(super) fn watch(prefs: &Entity<Prefs>, cx: &mut Context<Kagan>) -> [Subscription; 4] {
    let presets = super::layout::presets::entity(cx);
    [
        cx.observe(&Updater::global(cx), |_, _, cx| cx.notify()),
        cx.observe(prefs, |_, _, cx| cx.notify()),
        cx.observe(&ThemeState::global(cx), |_, _, cx| cx.notify()),
        cx.observe(&presets, |_, _, cx| cx.notify()),
    ]
}

const REMOTE_WATCH: std::time::Duration = std::time::Duration::from_millis(150);

impl Kagan {
    pub(super) fn watch_remote_control(&mut self, cx: &mut Context<Self>) {
        let Some(control) = crate::remote::remote_control(cx) else {
            self.settings.remote_watch = None;
            self.settings.remote_seen = None;
            return;
        };
        self.settings.remote_seen = Some(control.status());
        self.settings.remote_watch = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REMOTE_WATCH).await;
                let Ok(keep) = this.update(cx, |this, cx| {
                    if !this.in_settings() {
                        return false;
                    }
                    let Some(control) = crate::remote::remote_control(cx) else {
                        return false;
                    };
                    let status = control.status();
                    if this.settings.remote_seen.as_ref() == Some(&status) {
                        return true;
                    }
                    this.settings.remote_seen = Some(status);
                    cx.notify();
                    true
                }) else {
                    return;
                };
                if !keep {
                    return;
                }
            }
        }));
    }

    pub(super) fn load_settings(&mut self, cx: &mut Context<Self>) {
        Self::load_layout(cx);
        self.load_prefs(cx);
        crate::kagan::font::load_terminal_size(self, cx);
    }

    // Looks for kg on the login PATH and beside kagan. Runs off the main thread, and gives up after a few seconds.
    pub(super) fn load_kg_on_path(&mut self, cx: &mut Context<Self>) {
        let prefs = self.prefs.clone();
        let appimage = std::env::var_os("APPIMAGE").is_some();
        self.settings.kg_lookup = Some(cx.spawn(async move |_, cx| {
            let check = cx
                .background_executor()
                .spawn(async move { command::probe(appimage) })
                .await;
            prefs.update(cx, |prefs, cx| {
                prefs.kg_check = Some(check);
                cx.notify();
            });
        }));
    }

    pub(super) fn load_prefs(&mut self, cx: &mut Context<Self>) {
        if self.settings.prefs_loading {
            self.settings.prefs_reload = true;
            return;
        }
        self.settings.prefs_loading = true;
        let agent = super::layout::read::<bool>(kg_domain::prefs::AGENT_INTEGRATION, cx);
        let notify = super::layout::read::<NotifyLevel>(kg_domain::prefs::NOTIFY, cx);
        let plugin_status = super::layout::read::<bool>(kg_domain::prefs::PLUGIN_STATUS, cx);
        let update = super::layout::read::<bool>(kg_domain::prefs::UPDATE_CHECK, cx);
        let confirm = super::layout::read::<bool>(kg_domain::prefs::CONFIRM_ARCHIVE, cx);
        let branch = super::layout::read::<String>(kg_domain::prefs::BRANCH_PREFIX, cx);
        let delete_archived = super::layout::read::<bool>(kg_domain::prefs::DELETE_ARCHIVED, cx);
        let archive_days = super::layout::read::<u32>(kg_domain::prefs::DELETE_ARCHIVED_DAYS, cx);
        let ui_name = super::layout::read::<String>(kg_domain::prefs::FONT_UI, cx);
        let terminal_name = super::layout::read::<String>(kg_domain::prefs::FONT_TERMINAL, cx);
        let ui_font = self.settings.ui_font.clone();
        let terminal_font = self.settings.terminal_font.clone();
        let copy = super::layout::read::<bool>(kg_domain::prefs::TERMINAL_COPY_ON_SELECT, cx);
        let links = super::layout::read::<bool>(kg_domain::prefs::TERMINAL_LINKS_BROWSER, cx);
        let chat_links = super::layout::read::<bool>(kg_domain::prefs::CHAT_LINKS_BROWSER, cx);
        let branch_input = self.settings.branch_prefix.clone();
        let archive_days_input = self.settings.archive_days.clone();
        let window = self.window;
        let setup = super::layout::read::<bool>(kg_domain::prefs::SETUP_GUIDE, cx);
        let list_order = super::layout::read::<String>(kg_domain::prefs::SIDEBAR_ORDER, cx);
        let hide_empty =
            super::layout::read::<bool>(kg_domain::prefs::SIDEBAR_HIDE_EMPTY_PROJECTS, cx);
        let unread = super::layout::read::<bool>(kg_domain::prefs::SIDEBAR_UNREAD_FIRST, cx);
        let hidden_rail = super::layout::read::<Vec<PluginId>>(kg_domain::prefs::RAIL_HIDDEN, cx);
        let sidebar = self.sidebar.clone();
        let kagan = cx.weak_entity();
        let prefs = self.prefs.clone();
        self.settings.prefs_load = Some(cx.spawn(async move |this, cx| {
            let list_order = list_order.await.ok().flatten();
            let hide_empty_projects = hide_empty.await.ok().flatten().unwrap_or(false);
            let unread_first = unread.await.ok().flatten().unwrap_or(false);
            let hidden_rail = hidden_rail.await.ok().flatten().unwrap_or_default();
            sidebar.update(cx, |sidebar, cx| {
                sidebar.apply_options(list_order.as_deref(), hide_empty_projects, unread_first, cx);
                sidebar.apply_hidden_rail(hidden_rail, cx);
            });
            let branch_prefix = branch.await.ok().flatten().unwrap_or_default();
            let delete_archived = delete_archived.await.ok().flatten().unwrap_or(false);
            let archive_days = archive_days
                .await
                .ok()
                .flatten()
                .unwrap_or(kg_domain::prefs::DELETE_ARCHIVED_DAYS_DEFAULT);
            let ui_name = ui_name.await.ok().flatten().unwrap_or_default();
            let terminal_name = terminal_name.await.ok().flatten().unwrap_or_default();
            let inputs = (&branch_input, &archive_days_input, &ui_font, &terminal_font);
            let values = (branch_prefix, archive_days, ui_name, terminal_name);
            _ = cx.update_window(window, move |_, window, cx| {
                sync_pref_inputs(inputs, values, window, cx);
            });
            let on = agent.await.ok().flatten().unwrap_or(true);
            let notifications = notify.await.ok().flatten().unwrap_or_default();
            let status = plugin_status.await.ok().flatten().unwrap_or(true);
            let update_check = update.await.ok().flatten().unwrap_or(false);
            let confirm_archive = confirm.await.ok().flatten().unwrap_or(true);
            let copy_on_select = copy.await.ok().flatten().unwrap_or(true);
            let links_in_tab = links.await.ok().flatten().unwrap_or(false);
            let chat_links_in_browser = chat_links
                .await
                .ok()
                .flatten()
                .unwrap_or(kg_domain::prefs::CHAT_LINKS_BROWSER_DEFAULT);
            let setup_guide = setup.await.ok().flatten();
            prefs.update(cx, |prefs, cx| {
                prefs.confirm_archive = confirm_archive;
                prefs.agent_integration = on;
                prefs.notify = notifications;
                prefs.plugin_status = status;
                prefs.update_check = update_check;
                prefs.copy_on_select = copy_on_select;
                prefs.links_in_tab = links_in_tab;
                prefs.chat_links_in_browser = chat_links_in_browser;
                prefs.setup_guide = setup_guide;
                prefs.delete_archived = delete_archived;
                prefs.loaded = true;
                cx.notify();
            });
            _ = kagan.update(cx, crate::kagan::setup_guide::settle_setup_guide);
            let again = this
                .update(cx, |this, _| {
                    this.settings.prefs_loading = false;
                    std::mem::take(&mut this.settings.prefs_reload)
                })
                .unwrap_or(false);
            if again {
                _ = this.update(cx, Kagan::load_prefs);
            }
        }));
    }
}

fn sync_pref_inputs(
    inputs: (
        &Entity<InputState>,
        &Entity<InputState>,
        &Entity<FontSelect>,
        &Entity<FontSelect>,
    ),
    values: (String, u32, String, String),
    window: &mut Window,
    cx: &mut App,
) {
    let (branch_input, archive_days_input, ui_font, terminal_font) = inputs;
    let (branch_prefix, archive_days, ui_name, terminal_name) = values;
    if !branch_input.focus_handle(cx).is_focused(window)
        && branch_input.read(cx).value() != branch_prefix
    {
        branch_input.update(cx, |state, cx| {
            state.set_value(branch_prefix, window, cx);
        });
    }
    let days = archive_days.to_string();
    if !archive_days_input.focus_handle(cx).is_focused(window)
        && archive_days_input.read(cx).value() != days
    {
        archive_days_input.update(cx, |state, cx| {
            state.set_value(days, window, cx);
        });
    }
    ui_font.update(cx, |state, cx| {
        state.set_selected(&ui_name);
        cx.notify();
    });
    terminal_font.update(cx, |state, cx| {
        state.set_selected(&terminal_name);
        cx.notify();
    });
}

pub(super) fn main(kagan: &Kagan, window: &mut Window, cx: &mut Context<Kagan>) -> AnyElement {
    let searching = !kagan.settings.query.read(cx).value().trim().is_empty();
    let mut groups = if searching {
        pages::groups(kagan, window, cx)
    } else {
        let section = nav::shown(&kagan.settings.section, cx);
        pages::groups_for(&section, kagan, window, cx)
    };
    let entries = nav::entries(kagan, &groups, cx);
    if let Some(marked) = &kagan.settings.marked {
        for row in groups.iter_mut().flat_map(|group| group.rows.iter_mut()) {
            row.marked = row.id == *marked;
        }
    }
    let sidebar = nav::sidebar(kagan, &entries, window, cx);
    let approvals: Vec<Approval> = crate::HostClient::global(cx).approvals(cx);
    let weak = cx.weak_entity();
    let cards: Vec<AnyElement> = approvals
        .iter()
        .map(|approval| {
            question::card(question::standalone(approval), &weak, window, cx).into_any_element()
        })
        .collect();
    // Questions is the first child only while a question waits; a new approval scrolls to the top.
    let mut items = Vec::new();
    if !cards.is_empty() {
        items.push(
            v_flex()
                .gap(px(space(SpaceStep::Sm, cx)))
                .child("Questions")
                .children(cards)
                .into_any_element(),
        );
    }
    let section = nav::preview(kagan, &entries, cx);
    items.push(settings_section_heading(&section, window, cx));
    if section == Category::Keyboard {
        items.push(keyboard::tools(kagan, window, cx));
    }
    items.extend(
        groups
            .into_iter()
            .filter(|group| group.section == section)
            .map(|group| group_block(group, cx)),
    );
    let page = v_flex()
        .id("settings-page")
        .size_full()
        .items_center()
        .p(px(space(SpaceStep::Xl, cx)))
        .gap(px(space(SpaceStep::Xl, cx)))
        .track_scroll(&kagan.settings.scroll)
        .overflow_y_scroll()
        .children(items.into_iter().map(|item| {
            div()
                .w_full()
                .max_w(px(forms::SETTINGS_COLUMN_WIDTH))
                .child(item)
        }))
        .ui_container();
    let content = div()
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .child(page)
        .vertical_scrollbar(&kagan.settings.scroll);
    v_flex()
        .size_full()
        .track_focus(&kagan.settings.page)
        .child(
            div()
                .px(px(space(SpaceStep::Xl, cx)))
                .pt(px(space(SpaceStep::Xl, cx)))
                .child(settings_header(window, cx)),
        )
        .child(
            h_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(sidebar)
                .child(content),
        )
        .into_any_element()
}

fn settings_section_heading(
    section: &Category,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let installed = *section == Category::Installed && !crate::HostClient::global(cx).is_remote();
    let action = installed.then(|| {
        let focus = crate::design::tab_stop(window, cx, "settings-new-plugin-focus");
        design::Button::quiet("settings-new-plugin", "New plugin…")
            .tooltip("New plugin…")
            .focus(&focus)
            .on_click(cx.listener(|this, _, window, cx| this.add_plugin(window, cx)))
            .into_any_element()
    });
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_sm(cx)
        .child(
            div()
                .id("settings-section-heading")
                .ui_container()
                .type_body(cx)
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(cx.theme().foreground)
                .child(nav::label_of(section, cx)),
        )
        .children(action)
        .into_any_element()
}

fn settings_header(window: &mut Window, cx: &mut Context<Kagan>) -> AnyElement {
    let close = crate::design::tab_stop(window, cx, "settings-close-focus");
    PageHeader::new("settings-title", "Settings")
        .close(PageClose::action("settings-close", close, CloseSettings))
        .into_any_element()
}

#[cfg(test)]
impl SettingsState {
    pub(crate) fn section_key(&self) -> String {
        self.section.key()
    }
}

#[cfg(test)]
pub(crate) fn text_for_test(plugin: &PluginId, key: &str, cx: &App) -> String {
    plugins::text_for_test(plugin, key, cx)
}

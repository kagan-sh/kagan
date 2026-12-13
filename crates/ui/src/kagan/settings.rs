use crate::design::{self, PageClose, PageHeader, geometry::forms};
use crate::theme::{SpaceStep, TypeScale as _, space};

mod appearance;
mod command;
mod fonts;
mod general;
mod indexes;
mod installed;
mod render;
pub(in crate::kagan) use installed::update_outcome;
mod keyboard;
mod keymap_file;
mod nav;
mod open;
pub(in crate::kagan) use open::{next_control, previous_control};
mod pages;
mod plugins;
pub(super) mod project;
mod row;
mod slots;
mod suggested;
mod updates;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, actions, div, px,
};
use kg_core::{Approval, Workspace};
use kg_domain::{NotifyLevel, PluginId};
use kg_plugins::PluginHost;

use super::Kagan;
use super::question;
use super::rules::RulesEditor;
use super::surface::mount_error;
use super::variables::Variables;
use crate::theme::ThemeState;
use crate::ui_observe::UiObserveExt as _;

use fonts::{FontItem, FontSelect, font_items};
pub(super) use keyboard::{Recorder, plugin_commands};
use nav::Category;
pub(super) use plugins::Drafts;
use render::group_block;

actions!(
    settings,
    [
        CloseSettings,
        EscapeSettings,
        ActivateItem,
        NextItem,
        PreviousItem,
        OpenSection,
        NextControl,
        PreviousControl
    ]
);

pub(super) const CONTEXT: &str = "KaganSettings";

pub(super) const ITEM: &str = "SettingsItem";
const CONTEXT_SECTIONS: &str = "SettingsSections";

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

#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent settings row or a read marker"
)]
pub(super) struct Prefs {
    pub(super) agent_integration: bool,
    pub(super) confirm_archive: bool,
    pub(super) notify: NotifyLevel,
    pub(super) plugin_status: bool,
    pub(super) usage_limits: bool,
    pub(super) update_check: bool,
    pub(super) copy_on_select: bool,
    pub(super) links_in_tab: bool,
    pub(super) setup_guide: Option<bool>,
    pub(super) delete_archived: bool,
    pub(super) agent_ready: Option<bool>,
    pub(super) kg_check: Option<command::Check>,
    pub(super) loaded: bool,
}

#[derive(Default)]
pub(super) struct ShortcutFilter {
    pub(super) changed: bool,
}

pub(super) struct SettingsState {
    pub(super) scroll: ScrollHandle,
    // The row a search result jumped to, until the search or the section changes.
    pub(super) marked: Option<SharedString>,
    pub(super) approvals: usize,
    pub(super) drafts: Drafts,
    pub(super) keyboard: Recorder,
    pub(super) advanced: bool,
    section: Category,
    // The center Settings covered: Close puts it back (decision 59).
    pub(super) covered: Option<crate::kagan::screen::Center>,
    pub(super) cursor: usize,
    pub(super) query: Entity<InputState>,
    _query_watch: Subscription,
    pub(super) shortcuts: Entity<InputState>,
    pub(super) shortcuts_filter: Entity<ShortcutFilter>,
    _shortcuts_watch: [Subscription; 2],
    pub(super) list: FocusHandle,
    // The whole page: Tab keeps the keyboard inside it.
    pub(super) page: FocusHandle,
    pub(super) branch_prefix: Entity<InputState>,
    _branch_watch: Subscription,
    pub(super) archive_days: Entity<InputState>,
    _archive_days_watch: Subscription,
    pub(super) ui_font: Entity<FontSelect>,
    pub(super) terminal_font: Entity<FontSelect>,
    _font_watch: [Subscription; 2],
    pub(super) variables: Entity<Variables>,
    pub(super) rules: Entity<RulesEditor>,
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
        let variables = cx.new(|cx| Variables::new(None, window, cx));
        let rules = cx.new(|cx| RulesEditor::new(None, window, cx));
        let ui_font = cx.new(|cx| {
            SelectState::new(SearchableVec::new(font_items(cx, false)), None, window, cx)
                .searchable(true)
        });
        let terminal_font = cx.new(|cx| {
            SelectState::new(SearchableVec::new(font_items(cx, true)), None, window, cx)
                .searchable(true)
        });
        let ui_watch = cx.subscribe_in(
            &ui_font,
            window,
            |_, _, event: &SelectEvent<SearchableVec<FontItem>>, _, cx| {
                if let SelectEvent::Confirm(Some(name)) = event {
                    super::layout::save(kg_domain::prefs::FONT_UI, name.clone(), cx);
                }
            },
        );
        let terminal_watch = cx.subscribe_in(
            &terminal_font,
            window,
            |_, _, event: &SelectEvent<SearchableVec<FontItem>>, _, cx| {
                if let SelectEvent::Confirm(Some(name)) = event {
                    super::layout::save(kg_domain::prefs::FONT_TERMINAL, name.clone(), cx);
                }
            },
        );
        Self {
            variables,
            scroll: ScrollHandle::new(),
            approvals: 0,
            drafts: Drafts::default(),
            keyboard: Recorder::default(),
            advanced: false,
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
            ui_font,
            terminal_font,
            _font_watch: [ui_watch, terminal_watch],
            rules,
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
        usage_limits: kg_domain::prefs::USAGE_LIMITS_DEFAULT,
        update_check: false,
        copy_on_select: true,
        links_in_tab: false,
        setup_guide: None,
        delete_archived: false,
        agent_ready: None,
        kg_check: None,
        loaded: false,
    })
}

pub(super) fn watch(prefs: &Entity<Prefs>, cx: &mut Context<Kagan>) -> [Subscription; 3] {
    [
        cx.observe(&kg_core::Updater::global(cx), |_, _, cx| cx.notify()),
        cx.observe(prefs, |_, _, cx| cx.notify()),
        cx.observe(&ThemeState::global(cx), |_, _, cx| cx.notify()),
    ]
}

impl Kagan {
    pub(super) fn reconcile_plugin_views(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        plugins::sync(&mut self.settings.drafts, window, cx);
        let entries = pages::plugin_entries(cx);
        let host = PluginHost::try_global(cx);
        self.slots.settings_views.retain(|id, (generation, _)| {
            entries.iter().any(|(entry, _)| entry == id)
                && host
                    .as_ref()
                    .is_some_and(|host| host.read(cx).generation(id) == Some(*generation))
        });
        self.slots
            .settings_mounts
            .retain(|id, _| entries.iter().any(|(entry, _)| entry == id));
        if self.in_settings() {
            for (id, _) in entries {
                self.mount_settings_view(&id, window, cx);
            }
        }
        cx.notify();
    }

    fn mount_settings_view(&mut self, id: &PluginId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = PluginHost::try_global(cx) else {
            return;
        };
        let export = kg_plugins::contributions(cx).ok().and_then(|list| {
            list.into_iter()
                .find(|(plugin, _)| plugin == id)
                .and_then(|(_, ui)| ui.settings.as_deref().map(str::to_owned))
        });
        let Some(export) = export else {
            self.slots.settings_views.remove(id);
            return;
        };
        let generation = host.read(cx).generation(id);
        let mounted = self
            .slots
            .settings_views
            .get(id)
            .is_some_and(|(have, _)| Some(*have) == generation);
        if mounted && generation.is_some() {
            return;
        }
        if self.slots.settings_mounts.contains_key(id) {
            return;
        }
        let handle = window.window_handle();
        let mount = host.update(cx, |host, cx| {
            host.mount_named_view(id, &export, handle, cx)
        });
        let weak = cx.weak_entity();
        let id = id.clone();
        let key = id.clone();
        let task = cx.spawn(async move |_, cx| {
            let mounted = mount.await;
            let _ = weak.update(cx, |kagan, cx| {
                kagan.slots.settings_mounts.remove(&id);
                match mounted {
                    Ok(view) => {
                        let live = PluginHost::try_global(cx)
                            .is_some_and(|host| host.read(cx).generation(&id).is_some());
                        if live {
                            let generation = PluginHost::try_global(cx)
                                .and_then(|host| host.read(cx).generation(&id))
                                .unwrap_or_default();
                            kagan.slots.settings_views.insert(id, (generation, view));
                        }
                        cx.notify();
                    }
                    Err(error) => {
                        kagan.note = Some(
                            format!(
                                "Could not open the settings of {}: {}",
                                id.0,
                                mount_error(&error)
                            )
                            .into(),
                        );
                        cx.notify();
                    }
                }
            });
        });
        self.slots.settings_mounts.insert(key, task);
    }

    pub(super) fn load_settings(&mut self, cx: &mut Context<Self>) {
        Self::load_layout(cx);
        self.load_prefs(cx);
        self.load_kg_on_path(cx);
        self.load_slots(cx);
        self.load_terminal_size(cx);
    }

    // Looks for kg on the login PATH and beside kagan. Runs off the main thread, and gives up after a few seconds.
    pub(super) fn load_kg_on_path(&self, cx: &mut Context<Self>) {
        let prefs = self.prefs.clone();
        let appimage = std::env::var_os("APPIMAGE").is_some();
        cx.spawn(async move |_, cx| {
            let check = cx
                .background_executor()
                .spawn(async move { command::probe(appimage) })
                .await;
            prefs.update(cx, |prefs, cx| {
                prefs.kg_check = Some(check);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn load_prefs(&self, cx: &mut Context<Self>) {
        let agent = super::layout::read::<bool>(kg_domain::prefs::AGENT_INTEGRATION, cx);
        let notify = super::layout::read::<NotifyLevel>(kg_domain::prefs::NOTIFY, cx);
        let plugin_status = super::layout::read::<bool>(kg_domain::prefs::PLUGIN_STATUS, cx);
        let usage_limits = super::layout::read::<bool>(kg_domain::prefs::USAGE_LIMITS, cx);
        let update = super::layout::read::<bool>(kg_domain::prefs::UPDATE_CHECK, cx);
        let confirm = super::layout::read::<bool>(kg_domain::prefs::CONFIRM_ARCHIVE, cx);
        let branch = super::layout::read::<String>(kg_domain::prefs::BRANCH_PREFIX, cx);
        let delete_archived = super::layout::read::<bool>(kg_domain::prefs::DELETE_ARCHIVED, cx);
        let archive_days = super::layout::read::<u32>(kg_domain::prefs::DELETE_ARCHIVED_DAYS, cx);
        let ui_name = super::layout::read::<String>(kg_domain::prefs::FONT_UI, cx);
        let terminal_name = super::layout::read::<String>(kg_domain::prefs::FONT_TERMINAL, cx);
        let ui_fonts = font_items(cx, false);
        let terminal_fonts = font_items(cx, true);
        let ui_font = self.settings.ui_font.clone();
        let terminal_font = self.settings.terminal_font.clone();
        let copy = super::layout::read::<bool>(kg_domain::prefs::TERMINAL_COPY_ON_SELECT, cx);
        let links = super::layout::read::<bool>(kg_domain::prefs::TERMINAL_LINKS_BROWSER, cx);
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
        cx.spawn(async move |_, cx| {
            let list_order = list_order.await.ok().flatten();
            let usage_saved = usage_limits.await.ok().flatten();
            let usage_on = usage_saved.unwrap_or(kg_domain::prefs::USAGE_LIMITS_DEFAULT);
            let hide_empty_projects = hide_empty.await.ok().flatten().unwrap_or(false);
            let unread_first = unread.await.ok().flatten().unwrap_or(false);
            let hidden_rail = hidden_rail.await.ok().flatten().unwrap_or_default();
            sidebar.update(cx, |sidebar, cx| {
                sidebar
                    .usage
                    .update(cx, |usage, cx| usage.set_enabled(usage_on, cx));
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
            _ = cx.update_window(window, |_, window, cx| {
                branch_input.update(cx, |state, cx| state.set_value(branch_prefix, window, cx));
                let days = archive_days.to_string();
                archive_days_input.update(cx, |state, cx| state.set_value(days, window, cx));
                ui_font.update(cx, |state, cx| {
                    state.set_items(SearchableVec::new(ui_fonts), window, cx);
                    state.set_selected_value(&ui_name, window, cx);
                });
                terminal_font.update(cx, |state, cx| {
                    state.set_items(SearchableVec::new(terminal_fonts), window, cx);
                    state.set_selected_value(&terminal_name, window, cx);
                });
            });
            let on = agent.await.ok().flatten().unwrap_or(true);
            let notifications = notify.await.ok().flatten().unwrap_or_default();
            let status = plugin_status.await.ok().flatten().unwrap_or(true);
            let update_check = update.await.ok().flatten().unwrap_or(false);
            let confirm_archive = confirm.await.ok().flatten().unwrap_or(true);
            let copy_on_select = copy.await.ok().flatten().unwrap_or(true);
            let links_in_tab = links.await.ok().flatten().unwrap_or(false);
            let setup_guide = setup.await.ok().flatten();
            prefs.update(cx, |prefs, cx| {
                prefs.confirm_archive = confirm_archive;
                prefs.agent_integration = on;
                prefs.notify = notifications;
                prefs.plugin_status = status;
                prefs.usage_limits = usage_on;
                prefs.update_check = update_check;
                prefs.copy_on_select = copy_on_select;
                prefs.links_in_tab = links_in_tab;
                prefs.setup_guide = setup_guide;
                prefs.delete_archived = delete_archived;
                prefs.loaded = true;
                cx.notify();
            });
            _ = kagan.update(cx, Kagan::settle_setup_guide);
        })
        .detach();
    }
}

pub(super) fn main(kagan: &Kagan, window: &mut Window, cx: &mut Context<Kagan>) -> AnyElement {
    let mut groups = pages::groups(kagan, window, cx);
    let entries = nav::entries(kagan, &groups, cx);
    if let Some(marked) = &kagan.settings.marked {
        for row in groups.iter_mut().flat_map(|group| group.rows.iter_mut()) {
            row.marked = row.id == *marked;
        }
    }
    let sidebar = nav::sidebar(kagan, &entries, window, cx);
    let approvals: Vec<Approval> = Workspace::global(cx)
        .read(cx)
        .approvals()
        .cloned()
        .collect();
    let weak = cx.weak_entity();
    let cards: Vec<AnyElement> = approvals
        .iter()
        .map(|approval| {
            question::card(question::Question::standalone(approval), &weak, window, cx)
                .into_any_element()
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
    items.push(
        div()
            .id("settings-section-heading")
            .ui_container()
            .type_body(cx)
            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
            .text_color(cx.theme().foreground)
            .child(nav::label_of(&section, cx))
            .into_any_element(),
    );
    if section == Category::Keyboard {
        items.push(keyboard::tools(kagan, window, cx));
    }
    items.extend(
        groups
            .into_iter()
            .filter(|group| group.section == section)
            .map(|group| group_block(group, cx)),
    );
    items.extend(plugin_view(kagan, &section));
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
                .child(settings_header(kagan, window, cx)),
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

fn plugin_view(kagan: &Kagan, section: &Category) -> Option<AnyElement> {
    let Category::Plugin(id) = section else {
        return None;
    };
    let (_, view) = kagan.slots.settings_views.get(id)?;
    Some(
        div()
            .id("settings-plugin-view")
            .ui_container()
            .h(px(forms::SETTINGS_PLUGIN_HEIGHT))
            .child(view.clone())
            .into_any_element(),
    )
}

fn settings_header(kagan: &Kagan, window: &mut Window, cx: &mut Context<Kagan>) -> AnyElement {
    let close = super::tab_stop(window, cx, "settings-close-focus");
    let new_plugin = matches!(kagan.settings.section, Category::Installed).then(|| {
        let focus = super::tab_stop(window, cx, "settings-new-plugin-focus");
        design::Button::quiet("settings-new-plugin", "New plugin…")
            .tooltip("New plugin…")
            .focus(&focus)
            .on_click(cx.listener(|this, _, window, cx| this.add_plugin(window, cx)))
            .into_any_element()
    });
    let header = PageHeader::new("settings-title", "Settings").close(PageClose::action(
        "settings-close",
        close,
        CloseSettings,
    ));
    match new_plugin {
        Some(actions) => header.actions(actions),
        None => header,
    }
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

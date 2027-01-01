use super::{Kagan, layout, picker, right, settings};
use crate::kagan::browser::state::ThreadBrowser;
#[cfg(unix)]
use crate::kagan::changes::state::FileRef;
use crate::kagan::chat::view::ChatView;
use crate::kagan::screen::state::{Activation, Center, Side};
use gpui::{App, Context, Entity, Window};

pub(crate) use super::archive_prompt::{SCREEN_LOST, archive_line};
pub(crate) use super::keys::is_chord;
pub(crate) use super::layout::read as layout_read;
pub(crate) use super::review::tests as review_read;
pub(crate) use super::screen::tests as screen_read;
#[cfg(unix)]
pub(crate) use super::tabs::{
    CloseTerminal, NewTerminal, NextTerminal, OpenLocalLink, PreviousTerminal,
};
#[cfg(target_os = "macos")]
pub(crate) use super::web_panel::inject;
pub(crate) use super::web_panel::{
    TestPage, deliver as post, forget, page_failed, page_held, page_load_failed, testing_page,
    testing_page_retried, testing_pages, testing_set_seen,
};
#[cfg(target_os = "macos")]
pub(crate) use super::web_panel::{mark_stale, queue_page};
pub(crate) use super::window::{open, window_options};
pub(crate) use crate::kagan::chord::chord_for;

impl Kagan {
    pub(crate) fn question_titles(&self, cx: &App) -> Vec<String> {
        self.questions
            .read(cx)
            .questions
            .iter()
            .map(|asked| asked.title.clone())
            .collect()
    }

    pub(crate) fn chat_view(&self) -> Option<Entity<ChatView>> {
        match self.screen.current() {
            Center::Work(crate::kagan::screen::state::Shown::Chat(view)) => Some(view.clone()),
            _ => None,
        }
    }

    pub(crate) fn right_open(&self) -> bool {
        self.right.open
    }

    pub(crate) fn left_open(&self) -> bool {
        self.layout.left_open
    }

    pub(crate) fn left_width_now(&self) -> f32 {
        f32::from(self.layout.left_width)
    }

    pub(crate) fn thread_row_height(cx: &App) -> f32 {
        super::layout::presets::thread_row_height(cx)
    }

    pub(crate) fn select_layout_preset_for_test(id: Option<&str>, cx: &mut App) {
        super::layout::presets::select(id.map(str::to_owned), cx);
    }

    pub(crate) fn settings_text(cx: &App, plugin: &kg_domain::PluginId, key: &str) -> String {
        settings::text_for_test(plugin, key, cx)
    }

    pub(crate) fn agent_integration(&self, cx: &App) -> bool {
        self.prefs.read(cx).agent_integration
    }

    pub(crate) fn checked_kg_on_path(&self, cx: &App) -> bool {
        self.prefs.read(cx).kg_check.is_some()
    }

    pub(crate) fn set_agent_ready_for_test(&mut self, ready: Option<bool>, cx: &mut Context<Self>) {
        self.prefs.update(cx, |prefs, cx| {
            prefs.agent_ready = ready;
            cx.notify();
        });
    }

    pub(crate) fn right_width_now(&self, cx: &App) -> f32 {
        if self.panes.right {
            self.drawer_width(cx)
        } else if self.right_drawn() {
            crate::design::geometry::shell::RIGHT_DEFAULT_WIDTH
        } else {
            0.
        }
    }

    pub(crate) fn resize_left(&self, width: gpui::Pixels, window: &mut Window, cx: &mut App) {
        self.columns
            .update(cx, |state, cx| state.resize_panel(0, width, window, cx));
    }

    pub(crate) fn set_saved_left_for_test(&mut self, saved: gpui::Pixels) {
        self.layout.left_width = saved;
    }

    pub(crate) fn left_probe_for_test(&self, cx: &App) -> (Vec<f32>, f32) {
        (
            self.columns
                .read(cx)
                .sizes()
                .iter()
                .map(|size| f32::from(*size))
                .collect(),
            f32::from(self.layout.left_width),
        )
    }

    pub(crate) fn picker_entity(&self) -> Entity<picker::Picker> {
        self.picker.clone()
    }

    /// Whether the browser page was last told to show, read without a frame.
    pub(crate) fn browser_shown_for_test(&self) -> bool {
        self.browser.shown
    }

    /// Takes the right panel out of the layout, the step a closed sidebar takes, without a frame.
    pub(crate) fn close_right_panel_for_test(&mut self, cx: &mut Context<Self>) {
        let left = self.panes.left;
        crate::kagan::layout::panels::sync_to(self, layout::Panes { left, right: false }, cx);
    }

    pub(crate) fn select_changes_tab_for_test(&mut self, cx: &mut Context<Self>) {
        crate::kagan::right::tab::select_right_tab(self, right::Tab::Changes, cx);
    }

    pub(crate) fn open_settings_for_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_center(Center::Settings, window, cx);
    }

    pub(crate) fn install_source_for_test(
        &mut self,
        source: String,
        plugin: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let action = crate::kagan::test_person_action();
        self.install_source(source, plugin, action, cx);
    }

    /// Closes the right sidebar the way its button does: the setting goes shut, so a frame keeps it shut.
    pub(crate) fn close_right_sidebar_for_test(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.force_sidebar(false, false, window, cx);
    }

    pub(crate) fn open_right_overlay_for_test(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_overlay(Side::Right, Activation::Quiet, window, cx);
    }

    pub(crate) fn dismiss_right_overlay_for_test(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_overlay(Side::Right, window, cx);
    }

    pub(crate) fn leave_browser_thread_for_test(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.browser.leave_thread(window, cx);
    }

    pub(crate) fn browser_driver_for_test(&self) -> Option<kg_domain::ThreadId> {
        self.shown_browser_driver()
    }

    pub(crate) fn browser_driver_for_thread_for_test(
        &self,
        id: &kg_domain::ThreadId,
    ) -> Option<kg_domain::ThreadId> {
        self.browser
            .sessions
            .get(id)
            .and_then(|session| session.agent.as_ref())
            .map(|agent| agent.thread.clone())
    }

    pub(crate) fn browser_has_session_for_test(&self, id: &kg_domain::ThreadId) -> bool {
        self.browser.has_session(id)
    }

    pub(crate) fn browser_tabs_for_thread_for_test(
        &self,
        id: &kg_domain::ThreadId,
    ) -> Vec<(u32, bool, String)> {
        self.browser
            .sessions
            .get(id)
            .map_or_else(Vec::new, ThreadBrowser::tabs_for_test)
    }

    fn shown_browser_driver(&self) -> Option<kg_domain::ThreadId> {
        self.browser
            .sessions
            .get(self.browser.active.as_ref()?)
            .and_then(|session| session.agent.as_ref())
            .map(|agent| agent.thread.clone())
    }

    pub(crate) fn browser_tab_opens_for_test() -> usize {
        super::browser::TAB_OPENS.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Makes `thread` the one driving its own browser session. No native page is built, so the tests can read the state.
    pub(crate) fn drive_browser_for_test(&mut self, thread: kg_domain::ThreadId, url: &str) {
        self.browser
            .session_mut(&thread)
            .drive_for_test(thread, url);
    }

    pub(crate) fn window_handle(&self) -> gpui::AnyWindowHandle {
        self.window
    }

    #[cfg(unix)]
    pub(crate) fn open_review_for_test(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_review(FileRef::from(path), window, cx);
    }

    #[cfg(unix)]
    pub(crate) fn link_loads_for_test(&self) -> usize {
        self.tabs.link_loads
    }
}

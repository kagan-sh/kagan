use futures::Stream as _;
use std::{
    cell::RefCell,
    collections::VecDeque,
    ops::{Range, RangeInclusive},
    pin::Pin,
    rc::Rc,
    sync::{Arc, Mutex},
    task::Poll,
};

use gpui::{
    App, AppContext as _, Bounds, Context, CursorStyle, FocusHandle, IntoElement, KeyBinding,
    ListState, ParentElement as _, Pixels, Point, Render, SharedString, Styled as _, Task, Window,
    prelude::FluentBuilder as _, px,
};

use crate::base::{
    AutoScroll, ElementExt, TextSelection,
    async_util::{Receiver, Sender, unbounded},
    input::{self, SelectAll, a11y_text::A11yTextRuns},
    text::{
        CodeBlockActionsFn, CodeBlockHighlighterFn, LinkClickHandlerFn, LinkFn, MarkdownExtensions,
        TableActionsFn, TaskToggleHandlerFn, TextViewStyle,
        document::ParsedDocument,
        format,
        node::{self, NodeContext},
        selection_adapter::TextViewSelectionAdapter,
    },
    text_selection::caret_line_box,
    v_flex,
};

const CONTEXT: &'static str = "TextView";
const MAX_COALESCED_UPDATES_PER_PARSE: usize = 64;
const MAX_SYNC_FULL_REPLACE_BYTES: usize = 4 * 1024;
const PARSED_CACHE_ENTRIES: usize = 32;
const PARSED_CACHE_BYTES: usize = 1024 * 1024;

struct CachedParse {
    extensions: Arc<MarkdownExtensions>,
    content: ParsedContent,
    bytes: usize,
}

thread_local! {
    static PARSED_CACHE: RefCell<VecDeque<CachedParse>> = const { RefCell::new(VecDeque::new()) };
}

fn cache_lookup(text: &str, extensions: &MarkdownExtensions) -> Option<ParsedContent> {
    PARSED_CACHE
        .try_with(|cache| {
            let mut cache = cache.borrow_mut();
            let index = cache.iter().position(|entry| {
                entry.content.document.source.as_ref() == text
                    && entry.extensions.has_same_parser_configuration(extensions)
            })?;
            let entry = cache.remove(index)?;
            let content = entry.content.detached_states();
            cache.push_back(entry);
            Some(content)
        })
        .ok()
        .flatten()
}

fn cache_store(extensions: Arc<MarkdownExtensions>, content: &ParsedContent) {
    let bytes = content.document.source.len();
    if bytes <= MAX_SYNC_FULL_REPLACE_BYTES {
        return;
    }
    let _ = PARSED_CACHE.try_with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(index) = cache.iter().position(|entry| {
            entry.content.document.source == content.document.source
                && entry.extensions.has_same_parser_configuration(&extensions)
        }) && let Some(entry) = cache.remove(index)
        {
            cache.push_back(entry);
            return;
        }
        cache.push_back(CachedParse {
            extensions,
            content: content.detached_states(),
            bytes,
        });
        let mut total: usize = cache.iter().map(|entry| entry.bytes).sum();
        while cache.len() > PARSED_CACHE_ENTRIES || (cache.len() > 1 && total > PARSED_CACHE_BYTES)
        {
            let Some(entry) = cache.pop_front() else {
                break;
            };
            total = total.saturating_sub(entry.bytes);
        }
    });
}

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys(vec![
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-c", input::Copy, Some(CONTEXT)),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-c", input::Copy, Some(CONTEXT)),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-a", input::SelectAll, Some(CONTEXT)),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-a", input::SelectAll, Some(CONTEXT)),
    ]);
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SelectionFormat {
    #[default]
    Plain,
    Source,
    SourceAcrossStyles,
}

#[derive(Clone, Copy)]
pub(super) struct LineSpan {
    pub(super) top: Pixels,
    pub(super) bottom: Pixels,
    pub(super) line_height: Pixels,
}

pub struct TextViewState {
    pub(super) focus_handle: FocusHandle,
    pub(super) list_state: ListState,

    bounds: Bounds<Pixels>,

    pub(super) selectable: bool,
    pub(super) hover_cursor: Option<CursorStyle>,
    pub(super) selection_format: SelectionFormat,
    pub(super) scrollable: bool,
    pub(super) max_lines: Option<usize>,
    pub(super) line_spans: Arc<Mutex<Vec<LineSpan>>>,
    pub(super) clamped: bool,
    pub(super) text_view_style: Arc<TextViewStyle>,
    pub(super) code_block_actions: Option<std::sync::Arc<CodeBlockActionsFn>>,
    pub(super) code_block_highlighter: Option<std::sync::Arc<CodeBlockHighlighterFn>>,
    pub(super) table_actions: Option<std::sync::Arc<TableActionsFn>>,
    pub(super) image_source: Option<std::sync::Arc<super::text_view::ImageSourceFn>>,
    pub(super) link_click_handler: Option<std::sync::Arc<LinkClickHandlerFn>>,
    reports_selection: bool,
    pub(super) selection_report_pending: bool,
    reported_selection: bool,
    pub(super) link_hook: Option<std::sync::Arc<LinkFn>>,
    pub(super) link_tooltip: Option<std::sync::Arc<super::text_view::LinkTooltipFn>>,
    pub(super) hovered_link_tooltip: Option<(SharedString, gpui::AnyView)>,
    pub(super) link_tooltip_target: Option<((usize, Bounds<gpui::Pixels>), SharedString)>,
    pub(super) task_toggle_handler: Option<std::sync::Arc<TaskToggleHandlerFn>>,
    pub(super) markdown_extensions: Arc<MarkdownExtensions>,

    pub(super) is_selecting: bool,
    pub(super) preserve_inline_selection: bool,
    multi_click_selection: Option<TextViewMultiClickSelection>,
    selected_text_override: Option<String>,
    select_all: bool,
    a11y_text_runs: Option<((usize, bool, f32), Rc<A11yTextRuns>)>,
    pub(super) auto_scroll: AutoScroll,
    pub(super) selection_adapter: TextViewSelectionAdapter,

    pub(super) parsed_content: ParsedContent,
    text: String,
    element_text: Option<SharedString>,
    revision: usize,
    committed_revision: usize,
    full_update_revision: usize,
    pub(super) selection_revision: usize,
    compatible_layout_update: bool,
    layout_text_style: Option<(gpui::TextStyle, Pixels)>,
    parsed_error: Option<SharedString>,
    tx: Sender<UpdateOptions>,
    _parse_task: Task<()>,
    _receive_task: Task<()>,
}

impl TextViewState {
    pub fn markdown(text: &str, cx: &mut Context<Self>) -> Self {
        Self::new(text, Arc::default(), cx)
    }

    pub(crate) fn markdown_with_extensions(
        text: &str,
        markdown_extensions: Arc<MarkdownExtensions>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(text, markdown_extensions, cx)
    }

    fn new(
        text: &str,
        markdown_extensions: Arc<MarkdownExtensions>,
        cx: &mut Context<Self>,
    ) -> Self {
        let cached = (text.len() > MAX_SYNC_FULL_REPLACE_BYTES)
            .then(|| cache_lookup(text, &markdown_extensions))
            .flatten();
        let has_cached = cached.is_some();
        let focus_handle = cx.focus_handle();
        let selection_adapter = TextViewSelectionAdapter::new(cx.entity().downgrade(), cx);

        let (tx, rx) = unbounded::<UpdateOptions>();
        let (tx_result, rx_result) = unbounded::<ParsedUpdate>();
        let _receive_task = cx.spawn({
            async move |weak_self, cx| {
                while let Ok(parsed_update) = rx_result.recv().await {
                    let Ok(commits) =
                        weak_self.read_with(cx, |state, _| state.commits(&parsed_update))
                    else {
                        break;
                    };
                    if !commits {
                        continue;
                    }
                    _ = weak_self.update(cx, |state, cx| {
                        state.commit_parsed_update(parsed_update, cx);
                    });
                }
            }
        });

        let initial_content = cached.clone().unwrap_or_default();
        let _parse_task = cx.background_spawn(UpdateFuture::new(rx, tx_result, initial_content));

        let mut this = Self {
            focus_handle,
            bounds: Bounds::default(),
            multi_click_selection: None,
            selected_text_override: None,
            select_all: false,
            a11y_text_runs: None,
            selectable: false,
            hover_cursor: None,
            selection_format: SelectionFormat::default(),
            scrollable: false,
            max_lines: None,
            line_spans: Arc::default(),
            clamped: false,
            list_state: ListState::new(0, gpui::ListAlignment::Top, px(1000.)).measure_all(),
            text_view_style: Arc::default(),
            code_block_actions: None,
            code_block_highlighter: None,
            table_actions: None,
            link_click_handler: None,
            reports_selection: false,
            selection_report_pending: false,
            reported_selection: false,
            link_hook: None,
            link_tooltip: None,
            hovered_link_tooltip: None,
            link_tooltip_target: None,
            task_toggle_handler: None,
            image_source: None,
            markdown_extensions,
            is_selecting: false,
            preserve_inline_selection: false,
            auto_scroll: AutoScroll::default(),
            selection_adapter,
            parsed_content: cached.unwrap_or_default(),
            parsed_error: None,
            text: text.to_string(),
            element_text: None,
            revision: 0,
            committed_revision: 0,
            full_update_revision: 0,
            selection_revision: 0,
            compatible_layout_update: false,
            layout_text_style: None,
            tx,
            _parse_task,
            _receive_task,
        };
        if has_cached {
            this.revision = 1;
            this.committed_revision = 1;
            this.full_update_revision = 1;
            this.selection_revision = 1;
        } else {
            this.increment_update(text, false, cx);
        }
        this
    }

    pub(crate) fn source(&self) -> SharedString {
        self.parsed_content.document.source.clone()
    }

    pub fn selectable(mut self, selectable: bool) -> Self {
        self.selectable = selectable;
        self
    }

    pub fn set_selectable(&mut self, selectable: bool, cx: &mut Context<Self>) {
        self.selectable = selectable;
        cx.notify();
    }

    pub fn selection_format(mut self, selection_format: SelectionFormat) -> Self {
        self.selection_format = selection_format;
        self
    }

    pub fn set_selection_format(
        &mut self,
        selection_format: SelectionFormat,
        cx: &mut Context<Self>,
    ) {
        self.selection_format = selection_format;
        cx.notify();
    }

    pub fn scrollable(mut self, scrollable: bool) -> Self {
        self.scrollable = scrollable;
        self
    }

    pub fn set_scrollable(&mut self, scrollable: bool, cx: &mut Context<Self>) {
        if !scrollable {
            self.reset_selection_and_adapter(cx);
        }
        self.scrollable = scrollable;
        cx.notify();
    }

    pub fn is_clamped(&self) -> bool {
        self.clamped
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.text.as_str() == text {
            return;
        }
        if self.parsed_error.is_none()
            && !self.text.is_empty()
            && let Some(delta) = text.strip_prefix(self.text.as_str())
        {
            self.push_str(delta, cx);
            return;
        }
        self.text.clear();
        self.text.push_str(text);
        self.parsed_error = None;
        self.increment_update(text, false, cx);
    }

    pub(super) fn set_element_text(&mut self, text: &SharedString, cx: &mut Context<Self>) {
        let same_string = self.element_text.as_ref().is_some_and(|current| {
            current.as_ptr() == text.as_ptr() && current.len() == text.len()
        });
        if same_string && self.text.len() == text.len() {
            return;
        }
        self.element_text = Some(text.clone());
        self.set_text(text, cx);
    }

    pub fn push_str(&mut self, new_text: &str, cx: &mut Context<Self>) {
        if new_text.is_empty() {
            return;
        }
        self.text.push_str(new_text);
        self.increment_update(new_text, true, cx);
    }

    pub(crate) fn set_markdown_extensions(
        &mut self,
        markdown_extensions: Arc<MarkdownExtensions>,
        cx: &mut Context<Self>,
    ) {
        if self.markdown_extensions.revision() == markdown_extensions.revision() {
            return;
        }

        let parser_configuration_changed = !self
            .markdown_extensions
            .has_same_parser_configuration(&markdown_extensions);
        self.markdown_extensions = markdown_extensions;
        if parser_configuration_changed {
            let text = self.text.clone();
            self.increment_update(&text, false, cx);
        }
    }

    pub fn selected_text(&self) -> String {
        self.selected_text_in(None)
    }

    pub fn selected_source_range(&self) -> Option<Range<usize>> {
        if self.select_all {
            return Some(0..self.source().len());
        }
        self.parsed_content.document.selected_source_range()
    }

    pub(super) fn has_current_copy_document(&self) -> bool {
        self.committed_revision >= self.full_update_revision
    }

    pub(super) fn selected_text_in(&self, blocks: Option<RangeInclusive<usize>>) -> String {
        let format = self.selection_format;

        if self.select_all {
            if format != SelectionFormat::Plain {
                return self.source().to_string();
            }

            return self.parsed_content.document.text();
        }

        if format == SelectionFormat::Plain
            && let Some(text) = &self.selected_text_override
        {
            return text.clone();
        }

        self.parsed_content.document.selected_text(format, blocks)
    }

    fn invalidate_measured_heights(&self) {
        let count = self.list_state.item_count();
        if count > 0 {
            self.list_state.remeasure_items(0..count);
        }
    }

    pub fn invalidate_inline_layout(&mut self, cx: &mut Context<Self>) {
        self.preserve_selection_for_reflow();
        cx.notify();
    }

    pub(super) fn preserve_selection_for_reflow(&mut self) {
        self.preserve_inline_selection = true;
        self.compatible_layout_update = true;
        self.invalidate_measured_heights();
    }

    fn increment_update(&mut self, text: &str, append: bool, cx: &mut Context<Self>) {
        self.revision += 1;
        if !append {
            self.full_update_revision = self.revision;
            self.selection_revision = self.selection_revision.wrapping_add(1);
            self.selection_adapter.clear_copy_projections(cx);
            self.parsed_content.document.clear_selection();
        }
        let parse_synchronously = !append && text.len() <= MAX_SYNC_FULL_REPLACE_BYTES;
        let update_options = UpdateOptions {
            revision: self.revision,
            append,
            mode: if append {
                ParseMode::Compatible
            } else if parse_synchronously {
                ParseMode::BaselineAck
            } else {
                ParseMode::Replace
            },
            pending_text: text.to_string(),
            markdown_extensions: self.markdown_extensions.clone(),
        };

        if parse_synchronously {
            match parse_content(ParsedContent::default(), &update_options) {
                Ok(content) => {
                    self.committed_revision = self.revision;
                    self.parsed_content = content;
                    self.parsed_error = None;
                    self.invalidate_measured_heights();
                    if !self.is_selecting {
                        self.reset_selection_and_adapter(cx);
                    }
                }
                Err(err) => {
                    self.parsed_error = Some(err);
                }
            }
            _ = self.tx.try_send(update_options);
            cx.notify();
            return;
        }

        _ = self.tx.try_send(update_options);
    }

    fn commits(&self, parsed_update: &ParsedUpdate) -> bool {
        if parsed_update.revision < self.full_update_revision
            || parsed_update.revision <= self.committed_revision
        {
            return false;
        }
        debug_assert!(!parsed_update.baseline_ack || parsed_update.full_parse);
        !parsed_update.baseline_ack
    }

    fn commit_parsed_update(&mut self, parsed_update: ParsedUpdate, cx: &mut Context<Self>) {
        if !self.commits(&parsed_update) {
            return;
        }

        match parsed_update.result {
            Ok(content) => {
                let append = parsed_update.selection_compatible && !parsed_update.full_parse;
                if (append || parsed_update.whole_append)
                    && self.full_update_revision <= self.committed_revision
                {
                    self.splice_appended_blocks(&content.document);
                }
                self.committed_revision = parsed_update.revision;
                self.parsed_content = content;
                self.parsed_error = None;
                self.compatible_layout_update = parsed_update.selection_compatible;
                if parsed_update.full_parse {
                    cache_store(self.markdown_extensions.clone(), &self.parsed_content);
                    self.invalidate_measured_heights();
                }
            }
            Err(err) => {
                self.parsed_error = Some(err);
            }
        }
        if !parsed_update.selection_compatible && !self.is_selecting {
            self.reset_selection_and_adapter(cx);
        }
        cx.notify();
    }

    pub(super) fn accessibility_text_runs(&mut self, scale: f32) -> Option<Rc<A11yTextRuns>> {
        let key = (self.committed_revision, self.select_all, scale);
        if let Some((cached, runs)) = &self.a11y_text_runs
            && *cached == key
        {
            return Some(runs.clone());
        }
        let text = self.parsed_content.document.text();
        let selection = self.select_all.then_some((0, text.len()));
        let runs = Rc::new(A11yTextRuns::capture(&text, selection, scale, |_| None)?);
        self.a11y_text_runs = Some((key, runs.clone()));
        Some(runs)
    }

    pub fn is_parsing(&self) -> bool {
        self.committed_revision < self.full_update_revision && self.parsed_error.is_none()
    }

    fn splice_appended_blocks(&self, new: &ParsedDocument) {
        let old = &self.parsed_content.document.blocks;
        let (old_count, new_count) = (old.len(), new.blocks.len());
        if old_count == 0
            || new_count == 0
            || new_count == old_count
            || self.list_state.item_count() != old_count
        {
            return;
        }

        let kept = old_count.min(new_count);
        let unchanged = old
            .iter()
            .zip(new.blocks.iter())
            .take(kept - 1)
            .take_while(|(old_block, new_block)| {
                old_block
                    .span()
                    .is_some_and(|span| new_block.span() == Some(span))
            })
            .count();
        self.list_state.remeasure_items(unchanged..kept);
        self.list_state.splice(kept..old_count, new_count - kept);
    }

    pub(super) fn update_bounds(&mut self, bounds: Bounds<Pixels>, _cx: &mut App) {
        self.bounds = bounds;
    }

    pub(super) fn block_ix_at(&self, content_y: Pixels) -> Option<usize> {
        if !self.scrollable {
            return None;
        }

        let origin = self.bounds.origin.y + self.scroll_offset().y;
        let count = self.list_state.item_count();
        let mut ix = self.list_state.logical_scroll_top().item_ix;
        while ix < count {
            let bounds = self.list_state.bounds_for_item(ix)?;
            if content_y < bounds.bottom() - origin {
                return Some(ix);
            }
            ix += 1;
        }

        count.checked_sub(1)
    }

    #[doc(hidden)]
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    #[doc(hidden)]
    pub fn list_state(&self) -> &ListState {
        &self.list_state
    }

    #[doc(hidden)]
    pub fn is_selecting(&self) -> bool {
        self.is_selecting
    }

    #[doc(hidden)]
    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub(super) fn has_view_selection(&self) -> bool {
        self.select_all
            || self.multi_click_selection.is_some()
            || self.selected_text_override.is_some()
    }

    pub(super) fn stop_auto_scroll(&mut self) {
        self.auto_scroll.stop();
    }

    pub(super) fn reset_selection(&mut self) {
        if self.reported_selection {
            self.mark_selection_for_report();
        }
        self.preserve_inline_selection = false;
        self.multi_click_selection = None;
        self.selected_text_override = None;
        self.select_all = false;
        self.is_selecting = false;
        self.auto_scroll.stop();
        self.parsed_content.document.clear_selection();
    }

    fn reset_selection_and_adapter(&mut self, cx: &mut App) {
        self.reset_selection();
        self.selection_adapter.set_local_selection(false, cx);
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.reset_selection_and_adapter(cx);
        cx.notify();
    }

    pub(super) fn scroll_offset(&self) -> Point<Pixels> {
        if self.scrollable {
            self.list_state.scroll_px_offset_for_scrollbar()
        } else {
            Point::default()
        }
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.multi_click_selection = None;
        self.selected_text_override = None;
        self.select_all = true;
        self.is_selecting = false;
        self.mark_selection_for_report();
        self.auto_scroll.stop();
        self.selection_adapter.set_local_selection(true, cx);
        cx.notify();
    }

    pub(crate) fn set_multi_click_selection(
        &mut self,
        pos: Point<Pixels>,
        kind: TextViewMultiClickKind,
        selected_text: String,
        (start, end): (Bounds<Pixels>, Bounds<Pixels>),
        cx: &mut App,
    ) {
        self.preserve_inline_selection = false;
        let scroll_offset = self.scroll_offset();
        let pos = pos - self.bounds.origin - scroll_offset;
        self.multi_click_selection = Some(TextViewMultiClickSelection {
            pos,
            kind,
            line_bounds: None,
        });
        self.selected_text_override = Some(selected_text);
        self.select_all = false;
        self.is_selecting = false;
        self.mark_selection_for_report();
        self.auto_scroll.stop();
        self.selection_adapter.set_local_selection(true, cx);
        let click_count = match kind {
            TextViewMultiClickKind::Word => 2,
            TextViewMultiClickKind::Paragraph | TextViewMultiClickKind::Line => 3,
        };
        self.selection_adapter
            .hold_multi_click(start, end, click_count, cx);
    }

    pub(super) fn end_multi_click_selection(&mut self, cx: &mut App) {
        if self.multi_click_selection.take().is_some() {
            self.selected_text_override = None;
            self.selection_adapter.set_local_selection(false, cx);
        }
    }

    pub(crate) fn set_multi_click_line(&mut self, rows: ParagraphRows, cx: &mut App) {
        let bounds = rows.bounds;
        self.set_multi_click_selection(
            bounds.center(),
            TextViewMultiClickKind::Line,
            String::new(),
            (
                caret_line_box(bounds.origin, rows.first_row_height),
                caret_line_box(
                    gpui::point(bounds.right(), bounds.bottom() - rows.last_row_height),
                    rows.last_row_height,
                ),
            ),
            cx,
        );
        self.selected_text_override = None;
        let offset = self.bounds.origin + self.scroll_offset();
        if let Some(selection) = self.multi_click_selection.as_mut() {
            selection.line_bounds = Some(Bounds::new(bounds.origin - offset, bounds.size));
        }
    }

    pub(super) fn set_auto_scroll(&mut self, delta: Option<Pixels>, cx: &mut Context<Self>) {
        self.auto_scroll.set(delta, cx, |delta, state, cx| {
            state.list_state.scroll_by(delta);
            cx.notify();
        });
    }

    pub(crate) fn selection_points(&self, cx: &App) -> Option<(Point<Pixels>, Point<Pixels>)> {
        if !self.selectable {
            return None;
        }
        self.selection_adapter.selection_points(cx)
    }

    pub(crate) fn painted_selection_points(
        &self,
        cx: &App,
    ) -> Option<(Point<Pixels>, Point<Pixels>)> {
        if !self.selectable {
            return None;
        }
        self.selection_adapter.painted_selection_points(cx)
    }

    pub(crate) fn has_selection(&self, cx: &App) -> bool {
        self.has_view_selection() || self.selection_points(cx).is_some()
    }

    pub(super) fn on_action_select_all(
        &mut self,
        _: &SelectAll,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.selectable {
            cx.propagate();
            return;
        }

        self.select_all(cx);
    }

    pub(crate) fn is_selectable(&self) -> bool {
        self.selectable
    }

    pub(crate) fn shows_text_cursor(&self) -> bool {
        self.hover_cursor.is_none() || self.is_selecting
    }

    pub(crate) fn is_all_selected(&self) -> bool {
        self.select_all
    }

    pub(super) fn set_selection_reporting(&mut self, enabled: bool) {
        let attached = enabled && !self.reports_selection;
        self.reports_selection = enabled;
        if attached {
            self.mark_selection_for_report();
        } else if !enabled {
            self.selection_report_pending = false;
            self.reported_selection = false;
        }
    }

    pub(super) fn mark_selection_for_report(&mut self) {
        self.selection_report_pending = self.reports_selection;
    }

    pub(super) fn take_selection_report(
        &mut self,
        cx: &App,
    ) -> Option<Option<super::text_view::TextViewSelection>> {
        if !std::mem::take(&mut self.selection_report_pending) {
            return None;
        }
        let selection = if self.selectable && !self.is_selecting {
            let copied = self.selection_adapter.selected_text(self, cx);
            let text = copied.trim();
            (!text.is_empty()).then(|| super::text_view::TextViewSelection {
                text: text.to_owned(),
                source_range: if self.committed_revision >= self.full_update_revision {
                    self.selected_source_range()
                } else {
                    None
                },
                position: if self.select_all {
                    None
                } else {
                    self.selection_points(cx)
                        .map(|(_, cursor)| cursor)
                        .or_else(|| self.multi_click_selection().map(|click| click.pos))
                },
            })
        } else {
            None
        };
        if selection.is_none() && !self.reported_selection {
            return None;
        }
        self.reported_selection = selection.is_some();
        Some(selection)
    }

    pub(crate) fn multi_click_selection(&self) -> Option<TextViewMultiClickSelection> {
        let scroll_offset = self.scroll_offset();
        self.multi_click_selection.map(|selection| {
            let pos = selection.pos + scroll_offset + self.bounds.origin;
            let line_bounds = selection.line_bounds.map(|bounds| {
                Bounds::new(
                    bounds.origin + scroll_offset + self.bounds.origin,
                    bounds.size,
                )
            });
            TextViewMultiClickSelection {
                pos,
                line_bounds,
                ..selection
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ParagraphRows {
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) first_row_height: Pixels,
    pub(crate) last_row_height: Pixels,
}

impl ParagraphRows {
    pub(crate) fn single(bounds: Bounds<Pixels>) -> Self {
        Self {
            bounds,
            first_row_height: bounds.size.height,
            last_row_height: bounds.size.height,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TextViewMultiClickSelection {
    pub(crate) pos: Point<Pixels>,
    pub(crate) kind: TextViewMultiClickKind,
    pub(crate) line_bounds: Option<Bounds<Pixels>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextViewMultiClickKind {
    Word,
    Paragraph,
    Line,
}

impl Render for TextViewState {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let typography = (window.text_style(), window.rem_size());
        let body_font_size = typography.0.font_size.to_pixels(typography.1);
        if self
            .layout_text_style
            .as_ref()
            .is_some_and(|previous| previous != &typography)
        {
            self.preserve_selection_for_reflow();
        }
        self.layout_text_style = Some(typography);
        let state = cx.entity();
        let node_cx = NodeContext {
            offset: self.parsed_content.node_cx.offset,
            link_refs: self.parsed_content.node_cx.link_refs.clone(),
            footnotes: Default::default(),
            style: self.text_view_style.clone(),
            code_block_actions: self.code_block_actions.clone(),
            code_block_highlighter: self.code_block_highlighter.clone(),
            table_actions: self.table_actions.clone(),
            link_click_handler: self.link_click_handler.clone(),
            link_hook: self.link_hook.clone(),
            task_toggle_handler: self.task_toggle_handler.clone(),
            image_source: self.image_source.clone(),
            markdown_extensions: self.markdown_extensions.clone(),
            body_font_size,
        };

        let content = v_flex()
            .w_full()
            .when(self.max_lines.is_none(), |this| this.h_full())
            .map(|this| match &self.parsed_error {
                None => this.child(self.parsed_content.document.render_root(
                    if self.scrollable {
                        Some(self.list_state.clone())
                    } else {
                        None
                    },
                    &node_cx,
                    window,
                    cx,
                )),
                Some(err) => this.child(
                    v_flex()
                        .gap_1()
                        .child("Failed to parse content")
                        .child(err.to_string()),
                ),
            })
            .on_prepaint(move |bounds, window, cx| {
                let (
                    size_changed,
                    selection_involves_view,
                    has_selection_snapshot,
                    is_selecting,
                    compatible_layout_update,
                    preserve_width_selection,
                ) = {
                    let state = state.read(cx);
                    let has_selection_snapshot = state.selection_adapter.has_selection_snapshot(cx);
                    let preserve_width_selection = !state.is_selecting
                        && state.bounds().size.width != bounds.size.width
                        && (has_selection_snapshot || state.has_view_selection());
                    (
                        state.bounds().size != bounds.size,
                        state.selection_adapter.is_part_of_window_selection(cx),
                        has_selection_snapshot,
                        state.is_selecting,
                        state.compatible_layout_update
                            || preserve_width_selection
                            || state.preserve_inline_selection,
                        preserve_width_selection,
                    )
                };
                let mut revision_changed = false;
                state.update(cx, |state, cx| {
                    revision_changed = state
                        .selection_adapter
                        .update_layout_revision(state.selection_revision, state.is_selecting);
                    if preserve_width_selection {
                        state.preserve_inline_selection = true;
                    }
                    state.update_bounds(bounds, cx);
                    state.compatible_layout_update = false;
                });
                if !is_selecting
                    && ((size_changed && selection_involves_view && !compatible_layout_update)
                        || (revision_changed && has_selection_snapshot))
                {
                    TextSelection::clear(window, cx);
                }
            });
        content
    }
}

#[derive(Clone, PartialEq, Default)]
pub(crate) struct ParsedContent {
    pub(crate) document: ParsedDocument,
    pub(crate) node_cx: node::NodeContext,
}

impl ParsedContent {
    fn detached_states(&self) -> Self {
        Self {
            document: self.document.detached_states(),
            node_cx: self.node_cx.clone(),
        }
    }
}

impl Drop for TextViewState {
    fn drop(&mut self) {
        if self.parsed_error.is_none()
            && self.committed_revision >= self.full_update_revision
            && self.parsed_content.document.source.as_ref() == self.text
        {
            cache_store(self.markdown_extensions.clone(), &self.parsed_content);
        }
    }
}

struct UpdateFuture {
    content: ParsedContent,
    rx: Pin<Box<Receiver<UpdateOptions>>>,
    tx_result: Sender<ParsedUpdate>,
}

impl UpdateFuture {
    fn new(
        rx: Receiver<UpdateOptions>,
        tx_result: Sender<ParsedUpdate>,
        content: ParsedContent,
    ) -> Self {
        Self {
            content,
            rx: Box::pin(rx),
            tx_result,
        }
    }
}

impl Future for UpdateFuture {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> Poll<Self::Output> {
        loop {
            match self.rx.as_mut().poll_next(cx) {
                Poll::Ready(Some(mut options)) => {
                    let hit_coalesce_budget =
                        merge_pending_options(&mut options, self.rx.as_ref().get_ref());

                    let res = parse_content(self.content.clone(), &options);
                    if let Ok(content) = &res {
                        self.content = content.clone();
                    }
                    _ = self.tx_result.try_send(ParsedUpdate::new(&options, res));
                    if hit_coalesce_budget {
                        cx.waker().wake_by_ref();
                        return Poll::Pending;
                    }
                    continue;
                }
                Poll::Ready(None) => return Poll::Ready(()),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

#[derive(Clone)]
struct UpdateOptions {
    revision: usize,
    pending_text: String,
    append: bool,
    mode: ParseMode,
    markdown_extensions: Arc<MarkdownExtensions>,
}

impl UpdateOptions {
    fn merge(&mut self, next: UpdateOptions) {
        if next.append {
            self.pending_text.push_str(&next.pending_text);
            self.revision = next.revision;
            if self.mode != ParseMode::Replace {
                self.mode = ParseMode::Compatible;
            }
        } else {
            *self = next;
        }
    }
}

struct ParsedUpdate {
    revision: usize,
    full_parse: bool,
    whole_append: bool,
    selection_compatible: bool,
    baseline_ack: bool,
    result: Result<ParsedContent, SharedString>,
}

impl ParsedUpdate {
    fn new(options: &UpdateOptions, result: Result<ParsedContent, SharedString>) -> Self {
        let whole_append = options.append
            && result
                .as_ref()
                .is_ok_and(|content| content.document.parses_whole());
        Self {
            revision: options.revision,
            full_parse: !options.append || whole_append,
            whole_append,
            selection_compatible: options.mode == ParseMode::Compatible,
            baseline_ack: options.mode == ParseMode::BaselineAck,
            result,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ParseMode {
    BaselineAck,
    Replace,
    Compatible,
}

fn merge_pending_options(options: &mut UpdateOptions, rx: &Receiver<UpdateOptions>) -> bool {
    let mut update_count = 1;

    while update_count < MAX_COALESCED_UPDATES_PER_PARSE {
        match rx.try_recv() {
            Ok(next_options) => {
                options.merge(next_options);
                update_count += 1;
            }
            Err(_) => return false,
        }
    }

    true
}

fn parse_content(
    mut content: ParsedContent,
    options: &UpdateOptions,
) -> Result<ParsedContent, SharedString> {
    let mut node_cx = NodeContext {
        markdown_extensions: options.markdown_extensions.clone(),
        ..NodeContext::default()
    };

    if options.append && content.document.parses_whole() {
        return parse_whole_append(content, options);
    }

    let last_span = options
        .append
        .then(|| {
            content
                .document
                .blocks
                .last()
                .and_then(|block| block.span())
        })
        .flatten();

    let mut source = String::new();
    if let Some(span) = last_span {
        node_cx.offset = span.start;
        source.push_str(&content.document.source[span.start..]);
        source.push_str(&options.pending_text);
    } else {
        if options.append {
            node_cx.offset = content.document.source.len();
        }
        source.push_str(&options.pending_text);
    }

    let new_document = format::markdown::parse(&source, &mut node_cx)?;

    if options.append {
        if new_document.parses_whole() {
            return parse_whole_append(content, options);
        }
        let blocks = Arc::make_mut(&mut content.document.blocks);
        if last_span.is_some() {
            blocks.pop();
        }
        blocks.extend(Arc::unwrap_or_clone(new_document.blocks));
        content.document.source =
            format!("{}{}", content.document.source, options.pending_text).into();
    } else {
        content.document = new_document;
    }

    Ok(content)
}

fn parse_whole_append(
    mut content: ParsedContent,
    options: &UpdateOptions,
) -> Result<ParsedContent, SharedString> {
    let mut node_cx = NodeContext {
        markdown_extensions: options.markdown_extensions.clone(),
        ..NodeContext::default()
    };
    let source = format!("{}{}", content.document.source, options.pending_text);
    let mut document = format::markdown::parse(&source, &mut node_cx)?;
    for (block, old) in Arc::make_mut(&mut document.blocks)
        .iter_mut()
        .zip(content.document.blocks.iter())
    {
        if block == old {
            *block = old.clone();
        }
    }
    content.document = document;
    Ok(content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::{input::Selection, text::inline::InlineState, text::node::BlockNode};

    fn tall_markdown() -> String {
        let mut text = String::from("```rust\nfn main() { println!(\"tall\"); }\n```\n\n");
        for line in 0..220 {
            use std::fmt::Write as _;
            let _ = writeln!(text, "paragraph {line} with enough words to matter.\n");
        }
        text
    }

    fn parsed(markdown: &str) -> ParsedContent {
        parse_content(
            ParsedContent::default(),
            &UpdateOptions {
                revision: 1,
                pending_text: markdown.to_string(),
                append: false,
                mode: ParseMode::Replace,
                markdown_extensions: Arc::default(),
            },
        )
        .expect("markdown parses")
    }

    fn paragraph_state(content: &ParsedContent) -> Arc<Mutex<InlineState>> {
        content
            .document
            .blocks
            .iter()
            .find_map(|block| match block {
                BlockNode::Paragraph(paragraph) => Some(paragraph.state.clone()),
                _ => None,
            })
            .expect("a paragraph")
    }

    #[test]
    fn cached_parses_detach_selection_and_hover_state_between_views() {
        let markdown = tall_markdown();
        assert!(markdown.len() > MAX_SYNC_FULL_REPLACE_BYTES);
        let source = parsed(&markdown);
        cache_store(Arc::default(), &source);

        let first = cache_lookup(&markdown, &MarkdownExtensions::default()).expect("first view");
        let second = cache_lookup(&markdown, &MarkdownExtensions::default()).expect("second view");
        assert_eq!(first.document.text(), source.document.text());

        let source_state = paragraph_state(&source);
        let first_state = paragraph_state(&first);
        let second_state = paragraph_state(&second);
        assert!(!Arc::ptr_eq(&first_state, &source_state));
        assert!(!Arc::ptr_eq(&first_state, &second_state));

        {
            let mut state = first_state.lock().expect("first state");
            state.selection = Some(Selection::new(0, 4));
            state.hovered_link = Some((0..4, gpui::red()));
        }
        let second = second_state.lock().expect("second state");
        assert_eq!(second.selection, None);
        assert_eq!(second.hovered_link, None);
    }
}

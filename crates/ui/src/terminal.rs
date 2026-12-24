use crate::terminal::events::{TerminalEvent, share_copy};
use crate::theme::{SpaceStep, TypeScale as _, space, terminal_color};
mod keys;
mod mouse;
mod pointer;

use std::sync::Arc;

use gpui::{
    App, AppContext as _, BorderStyle, Bounds, Context, Entity, EventEmitter, FocusHandle,
    Focusable, Font, FontStyle, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent,
    MouseButton, ParentElement as _, Pixels, Render, Role, ShapedLine, SharedString,
    StrikethroughStyle, Styled as _, Subscription, Task, TextAlign, TextRun, UnderlineStyle,
    Window, actions, canvas, div, fill, outline, point, px, size,
};
use kg_core::{Cell, Color, Grid, Weight, WorkspaceEvent};
use kg_domain::{Op, TERMINAL_COLS, TERMINAL_ROWS, TerminalColors, ThreadId, ThreadOp};
use kg_kit::component::ActiveTheme as _;

use crate::terminal::pointer::state::{Geometry, Pointer};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

actions!(
    terminal,
    [Paste, CopySelection, ScrollPageUp, ScrollPageDown]
);

pub(crate) const CONTEXT: &str = "Terminal";
// A window thinner than this keeps the program's size. The host shrinks the program to any size
// it is given, and growing back would not restore the lines that were cut.
const MIN_FIT_COLS: u16 = 20;
const MIN_FIT_ROWS: u16 = 5;

fn fits_program(cols: u16, rows: u16) -> bool {
    cols >= MIN_FIT_COLS && rows >= MIN_FIT_ROWS
}

fn is_new_fit(sent: Option<(u16, u16)>, cols: u16, rows: u16) -> bool {
    fits_program(cols, rows) && sent != Some((cols, rows))
}

struct Glyphs {
    grid: Arc<Grid>,
    font: Font,
    font_size: Pixels,
    terminal: TerminalColors,
    cell_width: Pixels,
    lines: Vec<Option<ShapedLine>>,
    text: String,
    styles: Vec<(usize, Style)>,
    text_runs: Vec<TextRun>,
}

impl Glyphs {
    fn new(
        grid: &Arc<Grid>,
        font: &Font,
        font_size: Pixels,
        terminal: TerminalColors,
        cell_width: Pixels,
    ) -> Self {
        Self {
            grid: Arc::clone(grid),
            font: font.clone(),
            font_size,
            terminal,
            cell_width,
            lines: vec![None; grid.lines.len()],
            text: String::new(),
            styles: Vec::new(),
            text_runs: Vec::new(),
        }
    }

    fn reuse(
        &mut self,
        grid: &Arc<Grid>,
        font: &Font,
        font_size: Pixels,
        terminal: &TerminalColors,
        cell_width: Pixels,
    ) {
        let same = Arc::ptr_eq(&self.grid, grid)
            && self.font_size == font_size
            && self.font == *font
            && self.terminal == *terminal
            && self.cell_width == cell_width;
        if same {
            return;
        }
        self.grid = Arc::clone(grid);
        self.font = font.clone();
        self.font_size = font_size;
        self.terminal = *terminal;
        self.cell_width = cell_width;
        self.lines.clear();
        self.lines.resize(grid.lines.len(), None);
    }
}

pub(crate) struct TerminalView {
    thread: ThreadId,
    terminal: Option<u32>,
    grid: Arc<Grid>,
    glyphs: Option<Glyphs>,
    size: Option<(u16, u16)>,
    font_size: u8,
    focus: FocusHandle,
    pointer: Pointer,
    _screens: Subscription,
    notice: Option<String>,
    held: Option<(String, async_channel::Sender<bool>)>,
    viewport: Option<(Pixels, Pixels)>,
    fit_font: u8,
    #[cfg(test)]
    reads: usize,
}

impl EventEmitter<TerminalEvent> for TerminalView {}

impl TerminalView {
    pub(crate) fn new(
        thread: ThreadId,
        terminal: Option<u32>,
        font_size: u8,
        cx: &mut Context<Self>,
    ) -> Self {
        let screens = crate::HostClient::global(cx).subscribe_workspace(cx, |this, event, cx| {
            if let WorkspaceEvent::Screen(id, terminal) = event
                && *id == this.thread
                && *terminal == this.terminal
            {
                this.refresh(cx);
            }
        });
        let mut this = Self {
            thread,
            terminal,
            grid: Arc::default(),
            glyphs: None,
            size: None,
            font_size,
            focus: cx.focus_handle(),
            pointer: Pointer {
                geometry: None,
                held: None,
                selecting: false,
                last: None,
                wheel: px(0.),
            },
            _screens: screens,
            notice: None,
            held: None,
            viewport: None,
            fit_font: font_size,
            #[cfg(test)]
            reads: 0,
        };
        this.refresh(cx);
        this
    }

    pub(crate) fn thread(&self) -> &ThreadId {
        &self.thread
    }

    pub(crate) fn set_font_size(&mut self, size: u8, cx: &mut Context<Self>) {
        if self.font_size != size {
            self.font_size = size;
            cx.notify();
        }
    }

    #[cfg(test)]
    pub(crate) fn focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    #[cfg(test)]
    pub(crate) fn fitted(&self) -> Option<(u16, u16)> {
        self.size
    }

    #[cfg(test)]
    pub(crate) fn grid(&self) -> &Grid {
        self.grid.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn reads(&self) -> usize {
        self.reads
    }

    #[cfg(all(test, unix))]
    pub(crate) fn holds_paste(&self) -> bool {
        self.held.is_some()
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        #[cfg(test)]
        {
            self.reads += 1;
        }
        let Some(grid) = crate::kagan::dispatch::grid(&self.thread, self.terminal, cx) else {
            return;
        };
        if !Arc::ptr_eq(&self.grid, &grid) {
            self.grid = grid;
            cx.notify();
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = keys::bytes(&event.keystroke, self.grid.app_cursor) {
            cx.stop_propagation();
            self.send(text, cx);
        }
    }

    fn paste_menu(
        &mut self,
        _: &kg_kit::component::input::Paste,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.paste(&Paste, window, cx);
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            Self::submit(self.paste_op(text), cx).detach();
            cx.emit(TerminalEvent::Typed);
        }
    }

    pub(crate) fn paste_after_fit(&mut self, text: String, cx: &mut Context<Self>) -> Task<bool> {
        let (sent, received) = async_channel::bounded(1);
        self.held = Some((text, sent));
        cx.notify();
        cx.background_spawn(async move { received.recv().await.unwrap_or(false) })
    }

    fn paste_op(&self, text: String) -> ThreadOp {
        ThreadOp::Paste {
            id: self.thread.clone(),
            text: Some(text),
            file: None,
            terminal: self.terminal,
        }
    }

    fn copy_menu(
        &mut self,
        _: &kg_kit::component::input::Copy,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy(&CopySelection, window, cx);
    }

    fn copy(&mut self, _: &CopySelection, _: &mut Window, cx: &mut Context<Self>) {
        let copied = crate::kagan::dispatch::send(
            Op::Thread(ThreadOp::Copy {
                id: self.thread.clone(),
                terminal: self.terminal,
            }),
            cx,
        );
        cx.spawn(async move |view, cx| share_copy(copied.await, &view, cx))
            .detach();
    }

    fn page_up(&mut self, _: &ScrollPageUp, _: &mut Window, cx: &mut Context<Self>) {
        self.scroll_page(true, cx);
    }

    fn page_down(&mut self, _: &ScrollPageDown, _: &mut Window, cx: &mut Context<Self>) {
        self.scroll_page(false, cx);
    }

    // A page keeps one line of the last one in view.
    fn scroll_page(&self, up: bool, cx: &mut Context<Self>) {
        let page = i32::try_from(self.grid.lines.len().max(2) - 1).unwrap_or(1);
        let lines = if up { page } else { -page };
        dispatch(
            ThreadOp::Scroll {
                id: self.thread.clone(),
                lines,
                terminal: self.terminal,
            },
            cx,
        );
    }

    fn send(&mut self, text: String, cx: &mut Context<Self>) {
        Self::submit(
            ThreadOp::Input {
                id: self.thread.clone(),
                text,
                terminal: self.terminal,
                attachments: Vec::new(),
            },
            cx,
        )
        .detach();
        cx.emit(TerminalEvent::Typed);
    }

    // Input and paste can be refused, for example by a program that has ended. The person is told why.
    fn submit(op: ThreadOp, cx: &mut Context<Self>) -> Task<bool> {
        let sent = crate::kagan::dispatch::send(Op::Thread(op), cx);
        cx.spawn(async move |view, cx| {
            let notice = sent.await.err().map(|error| error.to_string());
            let sent = notice.is_none();
            view.update(cx, |view, cx| {
                view.notice = notice;
                cx.notify();
            })
            .ok();
            sent
        })
    }

    #[cfg(test)]
    #[cfg(unix)]
    pub(crate) fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    // The last client fixes the size; chrome that changes only height waits for the window, font or columns.
    fn fit(&mut self, cols: u16, rows: u16, viewport: (Pixels, Pixels), cx: &mut Context<Self>) {
        let window = self.viewport != Some(viewport);
        self.viewport = Some(viewport);
        let font = self.fit_font != self.font_size;
        self.fit_font = self.font_size;
        let rows_only = self
            .size
            .is_some_and(|(old_cols, old_rows)| old_cols == cols && old_rows != rows);
        let resized =
            (is_new_fit(self.size, cols, rows) && (!rows_only || window || font)).then(|| {
                self.size = Some((cols, rows));
                let resize = ThreadOp::Resize {
                    id: self.thread.clone(),
                    cols,
                    rows,
                    terminal: self.terminal,
                };
                crate::kagan::dispatch::send(Op::Thread(resize), cx)
            });
        let Some((text, reply)) = self.held.take() else {
            if let Some(resized) = resized {
                resized.detach();
            }
            return;
        };
        // A program resized while it echoes a paste can draw the text at the old width.
        let paste = self.paste_op(text);
        cx.spawn(async move |view, cx| {
            if let Some(resized) = resized {
                _ = resized.await;
            }
            let Ok(sent) = view.update(cx, |_, cx| Self::submit(paste, cx)) else {
                return;
            };
            _ = reply.try_send(sent.await); // The paste's caller may have stopped waiting; then nothing reads it.
        })
        .detach();
    }

    // The canvas that paints the screen and sets the program's size to the room it has.
    fn screen(&self, view: Entity<Self>, cx: &mut Context<Self>) -> impl IntoElement {
        let grid = Arc::clone(&self.grid);
        let paint_view = view.clone();
        let focus = self.focus.clone();
        // An extra terminal closes when its shell ends, so it is live while it is shown.
        let live = self.terminal.is_some()
            || crate::HostClient::global(cx)
                .thread(&self.thread, cx)
                .is_some_and(|thread| thread.status.running());
        let font = crate::theme::mono_font(cx);
        let font_size = px(f32::from(self.font_size));
        div()
            .flex_1()
            .min_h_0()
            .pl(px(space(SpaceStep::Lg, cx)))
            .pr(px(space(SpaceStep::Lg, cx)))
            .pt(px(space(SpaceStep::Sm, cx)))
            .pb(px(space(SpaceStep::Sm, cx)))
            .child(
                div().id("terminal-grid").ui_container().size_full().child(
                    canvas(
                        move |bounds, window, cx| {
                            let cell = cell_size(&font, font_size, window);
                            let (cols, rows) = dimensions(bounds.size, cell);
                            view.update(cx, |view, cx| {
                                view.pointer.geometry = Some(Geometry {
                                    origin: bounds.origin,
                                    cell,
                                });
                                let viewport = window.viewport_size();
                                view.fit(cols, rows, (viewport.width, viewport.height), cx);
                            });
                            (font, cell)
                        },
                        move |bounds, (font, cell), window, cx| {
                            paint(&grid, bounds, cell, window, cx);
                            if draws_cursor(live, grid.cursor.is_some())
                                && let Some(cursor) = grid.cursor
                            {
                                let origin = bounds.origin
                                    + point(
                                        cell.width * steps(cursor.column),
                                        cell.height * steps(cursor.line),
                                    );
                                let bounds = Bounds::new(origin, cell);
                                let color = crate::theme::cursor_color(cx)
                                    .opacity(crate::design::alpha::CURSOR_REST);
                                window.paint_quad(
                                    if focus.is_focused(window) && window.is_window_active() {
                                        fill(bounds, color)
                                    } else {
                                        outline(bounds, color, BorderStyle::Solid)
                                    },
                                );
                            }
                            paint_view.update(cx, |terminal, cx| {
                                terminal.paint_glyphs(&grid, bounds, &font, cell, window, cx);
                            });
                        },
                    )
                    .size_full(),
                ),
            )
    }
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TerminalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        div()
            .id("terminal")
            .ui_observe_as(Facts {
                role: Role::Terminal,
                focus: Some(self.focus.clone()),
                ..Facts::button("Terminal")
            })
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .bg(crate::design::terminal_ground(cx))
            .flex()
            .flex_col()
            .on_key_down(cx.listener(Self::key_down))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::paste_menu))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::copy_menu))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::page_down))
            .on_any_mouse_down(cx.listener(Self::mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Middle, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Right, cx.listener(Self::mouse_up))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_scroll(cx.listener(Self::scrolled))
            .child(self.screen(view, cx))
            .children(self.notice.as_ref().map(|notice| {
                div()
                    .id("terminal-notice")
                    .ui_container()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .px(px(space(SpaceStep::Lg, cx)))
                    .py(px(space(SpaceStep::Sm, cx)))
                    .bg(cx.theme().muted)
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("Not sent: {notice}."))
            }))
    }
}

pub(super) fn dispatch(op: ThreadOp, cx: &mut App) {
    crate::kagan::dispatch::logged(Op::Thread(op), cx);
}

fn cell_size(font: &Font, font_size: Pixels, window: &Window) -> gpui::Size<Pixels> {
    let text = window.text_system();
    let advance = text
        .advance(text.resolve_font(font), font_size, 'm')
        .map(|advance| advance.width)
        .ok(); // No width: the font measures nothing, so the caller uses 0.6 em.
    cell_size_from(advance, font_size)
}

// A cell is one measured `m` wide. A font that measures nothing gets 0.6 em.
fn cell_size_from(advance: Option<Pixels>, font_size: Pixels) -> gpui::Size<Pixels> {
    let width = advance
        .filter(|width| *width > px(0.))
        .unwrap_or(font_size * 0.6);
    size(
        width,
        font_size * crate::design::geometry::shell::TERMINAL_LINE_HEIGHT,
    )
}

fn dimensions(area: gpui::Size<Pixels>, cell: gpui::Size<Pixels>) -> (u16, u16) {
    let fits = |length: Pixels, step: Pixels, max: u16| {
        (1..=max)
            .take_while(|count| step * f32::from(*count) <= length)
            .last()
            .unwrap_or(0)
    };
    (
        fits(area.width, cell.width, *TERMINAL_COLS.end()).max(*TERMINAL_COLS.start()),
        fits(area.height, cell.height, *TERMINAL_ROWS.end()).max(*TERMINAL_ROWS.start()),
    )
}

pub(super) fn steps(count: usize) -> f32 {
    f32::from(u16::try_from(count).unwrap_or(u16::MAX))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Style {
    fg: Color,
    weight: Weight,
    italic: bool,
    underline: bool,
    strikeout: bool,
}

impl Style {
    fn of(cell: &Cell) -> Self {
        Self {
            fg: cell.fg,
            weight: cell.weight,
            italic: cell.italic,
            underline: cell.underline,
            strikeout: cell.strikeout,
        }
    }
}

#[cfg(test)]
fn runs(line: &[Cell]) -> (String, Vec<(usize, Style)>) {
    let mut text = String::new();
    let mut styles = Vec::new();
    runs_into(line, &mut text, &mut styles);
    (text, styles)
}

fn runs_into(line: &[Cell], text: &mut String, styles: &mut Vec<(usize, Style)>) {
    text.clear();
    text.reserve(
        line.iter()
            .map(|cell| 1 + cell.zerowidth.len())
            .sum::<usize>(),
    );
    styles.clear();
    styles.reserve(line.len());
    for cell in line {
        let start = text.len();
        text.push(cell.c);
        for extra in cell.zerowidth.iter() {
            text.push(extra);
        }
        let len = text.len() - start;
        let style = Style::of(cell);
        match styles.last_mut() {
            Some((run, last)) if *last == style => *run += len,
            _ => styles.push((len, style)),
        }
    }
}

fn backgrounds(line: &[Cell]) -> Vec<(usize, usize, Color)> {
    let mut spans: Vec<(usize, usize, Color)> = Vec::new();
    for (column, cell) in line.iter().enumerate() {
        if cell.bg == Color::Background {
            continue;
        }
        match spans.last_mut() {
            Some((start, len, color)) if *color == cell.bg && *start + *len == column => {
                *len += 1;
            }
            _ => spans.push((column, 1, cell.bg)),
        }
    }
    spans
}

fn text_run(len: usize, style: Style, font: &Font, cx: &App) -> TextRun {
    let color = terminal_color(style.fg, cx);
    TextRun {
        len,
        font: Font {
            weight: if style.weight == Weight::Bold {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            },
            style: if style.italic {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
            ..font.clone()
        },
        color: if style.weight == Weight::Dim {
            color.opacity(crate::design::alpha::DIM_TEXT)
        } else {
            color
        },
        background_color: None,
        underline: style.underline.then_some(UnderlineStyle {
            thickness: px(crate::design::fixed::HAIRLINE),
            color: None,
            wavy: false,
        }),
        strikethrough: style.strikeout.then_some(StrikethroughStyle {
            thickness: px(crate::design::fixed::HAIRLINE),
            color: None,
        }),
    }
}

pub(crate) fn draws_cursor(live: bool, has_cursor: bool) -> bool {
    live && has_cursor
}

fn paint(
    grid: &Grid,
    bounds: Bounds<Pixels>,
    cell: gpui::Size<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let at = |line: usize, column: usize| {
        bounds.origin + point(cell.width * steps(column), cell.height * steps(line))
    };
    for (index, line) in grid.lines.iter().enumerate() {
        for (column, columns, color) in backgrounds(line) {
            let width = cell.width * steps(columns);
            let area = Bounds::new(at(index, column), size(width, cell.height));
            window.paint_quad(fill(area, terminal_color(color, cx)));
        }
    }
    for (index, columns) in &grid.selection {
        let width = cell.width * steps(columns.len());
        let area = Bounds::new(at(*index, columns.start), size(width, cell.height));
        window.paint_quad(fill(area, cx.theme().selection));
    }
}

impl TerminalView {
    fn paint_glyphs(
        &mut self,
        grid: &Arc<Grid>,
        bounds: Bounds<Pixels>,
        font: &Font,
        cell: gpui::Size<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let font_size = px(f32::from(self.font_size));
        let terminal = crate::theme::ThemeState::global(cx)
            .read(cx)
            .palette
            .terminal();
        let glyphs = self
            .glyphs
            .get_or_insert_with(|| Glyphs::new(grid, font, font_size, terminal, cell.width));
        glyphs.reuse(grid, font, font_size, &terminal, cell.width);
        let Glyphs {
            lines,
            text,
            styles,
            text_runs,
            ..
        } = glyphs;
        for (index, line) in grid.lines.iter().enumerate() {
            if lines[index].is_none() {
                runs_into(line, text, styles);
                text_runs.clear();
                text_runs.reserve(styles.len());
                text_runs.extend(
                    styles
                        .iter()
                        .map(|(len, style)| text_run(*len, *style, font, cx)),
                );
                let shaped = window.text_system().shape_line(
                    SharedString::from(text.as_str()),
                    font_size,
                    text_runs,
                    Some(cell.width),
                );
                lines[index] = Some(shaped);
            }
            let origin = bounds.origin + point(px(0.), cell.height * steps(index));
            let failed = lines[index].as_ref().is_some_and(|shaped| {
                shaped
                    .paint(origin, cell.height, TextAlign::Left, None, window, cx)
                    .is_err()
            });
            if failed {
                lines[index] = None;
            }
        }
    }
}

pub(super) mod events;
#[cfg(test)]
mod tests;

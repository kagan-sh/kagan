use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, DefiniteLength, Edges, ElementId, Entity, Hsla, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Rems, RenderOnce, Role, SharedString,
    StyleRefinement, Styled, TextAlign, Window, div, px, relative,
};

use super::InputState;
use super::state::{TextInputState, sync_focused_input_registry};
use crate::base::InputBase as BaseInput;
use crate::base::input::{InputContextMenuCapabilities, NativeMenu};
use crate::base::{LayoutDirection, LogicalStyledExt as _};
use crate::component::ThemeStyled as _;
use crate::component::button::{Button, ButtonVariants as _};
use crate::component::input::clear_button;
use crate::component::spinner::Spinner;
use crate::component::{ActiveTheme, Colorize, v_flex};
use crate::component::{IconName, Size};
use crate::component::{RoleOverride, Selectable, StyledExt, h_flex};
use crate::component::{Sizable, StyleSized};

fn accessibility_role(is_multi_line: bool, masked: bool, role: RoleOverride) -> Option<Role> {
    role.resolve(|| {
        if is_multi_line {
            Role::MultilineTextInput
        } else if masked {
            Role::PasswordInput
        } else {
            Role::TextInput
        }
    })
}

fn default_context_menu(
    menu: NativeMenu,
    capabilities: InputContextMenuCapabilities,
) -> NativeMenu {
    let enabled = !capabilities.is_disabled();
    let editable = enabled && !capabilities.is_readonly();
    menu.menu_with_disabled(
        "Cut",
        !(editable && capabilities.is_copyable()),
        Box::new(crate::base::input::Cut),
    )
    .menu_with_disabled(
        "Copy",
        !capabilities.is_copyable(),
        Box::new(crate::base::input::Copy),
    )
    .menu_with_disabled("Paste", !editable, Box::new(crate::base::input::Paste))
    .separator()
    .menu("Select All", Box::new(crate::base::input::SelectAll))
}

fn spelling_context_menu(
    mut menu: NativeMenu,
    misspelling: Option<&crate::base::input::Misspelling>,
) -> NativeMenu {
    let Some(misspelling) = misspelling else {
        return menu;
    };
    if misspelling.guesses.is_empty() {
        menu = menu.menu_with_disabled(
            "No Guesses Found",
            true,
            Box::new(crate::base::input::LearnSpelling),
        );
    }
    for guess in &misspelling.guesses {
        menu = menu.menu(
            guess.clone(),
            Box::new(crate::base::input::CorrectSpelling {
                replacement: guess.clone(),
            }),
        );
    }
    menu.separator()
        .menu(
            "Learn Spelling",
            Box::new(crate::base::input::LearnSpelling),
        )
        .separator()
}

/// Returns `(background, foreground)` colors for input-like components.
pub(crate) fn input_style(disabled: bool, cx: &App) -> (Hsla, Hsla) {
    if disabled {
        (
            cx.theme().input.mix_oklab(cx.theme().transparent, 0.8),
            cx.theme().muted_foreground,
        )
    } else {
        (cx.theme().input_background(), cx.theme().foreground)
    }
}

/// A text input element bind to an [`InputState`].
#[derive(IntoElement)]
pub struct Input {
    id: Option<ElementId>,
    state: TextInputState,
    style: StyleRefinement,
    size: Size,
    prefix: Option<AnyElement>,
    suffix: Option<AnyElement>,
    height: Option<DefiniteLength>,
    appearance: bool,
    cleanable: bool,
    mask_toggle: bool,
    disabled: bool,
    readonly: bool,
    bordered: bool,
    focus_bordered: bool,
    tab_index: isize,
    selected: bool,
    role: RoleOverride,
    accessibility_id: Option<SharedString>,
    aria_label: Option<SharedString>,

    /// An optional paste handler. If set, it is invoked with the clipboard item
    /// before the default text insertion. Return `true` if handled.
    paste_handler: Option<Rc<dyn Fn(&gpui::ClipboardItem, &mut Window, &mut App) -> bool>>,
}

impl Sizable for Input {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl Selectable for Input {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl crate::component::FocusableExt for Input {
    fn focus_ring(mut self, enabled: bool) -> Self {
        self.focus_bordered = enabled;
        self
    }

    fn is_focus_ring_enabled(&self) -> bool {
        self.focus_bordered
    }
}

impl Input {
    /// Sets the GPUI identity of the input frame. By default it uses the state entity ID.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Create a new [`Input`] element bind to the [`InputState`].
    pub fn new(state: &Entity<InputState>) -> Self {
        Self::with_state(state.clone().into())
    }

    /// Builds an input renderer around a state of any kind.
    ///
    /// `Textarea` renders through this. Application code uses
    /// [`Input::new`] or [`super::Textarea`].
    pub(crate) fn from_state(state: impl Into<TextInputState>) -> Self {
        Self::with_state(state.into())
    }

    fn with_state(state: TextInputState) -> Self {
        Self {
            id: None,
            state,
            size: Size::default(),
            style: StyleRefinement::default(),
            prefix: None,
            suffix: None,
            height: None,
            appearance: true,
            cleanable: false,
            mask_toggle: false,
            disabled: false,
            readonly: false,
            bordered: true,
            focus_bordered: true,
            tab_index: 0,
            selected: false,
            role: RoleOverride::default(),
            accessibility_id: None,
            aria_label: None,
            paste_handler: None,
        }
    }

    /// Set the developer-assigned identifier exposed to accessibility clients.
    pub fn accessibility_id(mut self, id: impl Into<SharedString>) -> Self {
        self.accessibility_id = Some(id.into());
        self
    }

    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    pub fn prefix(mut self, prefix: impl IntoElement) -> Self {
        self.prefix = Some(prefix.into_any_element());
        self
    }

    pub fn suffix(mut self, suffix: impl IntoElement) -> Self {
        self.suffix = Some(suffix.into_any_element());
        self
    }

    /// Set full height of the input (Multi-line only).
    pub fn h_full(mut self) -> Self {
        self.height = Some(relative(1.));
        self
    }

    /// Set height of the input (Multi-line only).
    pub fn h(mut self, height: impl Into<DefiniteLength>) -> Self {
        self.height = Some(height.into());
        self
    }

    /// Set the appearance of the input field, if false the input field will no border, background.
    pub fn appearance(mut self, appearance: bool) -> Self {
        self.appearance = appearance;
        self
    }

    /// Set the bordered for the input, default: true
    pub fn bordered(mut self, bordered: bool) -> Self {
        self.bordered = bordered;
        self
    }

    /// Set focus border for the input, default is true.
    pub fn focus_bordered(mut self, bordered: bool) -> Self {
        self.focus_bordered = bordered;
        self
    }

    /// Set whether to show the clear button when the input field is not empty, default is false.
    pub fn cleanable(mut self, cleanable: bool) -> Self {
        self.cleanable = cleanable;
        self
    }

    /// Set to enable toggle button for password mask state.
    pub fn mask_toggle(mut self) -> Self {
        self.mask_toggle = true;
        self
    }

    /// Override the accessible role for the input.
    ///
    /// If unset, the role is inferred from multi-line mode and content type.
    pub fn role(mut self, role: impl Into<RoleOverride>) -> Self {
        self.role = role.into();
        self
    }

    /// Set to disable the input field.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Set the input field to read-only, default is `false`.
    ///
    /// Unlike [`Self::disabled`], a read-only input keeps the normal appearance
    /// and still can be focused, selected and copied, it only rejects the changes
    /// made by the user.
    pub fn readonly(mut self, readonly: bool) -> Self {
        self.readonly = readonly;
        self
    }

    /// Set the tab index for the input, default is 0.
    pub fn tab_index(mut self, index: isize) -> Self {
        self.tab_index = index;
        self
    }

    /// Intercept paste payloads (images, files) before the default text insertion.
    ///
    /// The handler receives the clipboard item and returns whether it took the
    /// paste: `true` stops the `input::Paste` action so the input inserts
    /// nothing, `false` lets it reach the engine, which inserts
    /// `clipboard.text()` as today. Text stays in the `Rope`; images and
    /// copied files (`ClipboardEntry::Image`, `ClipboardEntry::ExternalPaths`)
    /// belong in app-owned state beside the input (e.g. `Attachment`s), never
    /// inside it.
    ///
    /// Known limit: on web `read_from_clipboard()` is `None`, so the handler
    /// is skipped there and the input inserts the plain text itself (a
    /// keyboard paste arrives through the platform input handler, a menu
    /// paste through the asynchronous clipboard read); image paste there
    /// needs `read_from_clipboard_async` and permission, out of scope here.
    pub fn on_paste(
        mut self,
        handler: impl Fn(&gpui::ClipboardItem, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.paste_handler = Some(Rc::new(handler));
        self
    }

    fn render_toggle_mask_button(state: &TextInputState, cx: &App) -> impl IntoElement {
        let masked = state.presentation(cx).is_masked();
        Button::new("toggle-mask")
            .icon(if masked {
                IconName::Eye
            } else {
                IconName::EyeOff
            })
            .accessibility_label(if masked {
                "Show password"
            } else {
                "Hide password"
            })
            .xsmall()
            .text()
            .tab_stop(false)
            .on_click({
                let state = state.clone();
                move |_, window, cx| state.toggle_masked(window, cx)
            })
    }

    /// This method must after the refine_style.
    fn render_text(input_state: TextInputState, _: &Window) -> impl IntoElement {
        v_flex().size_full().child(
            div()
                .relative()
                .flex_1()
                .child(input_state.into_any_element()),
        )
    }
}

impl Styled for Input {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// The text alignment of the start edge in the global layout direction.
fn start_text_align(cx: &App) -> TextAlign {
    if LayoutDirection::global(cx).is_rtl() {
        TextAlign::Right
    } else {
        TextAlign::Left
    }
}

impl RenderOnce for Input {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        const LINE_HEIGHT: Rems = Rems(1.25);
        // Unless the caller aligns the text, it starts on the start edge.
        let text_align = self
            .style
            .text
            .text_align
            .unwrap_or_else(|| start_text_align(cx));
        let state = self.state.clone();
        // Which kind of input this registers as follows from the state itself.
        sync_focused_input_registry(&state, window, cx);

        state.set_style(
            crate::base::input::InputStyle {
                muted_foreground: cx.theme().muted_foreground,
                selection: cx.theme().selection,
                caret: cx.theme().caret,
                error: cx.theme().danger,
                invisible: None,
            },
            cx,
        );
        let presentation = state.presentation(cx);
        state.set_paddings(
            if presentation.is_multi_line() {
                Edges {
                    top: self.size.input_py(),
                    right: self.size.input_px(),
                    bottom: self.size.input_py(),
                    left: self.size.input_px(),
                }
            } else {
                Edges::default()
            },
            cx,
        );
        state.set_disabled(self.disabled, cx);
        state.set_readonly(self.readonly, cx);
        state.set_text_align(text_align, cx);
        let misspelling = state.context_menu_misspelling();
        state.on_context_menu(
            Rc::new(move |_, capabilities, position, window, cx| {
                let misspelling = misspelling(cx);
                let menu = spelling_context_menu(NativeMenu::new(), misspelling.as_ref());
                let menu = default_context_menu(menu, capabilities);
                crate::component::menu::show_input_menu(menu, position, window, cx);
            }),
            cx,
        );
        // The engine ignores `Paste` on a read-only or disabled input; the hook
        // must not see a paste the input itself would refuse.
        let paste_handler = self
            .paste_handler
            .clone()
            .filter(|_| state.presentation(cx).is_editable());
        let presentation = state.presentation(cx);
        let disabled = self.disabled;
        let is_multi_line = presentation.is_multi_line();
        let accessibility_role =
            accessibility_role(is_multi_line, presentation.is_masked(), self.role);
        let frame_focus_handle = window
            .use_keyed_state(("input-frame-focus", state.entity_id()), cx, |_, cx| {
                cx.focus_handle()
            })
            .read(cx)
            .clone();
        let focused = !presentation.is_disabled()
            && (state.has_selection_focus(window, cx)
                || frame_focus_handle.contains_focused(window, cx));

        let gap_x = match self.size {
            Size::Small => px(4.),
            Size::Large => px(8.),
            _ => px(6.),
        };

        let (bg, _) = input_style(presentation.is_disabled(), cx);
        let bg = if presentation.is_disabled() {
            bg.opacity(0.5)
        } else {
            bg
        };
        let prefix = self.prefix;
        let suffix = self.suffix;
        let show_clear_button = self.cleanable
            && presentation.is_editable()
            && !presentation.is_loading()
            && state.text(cx).len() > 0
            && !presentation.is_multi_line();
        let has_suffix =
            suffix.is_some() || presentation.is_loading() || self.mask_toggle || show_clear_button;

        let placeholder = Some(presentation.placeholder().clone()).filter(|p| !p.is_empty());

        let aria_label = self.aria_label.or_else(|| placeholder.clone());
        state.set_accessibility(
            crate::base::input::InputAccessibility::new(accessibility_role)
                .with_label(aria_label)
                .with_placeholder(placeholder)
                .with_accessibility_id(self.accessibility_id),
            cx,
        );
        let id = self
            .id
            .unwrap_or_else(|| ("input", state.entity_id()).into());
        BaseInput::new(id)
            // The editor owns text semantics. Delegating `semantic_owner` keeps
            // this frame presentational while scoping addon controls, custom
            // IDs and focus styling without registering the editor's
            // FocusHandle a second time.
            .semantic_owner(state.entity_id())
            .focused(focused)
            .disabled(disabled)
            .track_focus(&frame_focus_handle)
            .when(!presentation.is_disabled(), |this| {
                let state = state.clone();
                this.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    // Forward frame-padding clicks to the inner text state when no
                    // prefix/suffix control already consumed the press, and prevent
                    // BaseInput::track_focus from reclaiming focus onto the outer frame.
                    if !window.default_prevented() {
                        if !state.presentation(cx).focus_handle().is_focused(window) {
                            state.focus(window, cx);
                        }
                        window.prevent_default();
                    }
                })
            })
            .on_mouse_down(MouseButton::Right, {
                let state = state.clone();
                move |_, window, cx| {
                    // The text element has already taken focus. Publish its state
                    // before an outer ContextMenu resolves the selection owner;
                    // render-time registration still names the previous input.
                    sync_focused_input_registry(&state, window, cx);
                }
            })
            .when(disabled, |this| {
                this.capture_any_mouse_down(|_, _, cx| cx.stop_propagation())
            })
            .styles(|styles| {
                styles.focused(|style| {
                    style.when(
                        self.appearance && self.bordered && self.focus_bordered,
                        |style| style.border_1().border_color(cx.theme().ring),
                    )
                })
            })
            .flex_row_dir(cx)
            .size_full()
            .line_height(LINE_HEIGHT)
            .when(!is_multi_line, |this| {
                this.input_px(self.size).input_py(self.size)
            })
            .input_h(self.size)
            .input_text_size(self.size)
            .items_center()
            .when(presentation.is_multi_line(), |this| {
                this.h_auto()
                    .when_some(self.height, |this, height| this.h(height))
            })
            .when(self.appearance, |this| {
                this.bg(bg)
                    .rounded(cx.theme().radius)
                    .when(self.bordered, |this| {
                        this.border_1().border_color(cx.theme().input)
                    })
            })
            .items_center()
            .gap(gap_x)
            // The text element paints in the color it inherits, and a host
            // other than `Root` may hand down none.
            .text_color(cx.theme().foreground)
            .refine_style(&self.style)
            .when(
                focused && self.appearance && self.bordered && self.focus_bordered,
                |this| this.focus_ring_style(window, cx),
            )
            .children(prefix.map(|p| {
                div()
                    .when(presentation.is_disabled(), |this| this.opacity(0.5))
                    .child(p)
            }))
            .when(presentation.is_multi_line(), |this| {
                this.child(Self::render_text(state.clone(), window))
            })
            .when(!presentation.is_multi_line(), |this| {
                this.child(state.clone().into_any_element())
            })
            .when(has_suffix, |this| {
                this.pe(self.size.input_px(), cx).child(
                    h_flex()
                        .flex_row_dir(cx)
                        .id("suffix")
                        .gap(gap_x)
                        .items_center()
                        .cursor_default()
                        .when(presentation.is_disabled(), |this| this.opacity(0.5))
                        .when(presentation.is_loading(), |this| {
                            this.child(Spinner::new().color(cx.theme().muted_foreground))
                        })
                        .when(self.mask_toggle, |this| {
                            this.child(Self::render_toggle_mask_button(&state, cx))
                        })
                        .when(show_clear_button, |this| {
                            this.child(clear_button(cx).on_click({
                                let state = state.clone();
                                move |_, window, cx| {
                                    state.clean(window, cx);
                                    state.focus(window, cx);
                                }
                            }))
                        })
                        .children(suffix),
                )
            })
            .relative()
            .when_some(paste_handler, |this, handler| {
                this.capture_action(move |_: &crate::base::input::Paste, window, cx| {
                    if let Some(clipboard) = cx.read_from_clipboard() {
                        if handler(&clipboard, window, cx) {
                            cx.stop_propagation();
                        }
                    }
                })
            })
            .render(window, cx)
    }
}

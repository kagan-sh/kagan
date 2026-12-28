mod a11y_disabled;
pub mod actions;
pub mod animation;
#[doc(hidden)]
pub mod async_util;
mod auto_scroll;
mod beyond_window;
pub mod component_traits;
mod element_ext;
mod event;
mod focus_trap;
mod geometry;
mod global_state;
mod index_path;
pub mod input;
mod layout_direction;
#[cfg(target_os = "macos")]
mod macos_accessibility;
pub mod motion;
mod observe;
mod popover;
mod popup;
mod positioner;
mod resizable;
mod root;
mod scrollable_mask;
mod scrollbar;
mod selectable_text;
mod state_style;
mod styled;
pub mod text;
mod text_boundary;
mod text_selection;
mod theme;
pub mod theme_tokens;
mod tooltip;
mod virtual_list;

#[doc(hidden)]
pub use a11y_disabled::A11yDisabledExt;
pub use auto_scroll::AutoScroll;
#[doc(hidden)]
pub use beyond_window::popups_beyond_window;
pub use beyond_window::set_popups_beyond_window;
pub use component_traits::FocusableExt;
pub use component_traits::{Disableable, Selectable};
pub use element_ext::ElementExt;
pub use event::{InteractiveElementExt, OngoingScrollExt};
pub use focus_trap::FocusTrapElement;
#[doc(hidden)]
pub use focus_trap::active_focus_trap;
pub use geometry::*;
pub use global_state::{DeferredPopover, GlobalState};
pub use index_path::IndexPath;
pub use input::{Input, InputBase, InputStyles, Textarea};
pub use layout_direction::{LayoutDirection, LogicalStyledExt};
#[cfg(target_os = "macos")]
#[doc(hidden)]
pub use macos_accessibility::install_window_hit_test_forwarder;
pub use motion::{
    Easing, EasingError, Interpolate, LinearStop, MotionStatus, MotionValue, Presence,
    PresencePhase, PresenceSample, ReducedMotion, Spring, SpringError, StepPosition, Transition,
    TransitionId, spring, transition, transition_with_status,
};
pub use observe::{ObservedElement, TestSupportExt};
pub use popover::{Popover, PopoverState};
pub use popup::{POPUP_PRIORITY, Popup, logical_anchor};
pub use positioner::{Align, Positioner, ResolvedPosition};
#[doc(hidden)]
pub use resizable::PANEL_MIN_SIZE;
pub use resizable::{
    HandleEdge, ResizablePanel, ResizablePanelEvent, ResizablePanelGroup, ResizableState,
    ResizeHandle, ResizeHandleContext, ResizeHandleRenderer, ResizeHandleState, h_resizable,
    resizable_panel, resize_handle, v_resizable,
};
pub use root::{Root, RootPlugin};
pub use scrollable_mask::{
    HorizontalScrollClaim, RoundedFrameCover, ScrollableMask, last_horizontal_scroll_claim,
};
pub use scrollbar::{
    Scrollbar, ScrollbarAxis, ScrollbarEntrance, ScrollbarHandle, ScrollbarMode, ScrollbarMotion,
    ScrollbarPlacement, ScrollbarStyles, ScrollbarThumbStyle, ScrollbarTrackStyle,
};
pub use selectable_text::SelectableText;
pub use state_style::StateStyle;
pub use styled::{RoleOverride, StyledExt, box_shadow, h_flex, v_flex};
pub use text::{
    MarkdownExtensions, MarkdownNode, MarkdownParseContext, SelectionFormat, TableData,
    TaskToggleEvent, TextView, TextViewDefaults, TextViewSelection, TextViewState, TextViewStyle,
    markdown_ast,
};
pub use text_selection::{
    TextSelection, TextSelectionContentKey, TextSelectionCoverage, TextSelectionEndpoint,
    TextSelectionEvent, TextSelectionHandle, TextSelectionLayer, TextSelectionProjection,
    TextSelectionRegistration, TextSelectionRun, TextSelectionScopeId, TextSelectionSnapshot,
    TextSelectionWindowPoints,
};
pub use theme::{ResizableTheme, ScrollbarTheme, Theme, ThemeAppearance};
pub use theme_tokens::{
    ColorTokens, RadiusTokens, SemanticThemeTokens, ShadowTokens, SpacingTokens, TextStyleToken,
    TypographyTokens,
};
pub use tooltip::{
    Tooltip, TooltipDefaults, TooltipOverlay, TooltipPositioner, TooltipRequest, TooltipTransition,
};
#[doc(hidden)]
pub use virtual_list::virtual_list;
pub use virtual_list::{VirtualList, VirtualListScrollHandle, h_virtual_list, v_virtual_list};

use gpui::App;

#[inline]
pub const fn is_mobile() -> bool {
    cfg!(any(target_os = "ios", target_os = "android"))
}

pub fn init(cx: &mut App) {
    let _ = Theme::global_mut(cx);
    GlobalState::init(cx);
    layout_direction::init(cx);
    focus_trap::init(cx);
    popover::init(cx);
    input::init(cx);
    text::init(cx);
    root::init(cx);
}

#[cfg(feature = "test-support")]
pub mod test_support;

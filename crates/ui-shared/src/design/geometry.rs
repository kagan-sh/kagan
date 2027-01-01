use gpui::{App, ElementId, FocusHandle, Window};

pub const ROW_ONE_LINE: f32 = 28.;
pub const ROW_TWO_LINE: f32 = 44.;

pub fn tab_stop(window: &mut Window, cx: &mut App, key: impl Into<ElementId>) -> FocusHandle {
    window
        .use_keyed_state(key, cx, |_, cx| cx.focus_handle().tab_stop(true))
        .read(cx)
        .clone()
}

pub fn control_label(text: impl Into<gpui::SharedString>, cx: &gpui::App) -> gpui::Div {
    use gpui::{ParentElement as _, Styled as _};
    gpui::div()
        .text_size(gpui::px(crate::theme::type_body(cx)))
        .child(text.into())
}

pub mod chat {
    pub const BODY_MAX: f32 = 240.;
    pub const FILE_CHIP_MAX: f32 = 280.;
    pub const EMBED_INSET: f32 = 16.;
    pub const LIVE_PREVIEW_INDENT: f32 = 28.;
    pub const TRANSCRIPT_ROW_INSET: f32 = 16.;
    pub const CODE_BLOCK_TOP: f32 = 36.;

    pub const ROW_LEAD: f32 = 16.;
    pub const SEAL_MARK: f32 = 14.;
    pub const RAIL_MARGIN: f32 = 10.;
    pub const RAIL_PAD: f32 = 13.;
    pub const NESTED_PAD: f32 = 12.;
    pub const SLOT_PAD: f32 = 12.;
    pub const SLOT_GAP: f32 = 6.;
    pub const BADGE_RADIUS: f32 = 4.;

    pub const RAIL_INSET: f32 = 22.;
    pub const RAIL_AIM: f32 = 12.;
    pub const RAIL_BAND: f32 = 20.;
    pub const RAIL_TICK: f32 = 6.;
    pub const RAIL_GAP: f32 = 8.;
    pub const RAIL_BAR: f32 = 8.;
    pub const SEARCH_BAR_INPUT_MAX: f32 = 320.;
}

pub mod composer {
    pub const COLUMN: f32 = 760.;
    pub const BRANCH_MAX: f32 = 240.;
    pub const PROJECT_CHIP_MAX: f32 = 180.;

    pub const MODE_MAX: f32 = 220.;
    pub const MODE_MENU_MAX: f32 = 320.;

    pub const OPTION_LIST_MAX: f32 = 240.;
    pub const OPTION_CARD_MAX: f32 = 560.;
    pub const OPTION_GUTTER: f32 = 16.;
    pub const OPTION_HEIGHT: f32 = 360.;

    pub const FILE_CARD_MIN: f32 = 120.;
    pub const FILE_CARD_MAX: f32 = 220.;

    pub const PICKER_ROW: f32 = 28.;
    pub const PICKER_ROWS: u8 = 10;
    pub const PICKER_LIST: f32 = PICKER_ROW * PICKER_ROWS as f32;
    pub const PICKER_HINT: f32 = 160.;

    const _: () = assert!(PICKER_LIST <= OPTION_HEIGHT);
}

pub mod forms {
    pub const CONFIRM_MIN_WIDTH: f32 = 80.;
    pub const ENV_NAME_WIDTH: f32 = 176.;
    pub const ENV_VALUE_WIDTH: f32 = 220.;
    pub const GUIDE_WIDTH: f32 = 460.;
    pub const GUIDE_STEP_NUMBER: f32 = 14.;
    pub const GUIDE_STEP_SLOT: f32 = 20.;
    pub const CUSTOM_ICON: f32 = 14.;
    pub const START_COLUMN_WIDTH: f32 = 560.;
    pub const SETUP_SCRIPT_MAX_HEIGHT: f32 = 260.;
    pub const SETTINGS_COLUMN_WIDTH: f32 = 632.;
    pub const FONT_MENU_WIDTH: f32 = 280.;
    pub const BRANCH_PREFIX_WIDTH: f32 = 220.;
    pub const THEME_CARD_HEIGHT: f32 = 72.;
    pub const THEME_SWATCH_SIZE: f32 = 14.;
    pub const THEME_SWATCH_RADIUS: f32 = 3.;
    pub const KEYMAP_MENU_WIDTH: f32 = 200.;
    pub const SETTINGS_SIDEBAR_WIDTH: f32 = 224.;
    #[cfg(feature = "desktop")]
    pub const PLUGIN_FIELD_WIDTH: f32 = 220.;
    #[cfg(feature = "desktop")]
    pub const PLUGIN_FIELD_HEIGHT: f32 = 28.;
    pub const SETTINGS_ROW_TITLE_FLOOR: f32 = 160.;
    pub const REMOTE_QR_SIZE: f32 = 216.;
}

pub mod pages {
    pub const TOAST_MAX_WIDTH: f32 = 380.;
    #[cfg(feature = "desktop")]
    pub const ACTIVITY_GAP: f32 = 6.;
    pub const ACTIVITY_INSTALL_MAX: f32 = 240.;
    pub const COMMAND_HEIGHT: f32 = 420.;
    pub const ACTIVITY_ROW: f32 = 28.;
    #[cfg(feature = "desktop")]
    pub const PLUGIN_ITEM_MAX: f32 = 200.;
    #[cfg(feature = "desktop")]
    pub const FOOTER_POPOVER_WIDTH: f32 = 268.;
    #[cfg(feature = "desktop")]
    pub const FOOTER_POPOVER_HEIGHT: f32 = 340.;
    pub const ASK_MENU_WIDTH: f32 = 360.;
    pub const SKILL_BODY_MAX_HEIGHT: f32 = 420.;
    const COMMAND_ROW_VERTICAL_INSET: f32 = 6.;
    pub const COMMAND_ROW_ONE_CONTENT: f32 =
        crate::design::ROW_ONE_LINE - 2. * COMMAND_ROW_VERTICAL_INSET;
    pub const COMMAND_ROW_TWO_CONTENT: f32 =
        crate::design::ROW_TWO_LINE - 2. * COMMAND_ROW_VERTICAL_INSET;
    pub const COMMAND_FOOTER_GAP: f32 = 6.;
}

pub mod review {
    pub const WINDOW_DEFAULT_WIDTH: f32 = 1120.;
    pub const WINDOW_DEFAULT_HEIGHT: f32 = 720.;
    #[cfg(feature = "desktop")]
    pub const DRAG_NUDGE: f32 = 8.;
    pub const WELCOME_BOTTOM_LIFT: f32 = 80.;
    pub const LINE_FADE_WIDTH: f32 = 24.;
    pub const ROW_HEIGHT_REMS: f32 = 1.125;
    pub const COMMENT_ROW_REMS: f32 = 1.75;
    pub const GUTTER_WIDTH: f32 = 60.;
    pub const SPLIT_INSET: f32 = 4.;
    pub const TREE_FOLDER_INSET: f32 = 8.;
    pub const TREE_CHEVRON_WIDTH: f32 = 12.;
    pub const TREE_ROW_GAP: f32 = 4.;
    pub const TREE_FILE_INSET: f32 = TREE_FOLDER_INSET + TREE_CHEVRON_WIDTH + TREE_ROW_GAP;
    pub const TREE_DEPTH_STEP: f32 = 14.;
    pub const TREE_WIDTH: f32 = 224.;
}

pub mod shell {
    pub const MIN_HEIGHT: f32 = 360.;
    #[cfg(feature = "desktop")]
    pub const HEADER_COMMAND_MAX_W: f32 = 120.;
    pub const HEADER_TITLE_MIN_W: f32 = 56.;
    pub const HEADER_PLACE_MIN_W: f32 = 40.;
    pub const SIDEBAR_ROW_MIN_W: f32 = 40.;

    pub const LEFT_DEFAULT: f32 = 256.;
    pub const CENTER_MIN: f32 = 480.;
    /// The page's inset and the 1-point edge of its surface, on each side of the work column.
    pub const PAGE_EDGE: f32 = crate::design::fixed::PAGE_INSET + 1.;
    /// The centre panel holds the 480-point work column with the page's edges either side.
    pub const CENTER_PANEL_MIN: f32 = CENTER_MIN + 2. * PAGE_EDGE;
    /// The right-hand rail is 48 points wide when collapsed or in Full screen.
    pub const RAIL_WIDTH: f32 = 48.;
    pub const RESIZE_EPSILON: f32 = 0.5;
    pub const RIGHT_DEFAULT_WIDTH: f32 = 280.;
    pub const RIGHT_TAB_INSET: f32 = 4.;
    /// Horizontal padding inside a right-panel tab: both sides of its label.
    pub const RIGHT_TAB_PAD: f32 = RIGHT_TAB_INSET * 2.;
    /// Room the tab's close button takes, with its gap and trailing padding.
    pub const RIGHT_TAB_CLOSE: f32 = 28.;
    /// Buffer before a tab is considered too wide for the row.
    pub const RIGHT_TAB_SLACK: f32 = 0.;
    #[cfg(feature = "desktop")]
    pub const BROWSER_ADDRESS_WIDE: f32 = 340.;

    pub const FAILED_WIDTH: f32 = 440.;
    pub const FAILED_HEIGHT: f32 = 240.;
    /// The corner of kagan-app-icon.svg: rx 229 on a 1024 side.
    pub const ABOUT_ICON_RADIUS: f32 = 229. / 1024.;
    pub const ABOUT_LINKS_MT: f32 = 20.;
    pub const TERMINAL_LINE_HEIGHT: f32 = 1.3;
}

pub mod update {
    pub const MODAL_WIDTH: f32 = 460.;
    pub const NOTES_MAX_HEIGHT: f32 = 260.;
}

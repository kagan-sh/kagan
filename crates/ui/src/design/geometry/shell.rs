pub(crate) const MIN_HEIGHT: f32 = 360.;
#[cfg(feature = "desktop")]
pub(crate) const HEADER_COMMAND_MAX_W: f32 = 120.;
pub(crate) const HEADER_TITLE_MIN_W: f32 = 56.;
pub(crate) const HEADER_PLACE_MIN_W: f32 = 40.;
pub(crate) const SIDEBAR_ROW_MIN_W: f32 = 40.;

pub(crate) const LEFT_DEFAULT: f32 = 256.;
pub(crate) const CENTER_MIN: f32 = 480.;
/// The page's inset and the 1-point edge of its surface, on each side of the work column.
pub(crate) const PAGE_EDGE: f32 = crate::design::fixed::PAGE_INSET + 1.;
/// The centre panel holds the 480-point work column with the page's edges either side.
pub(crate) const CENTER_PANEL_MIN: f32 = CENTER_MIN + 2. * PAGE_EDGE;
/// The right-hand rail is 48 points wide when collapsed or in Full screen.
pub(crate) const RAIL_WIDTH: f32 = 48.;
pub(crate) const RESIZE_EPSILON: f32 = 0.5;
pub(crate) const RIGHT_DEFAULT_WIDTH: f32 = 280.;
pub(crate) const RIGHT_TAB_INSET: f32 = 4.;
/// Horizontal padding inside a right-panel tab: both sides of its label.
pub(crate) const RIGHT_TAB_PAD: f32 = RIGHT_TAB_INSET * 2.;
/// Room the tab's close button takes, with its gap and trailing padding.
pub(crate) const RIGHT_TAB_CLOSE: f32 = 28.;
/// Buffer before a tab is considered too wide for the row.
pub(crate) const RIGHT_TAB_SLACK: f32 = 0.;
#[cfg(feature = "desktop")]
pub(crate) const BROWSER_ADDRESS_WIDE: f32 = 340.;

pub(crate) const FAILED_WIDTH: f32 = 440.;
pub(crate) const FAILED_HEIGHT: f32 = 240.;
/// The corner of kagan-app-icon.svg: rx 229 on a 1024 side.
pub(crate) const ABOUT_ICON_RADIUS: f32 = 229. / 1024.;
pub(crate) const ABOUT_TRAFFIC_LIGHT_INSET: f32 = 9.;
pub(crate) const TRAFFIC_LIGHT_X: f32 = 16.;
pub(crate) const TRAFFIC_LIGHT_Y: f32 = 20.;
pub(crate) const ABOUT_LINKS_MT: f32 = 20.;
pub(crate) const TERMINAL_LINE_HEIGHT: f32 = 1.3;

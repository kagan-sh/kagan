pub(crate) const COLUMN: f32 = 760.;
pub(crate) const BRANCH_MAX: f32 = 240.;
pub(crate) const PROJECT_CHIP_MAX: f32 = 180.;

pub(crate) const MODE_MAX: f32 = 220.;
pub(crate) const MODE_MENU_MAX: f32 = 320.;

pub(crate) const OPTION_LIST_MAX: f32 = 240.;
pub(crate) const OPTION_CARD_MAX: f32 = 560.;
pub(crate) const OPTION_GUTTER: f32 = 16.;
pub(crate) const OPTION_HEIGHT: f32 = 360.;

pub(crate) const FILE_CARD_MIN: f32 = 120.;
pub(crate) const FILE_CARD_MAX: f32 = 220.;

pub(crate) const PICKER_ROW: f32 = 28.;
pub(crate) const PICKER_ROWS: u8 = 10;
pub(crate) const PICKER_LIST: f32 = PICKER_ROW * PICKER_ROWS as f32;
pub(crate) const PICKER_HINT: f32 = 160.;

const _: () = assert!(PICKER_LIST <= OPTION_HEIGHT);

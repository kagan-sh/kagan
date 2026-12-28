pub struct InputMode;

pub struct TextareaMode;

mod sealed {
    pub trait Sealed {}
}

pub trait InputModeKind: sealed::Sealed + Sized + 'static {
    const MULTI_LINE: bool;
}

impl sealed::Sealed for InputMode {}
impl sealed::Sealed for TextareaMode {}

impl InputModeKind for InputMode {
    const MULTI_LINE: bool = false;
}

impl InputModeKind for TextareaMode {
    const MULTI_LINE: bool = true;
}

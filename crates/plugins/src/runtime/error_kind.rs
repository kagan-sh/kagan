use crate::module::HostError;

pub(crate) const UNLOADED: &str = "the plugin was unloaded";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HostErrorKind {
    Unloaded,
    Invalid,
    NotGranted,
    PortNotDeclared,
    PortBusy,
    ProgramRunning,
}

impl HostErrorKind {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Unloaded => "unloaded",
            Self::Invalid => "invalid",
            Self::NotGranted => "not-granted",
            Self::PortNotDeclared => "port-not-declared",
            Self::PortBusy => "port-busy",
            Self::ProgramRunning => "program-running",
        }
    }

    pub(crate) fn error(self, message: impl Into<String>) -> HostError {
        HostError::new(message).with_kind(self.as_str())
    }
}

pub(crate) fn unloaded() -> HostError {
    HostErrorKind::Unloaded.error(UNLOADED)
}

pub(in crate::kagan::chat) struct Shown {
    pub(in crate::kagan::chat) turn: Turn,
    pub(in crate::kagan::chat) ready: bool,
    pub(in crate::kagan::chat) focused: bool,
    pub(in crate::kagan::chat) archived: bool,
}

#[derive(Clone, Copy)]
pub(in crate::kagan::chat) enum Turn {
    Waiting,
    Answering,
    Stopped,
}

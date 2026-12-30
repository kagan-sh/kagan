mod child;
mod inner {
    pub(crate) struct Token(pub(crate) u8);
}

pub(crate) use inner::Token;

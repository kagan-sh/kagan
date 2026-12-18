pub(crate) struct Names {
    exact: Vec<Vec<u16>>,
    folded: Vec<String>,
}

impl Names {
    pub(crate) fn new(names: impl IntoIterator<Item = Vec<u16>>) -> Self {
        let exact: Vec<Vec<u16>> = names.into_iter().collect();
        let folded = exact
            .iter()
            .map(|units| fold(units.iter().copied()).collect())
            .collect();
        Self { exact, folded }
    }

    pub(crate) fn matches(&self, raw: &[u8]) -> bool {
        let units = || {
            raw.as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
        };
        if self
            .exact
            .iter()
            .any(|name| name.iter().copied().eq(units()))
        {
            return true;
        }
        self.folded
            .iter()
            .any(|name| fold(units()).eq(name.chars()))
    }
}

fn fold(units: impl Iterator<Item = u16>) -> impl Iterator<Item = char> {
    char::decode_utf16(units)
        .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
        .flat_map(char::to_lowercase)
}

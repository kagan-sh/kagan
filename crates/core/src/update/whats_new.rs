/// Release notes cached from the manifest for a version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WhatsNew {
    pub version: String,
    pub markdown: String,
}

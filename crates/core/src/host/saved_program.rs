use std::path::{Path, PathBuf};

use kg_domain::OpError;

use crate::host::database::Result;

pub(crate) fn validate_icon(path: &Path) -> Result<PathBuf> {
    read_validated_icon(path).map(|(canonical, _)| canonical)
}

pub(crate) fn read_validated_icon(path: &Path) -> Result<(PathBuf, Vec<u8>)> {
    if path.as_os_str().is_empty() || !path.is_absolute() {
        return Err(OpError::Invalid("icon path must be absolute".into()));
    }
    let canonical =
        dunce::canonicalize(path).map_err(|_| OpError::Invalid("icon file is missing".into()))?;
    let bytes =
        kg_domain::svg::load(&canonical).map_err(|error| OpError::Invalid(error.to_string()))?;
    Ok((canonical, bytes))
}

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error("{what} {id} not found")]
    NotFound { what: &'static str, id: String },
    #[error("{0}")]
    Conflict(String),
    #[error(
        "this data directory was written by a newer kagan (schema version {found}; this build understands {understood}). Nothing was changed. Open it with that newer kagan, or set KG_DATA_DIR to a different folder"
    )]
    Future { found: i64, understood: i64 },
    #[error(
        "{} is not a kagan database, so kagan did not open it. Nothing was changed. Move it out of that folder, or set KG_DATA_DIR to a different folder",
        path.display()
    )]
    Foreign { path: PathBuf },
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

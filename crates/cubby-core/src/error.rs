use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("trash error: {0}")]
    Trash(#[from] trash::Error),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0} is not inside an input folder; Cubby only moves files from Downloads/Desktop")]
    NotInInputFolder(PathBuf),
    #[error("destination {0} is not a folder")]
    DestNotADir(PathBuf),
    #[error("nothing to undo")]
    NothingToUndo,
    #[error("cannot undo: {0} is missing")]
    UndoSourceMissing(PathBuf),
    #[error("cannot undo: {0} is no longer in the trash")]
    NotInTrash(PathBuf),
    #[error("cannot undo: {0} already exists")]
    UndoTargetTaken(PathBuf),
    #[error("invalid config: {0}")]
    Config(String),
}

pub type Result<T> = std::result::Result<T, Error>;

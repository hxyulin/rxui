//! Stands in for the socket on systems that have no windows yet.
use super::protocol::Failure;
use serde_json::Value;
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

type Handler = dyn Fn(&[u8]) -> Result<(Value, Vec<u8>), Failure> + Send + Sync;

pub(super) struct Server;
impl Server {
    pub(super) fn start(_: &Path, _: Arc<Handler>) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }
    pub(super) fn path(&self) -> &Path {
        Path::new("")
    }
}
pub(super) fn private_directory() -> io::Result<PathBuf> {
    Err(io::ErrorKind::Unsupported.into())
}

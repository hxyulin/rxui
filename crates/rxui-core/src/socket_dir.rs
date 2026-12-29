//! Short, per-user paths for Unix sockets shared between processes.
use std::{
    fs::{self, DirBuilder},
    io,
    os::unix::{
        fs::{DirBuilderExt, MetadataExt},
        net::UnixStream,
    },
    path::{Path, PathBuf},
};

/// `/tmp/rxui-<user id>`, made if it is missing. The path does not depend on the
/// environment, so the command finds it from any shell, and it is short enough for a
/// socket address.
pub(crate) fn private_directory() -> io::Result<PathBuf> {
    let user = user()?;
    let parent = fs::metadata("/tmp")?;
    if parent.mode() & 0o002 != 0 && parent.mode() & 0o1000 == 0 {
        return Err(io::Error::other("other users can replace files in /tmp"));
    }
    let directory = PathBuf::from(format!("/tmp/rxui-{user}"));
    make_private(&directory, user)?;
    Ok(directory)
}
/// The effective user of this process, who owns what it opens.
pub(crate) fn user() -> io::Result<u32> {
    let (socket, _) = UnixStream::pair()?;
    Ok(fs::File::from(std::os::fd::OwnedFd::from(socket))
        .metadata()?
        .uid())
}
pub(crate) fn make_private(directory: &Path, user: u32) -> io::Result<()> {
    match DirBuilder::new().mode(0o700).create(directory) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
        _ => {}
    }
    // Somebody else may have made it. A link is not followed.
    let data = fs::symlink_metadata(directory)?;
    if !data.is_dir() || data.uid() != user || data.mode() & 0o077 != 0 {
        return Err(io::Error::other(format!(
            "{} must be a directory that only you can enter (mode 700)",
            directory.display()
        )));
    }
    Ok(())
}

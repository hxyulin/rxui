//! Notices edits by looking at the files again and again.
//!
//! The files are known and few: looking at a thousand takes about a millisecond. This
//! needs no system service, sees files that an editor replaces, and never looks at build
//! output.
use super::{app::App, wrapper::hash};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

const PAUSE: Duration = Duration::from_millis(50);
/// An editor or formatter may write several files, or one twice.
const SETTLE: Duration = Duration::from_millis(20);
/// Looks without the file after which it counts as deleted. Some editors delete a file
/// before they write the new one.
const GONE: u32 = 20;

#[derive(Default)]
pub(super) struct Watch {
    files: BTreeMap<PathBuf, Known>,
    /// Directories that can get new source files.
    directories: BTreeMap<PathBuf, Option<Stamp>>,
    /// When the current build started.
    since: Option<SystemTime>,
}
/// Modification time in seconds and nanoseconds, size, and file number.
type Stamp = (i64, i64, u64, u64);
#[derive(Default)]
struct Known {
    stamp: Option<Stamp>,
    content: Option<u64>,
    missing: u32,
}
fn stamp(path: &Path) -> Option<Stamp> {
    let data = fs::metadata(path).ok()?;
    Some((data.mtime(), data.mtime_nsec(), data.size(), data.ino()))
}
impl Known {
    fn read(path: &Path) -> Self {
        Self {
            stamp: stamp(path),
            content: fs::read(path).ok().map(|bytes| hash(&bytes)),
            missing: 0,
        }
    }
    /// Whether the content is another one than before.
    fn changed(&mut self, path: &Path) -> bool {
        let now = stamp(path);
        if now.is_none() && self.content.is_some() {
            self.missing += 1;
            if self.missing < GONE {
                return false;
            }
        } else if now == self.stamp {
            return false;
        }
        let new = Self::read(path);
        let changed = new.content != self.content;
        *self = new;
        changed
    }
}
impl Watch {
    /// Takes the files as they are now. A build that starts next reads the same.
    pub(super) fn start(&mut self, files: impl IntoIterator<Item = PathBuf>) {
        self.begin();
        self.files
            .extend(files.into_iter().map(|file| (file, Known::default())));
        for (path, known) in &mut self.files {
            *known = Known::read(path);
        }
    }
    /// Takes a file as it is now, because the build itself writes it.
    pub(super) fn accept(&mut self, path: &Path) {
        if let Some(known) = self.files.get_mut(path) {
            *known = Known::read(path);
        }
    }
    /// Notes that a build starts.
    pub(super) fn begin(&mut self) {
        self.since = Some(SystemTime::now());
    }
    /// Adds files that a build has read. One that changed since the build started counts
    /// as an edit.
    pub(super) fn extend(&mut self, files: impl IntoIterator<Item = PathBuf>) {
        for path in files {
            if self.files.contains_key(&path) {
                continue;
            }
            let modified = fs::metadata(&path).and_then(|data| data.modified()).ok();
            let known = if modified > self.since {
                Known::default()
            } else {
                Known::read(&path)
            };
            self.files.insert(path, known);
        }
    }
    /// Also notices source files that no crate uses yet.
    pub(super) fn follow_sources<'a>(&mut self, packages: impl IntoIterator<Item = &'a Path>) {
        let mut open: Vec<_> = packages.into_iter().map(Path::to_owned).collect();
        while let Some(directory) = open.pop() {
            if self.directories.contains_key(&directory) {
                continue;
            }
            let (sources, inner) = list(&directory);
            for source in sources {
                self.files
                    .entry(source)
                    .or_insert_with_key(|path| Known::read(path));
            }
            open.extend(inner);
            let stamp = stamp(&directory);
            self.directories.insert(directory, stamp);
        }
    }
    /// Files with new content since the last call.
    fn look(&mut self) -> Vec<PathBuf> {
        let mut changed = Vec::new();
        for (path, known) in &mut self.files {
            if known.changed(path) {
                changed.push(path.clone());
            }
        }
        let mut new = Vec::new();
        for (path, known) in &mut self.directories {
            let now = stamp(path);
            if now != *known {
                *known = now;
                new.push(path.clone());
            }
        }
        for directory in new {
            let (sources, inner) = list(&directory);
            for source in sources {
                if !self.files.contains_key(&source) {
                    self.files.insert(source.clone(), Known::read(&source));
                    changed.push(source);
                }
            }
            for inner in inner {
                // No stamp, so that the next look lists it.
                self.directories.entry(inner).or_insert(None);
            }
        }
        changed
    }
    /// Waits for edits and returns the files once they rest. Returns nothing when the
    /// application ends first.
    pub(super) fn wait(&mut self, mut app: Option<&mut App>) -> Vec<PathBuf> {
        let mut changed = BTreeSet::new();
        loop {
            let start = Instant::now();
            let new = self.look();
            if new.is_empty() && !changed.is_empty() {
                return changed.into_iter().collect();
            }
            changed.extend(new);
            if changed.is_empty() && app.as_mut().is_some_and(|app| app.ended().is_some()) {
                return Vec::new();
            }
            let pause = if changed.is_empty() { PAUSE } else { SETTLE };
            // At most a tenth of one processor, however many files there are.
            std::thread::sleep(pause.max(start.elapsed() * 9));
        }
    }
}
/// Source files and directories in a directory, without build output and hidden ones.
fn list(directory: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut sources, mut inner) = (Vec::new(), Vec::new());
    for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
        let path = entry.path();
        let hidden = entry.file_name().as_encoded_bytes().starts_with(b".");
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        // Cargo marks its output directories with this file.
        if kind.is_dir() && !hidden && !path.join("CACHEDIR.TAG").exists() {
            inner.push(path);
        } else if kind.is_file() && path.extension().is_some_and(|extension| extension == "rs") {
            sources.push(path);
        }
    }
    (sources, inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Directory(PathBuf);
    impl Directory {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("rxui-{name}-{}", std::process::id()));
            fs::create_dir_all(path.join("src")).unwrap();
            Self(path)
        }
        fn write(&self, name: &str, content: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, content).unwrap();
            path
        }
    }
    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn only_new_content_is_an_edit() {
        let directory = Directory::new("watch-content");
        let file = directory.write("src/main.rs", "one");
        let mut watch = Watch::default();
        watch.start([file.clone()]);
        assert!(watch.look().is_empty());
        directory.write("src/main.rs", "one");
        assert!(watch.look().is_empty());
        directory.write("src/main.rs", "three");
        assert_eq!(watch.look(), [file]);
        assert!(watch.look().is_empty());
    }
    #[test]
    fn a_file_that_an_editor_replaces_is_one_edit() {
        let directory = Directory::new("watch-rename");
        let file = directory.write("src/main.rs", "one");
        let mut watch = Watch::default();
        watch.start([file.clone()]);
        fs::rename(&file, directory.0.join("src/main.rs~")).unwrap();
        assert!(watch.look().is_empty());
        let new = directory.write("src/.main.swp", "two");
        fs::rename(new, &file).unwrap();
        assert_eq!(watch.look(), std::slice::from_ref(&file));
        fs::remove_file(&file).unwrap();
        let looks = (0..2 * GONE).filter(|_| !watch.look().is_empty());
        assert_eq!(looks.count(), 1);
    }
    #[test]
    fn new_sources_are_noticed_and_build_output_is_not() {
        let directory = Directory::new("watch-new");
        directory.write("src/main.rs", "");
        fs::create_dir(directory.0.join("out")).unwrap();
        directory.write("out/CACHEDIR.TAG", "");
        let mut watch = Watch::default();
        watch.follow_sources([directory.0.as_path()]);
        directory.write("out/generated.rs", "");
        directory.write("src/notes.txt", "");
        assert!(watch.look().is_empty());
        let new = directory.write("src/new.rs", "");
        assert_eq!(watch.look(), [new]);
        fs::create_dir(directory.0.join("src/deep")).unwrap();
        let deep = directory.write("src/deep/mod.rs", "");
        let found: Vec<_> = (0..3).flat_map(|_| watch.look()).collect();
        assert_eq!(found, [deep]);
    }
    #[test]
    fn an_edit_during_the_build_counts() {
        let directory = Directory::new("watch-build");
        let old = directory.write("src/old.rs", "");
        std::thread::sleep(Duration::from_millis(5));
        let mut watch = Watch::default();
        watch.start([]);
        std::thread::sleep(Duration::from_millis(5));
        let edited = directory.write("src/edited.rs", "x");
        watch.extend([old, edited.clone()]);
        assert_eq!(watch.look(), [edited]);
    }
}

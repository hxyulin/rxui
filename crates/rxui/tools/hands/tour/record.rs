//! The file with the answers and with what the program saw.
use std::{
    cell::RefCell,
    fmt::Display,
    fs::{File, OpenOptions},
    io::{self, Write as _},
    path::PathBuf,
};

/// Gaps between frames that are longer belong to a pause.
const PAUSE: f64 = 0.1;

/// One line for each thing that happened. Each line is in the file at once.
#[derive(Debug, Default)]
pub struct Record {
    lines: RefCell<Vec<String>>,
    file: Option<File>,
    /// When the frames of this step began, in seconds.
    frames: RefCell<Vec<f64>>,
}
impl Record {
    /// Goes on with a file, or starts it. Without a path, everything stays in memory.
    pub fn open(path: Option<PathBuf>) -> io::Result<Self> {
        let Some(path) = path else {
            return Ok(Self::default());
        };
        let lines = match std::fs::read_to_string(&path) {
            Ok(text) => text.lines().map(str::to_owned).collect(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Self {
            lines: RefCell::new(lines),
            file: Some(file),
            frames: RefCell::default(),
        })
    }
    pub fn line(&self, line: impl Display) {
        // A note can have a line break from the clipboard.
        let line = line.to_string().replace(char::is_control, " ");
        if let Some(mut file) = self.file.as_ref()
            && let Err(error) = writeln!(file, "{line}")
        {
            eprintln!("the results cannot be written: {error}");
        }
        self.lines.borrow_mut().push(line);
    }
    /// The rest of the last line that starts with these words.
    pub fn find(&self, start: &str) -> Option<String> {
        let lines = self.lines.borrow();
        let mut found = lines.iter().rev().filter_map(|l| l.strip_prefix(start));
        found.next().map(|rest| rest.trim_start().to_owned())
    }
    #[cfg_attr(test, allow(dead_code, reason = "only a host has frames"))]
    pub fn frame(&self, start: f64) {
        self.frames.borrow_mut().push(start);
    }
    /// Describes the frames since the last call.
    pub fn take_frames(&self) -> Option<String> {
        let frames = self.frames.take();
        let mut gaps: Vec<f64> = frames.windows(2).map(|w| w[1] - w[0]).collect();
        gaps.retain(|gap| *gap < PAUSE);
        gaps.sort_by(f64::total_cmp);
        let middle = *gaps.get(gaps.len() / 2)?;
        let long = gaps.iter().filter(|gap| **gap > middle * 1.5).count();
        Some(format!(
            "{} frames, {:.1} ms between two of them, {long} gaps longer than {:.1} ms, the longest {:.1} ms",
            frames.len(),
            middle * 1e3,
            middle * 1.5e3,
            gaps.last()? * 1e3,
        ))
    }
    #[cfg(test)]
    pub fn text(&self) -> String {
        self.lines.borrow().join("\n")
    }
}

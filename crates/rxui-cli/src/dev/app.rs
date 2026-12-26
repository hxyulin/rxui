//! The running application and the private connection to it.
use super::objects::{Failure, Table};
use rustix::io::{FdFlags, fcntl_setfd};
use std::{
    io::{self, BufRead, BufReader, Write},
    os::{fd::AsRawFd, unix::net::UnixStream},
    path::Path,
    process::{Child, Command, ExitStatus},
    time::{Duration, Instant},
};

/// Where the application finds the connection: its number and this process.
const VARIABLE: &str = "RXUI_DEV";
/// For an answer, which comes from the application's UI thread.
const PATIENCE: Duration = Duration::from_secs(20);

pub(super) struct App {
    child: Child,
    stream: BufReader<UnixStream>,
    /// Where `main` is in memory, once the application has said so.
    main: Option<u64>,
}
impl App {
    pub(super) fn start(executable: &Path, arguments: &[String]) -> Result<Self, Failure> {
        // Without a name, no other process can connect, and it ends with this process.
        let (stream, other) = UnixStream::pair()?;
        stream.set_read_timeout(Some(PATIENCE))?;
        stream.set_write_timeout(Some(PATIENCE))?;
        // Nothing else starts between here and the end of this function.
        fcntl_setfd(&other, FdFlags::empty())?;
        let connection = format!("{}:{}", other.as_raw_fd(), std::process::id());
        let child = Command::new(executable)
            .args(arguments)
            .env(VARIABLE, connection)
            .spawn();
        Ok(Self {
            child: child
                .map_err(|error| format!("cannot run {}: {error}", executable.display()))?,
            stream: BufReader::new(stream),
            main: None,
        })
    }
    /// How it ended, if it did.
    pub(super) fn ended(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().ok().flatten()
    }
    fn read(&mut self) -> Result<String, Failure> {
        let mut line = String::new();
        match self.stream.read_line(&mut line) {
            Ok(0) => Err("the application closed the connection".into()),
            Ok(_) => Ok(line.trim_end().to_owned()),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                Err("the application does not answer".into())
            }
            Err(error) => Err(error.into()),
        }
    }
    pub(super) fn main(&mut self) -> Result<u64, Failure> {
        if let Some(main) = self.main {
            return Ok(main);
        }
        let line = self.read()?;
        Ok(*self.main.insert(line.parse()?))
    }
    /// Loads a patch and waits until all views are built again. Returns where the first function of
    /// the table is in memory, and how many views and parts panicked and stayed as they were.
    pub(super) fn load(&mut self, table: &Table) -> Result<(u64, u32), Failure> {
        writeln!(self.stream.get_mut(), "{table}")?;
        let answer = self.read()?;
        let numbers = answer.strip_prefix("ok ").and_then(|n| n.split_once(' '));
        match numbers {
            Some((address, panicked)) => Ok((address.parse()?, panicked.parse()?)),
            None => Err(answer.into()),
        }
    }
}
impl Drop for App {
    /// The application exits by itself when the connection ends, so that it can save its
    /// state. It is killed if it does not.
    fn drop(&mut self) {
        let _ = self.stream.get_ref().shutdown(std::net::Shutdown::Both);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

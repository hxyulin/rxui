use super::*;
use crate::socket_dir::{make_private, user};
use serde_json::json;
use std::{os::unix::fs::MetadataExt, time::Instant};

/// A private directory that is removed again.
struct Directory(PathBuf);
impl Directory {
    fn new(name: &str) -> Self {
        // Short, because a socket address has about 100 bytes.
        let path = PathBuf::from(format!("/tmp/rxui-test-{}-{name}", std::process::id()));
        let user = user().unwrap();
        make_private(&path, user).unwrap();
        Self(path)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
/// Replies with the length of the request.
fn echo() -> Arc<Handler> {
    Arc::new(|line| Ok((json!(line.len()), b"raw".to_vec())))
}
fn connect(server: &Server) -> UnixStream {
    let stream = UnixStream::connect(server.path()).unwrap();
    let limit = Some(Duration::from_secs(10));
    stream.set_read_timeout(limit).unwrap();
    stream.set_write_timeout(limit).unwrap();
    stream
}
fn everything(mut stream: &UnixStream) -> String {
    let mut text = Vec::new();
    // A server that closes early may reset the connection after its reply.
    let _ = stream.read_to_end(&mut text);
    String::from_utf8(text).unwrap()
}

#[test]
fn only_the_user_can_reach_the_socket() {
    let directory = Directory::new("mode");
    let user = user().unwrap();
    let mode = |path: &Path| fs::symlink_metadata(path).unwrap().mode() & 0o777;
    assert_eq!(mode(&directory.0), 0o700);
    let server = Server::start(&directory.0, echo()).unwrap();
    assert_eq!(mode(server.path()), 0o600);

    // Somebody else's directory, one that others can enter, a link and a file.
    assert!(make_private(&directory.0, user + 1).is_err());
    let open = directory.0.join("open");
    fs::create_dir(&open).unwrap();
    for mode in [0o755, 0o710, 0o701, 0o770] {
        fs::set_permissions(&open, Permissions::from_mode(mode)).unwrap();
        assert!(make_private(&open, user).is_err(), "{mode:o}");
    }
    fs::set_permissions(&open, Permissions::from_mode(0o700)).unwrap();
    assert!(make_private(&open, user).is_ok());
    let link = directory.0.join("link");
    std::os::unix::fs::symlink(&open, &link).unwrap();
    assert!(make_private(&link, user).is_err());
    let file = directory.0.join("file");
    fs::write(&file, "").unwrap();
    fs::set_permissions(&file, Permissions::from_mode(0o600)).unwrap();
    assert!(make_private(&file, user).is_err());
}

#[test]
fn requests_on_one_connection_are_answered_in_order() {
    let directory = Directory::new("order");
    let server = Server::start(&directory.0, echo()).unwrap();
    let mut stream = connect(&server);
    stream.write_all(b"one\nthree\n").unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();
    assert_eq!(everything(&stream), "{\"ok\":4}\nraw{\"ok\":6}\nraw");
}

#[test]
fn an_endless_line_is_refused_without_reading_it_all() {
    let directory = Directory::new("long");
    let server = Server::start(&directory.0, echo()).unwrap();
    let mut stream = connect(&server);
    let _ = stream.write_all(&vec![b'a'; MAX_REQUEST + 1]);
    let reply = everything(&stream);
    assert!(reply.contains("invalid-request"), "{reply}");
    // The longest allowed one, with its line end.
    let mut stream = connect(&server);
    let mut line = vec![b'a'; MAX_REQUEST - 1];
    line.push(b'\n');
    stream.write_all(&line).unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();
    assert_eq!(
        everything(&stream),
        format!("{{\"ok\":{MAX_REQUEST}}}\nraw")
    );
}

#[test]
fn a_silent_client_is_dropped() {
    let (client, server) = UnixStream::pair().unwrap();
    let started = Instant::now();
    let result = serve(&server, &*echo(), Duration::from_millis(20));
    assert!(result.is_err());
    assert!(started.elapsed() < Duration::from_secs(5));
    drop(client);
}

#[test]
fn a_client_that_reads_nothing_is_dropped() {
    let (mut client, server) = UnixStream::pair().unwrap();
    let much: Arc<Handler> = Arc::new(|_| Ok((json!(null), vec![0; 16 << 20])));
    client.write_all(b"\n").unwrap();
    assert!(serve(&server, &*much, Duration::from_millis(20)).is_err());
}

#[test]
fn stuck_clients_leave_room_for_others_and_their_number_is_limited() {
    let directory = Directory::new("busy");
    let server = Server::start(&directory.0, echo()).unwrap();
    let mut stuck: Vec<_> = (1..CONNECTIONS).map(|_| connect(&server)).collect();
    let ask = || {
        let mut stream = connect(&server);
        let _ = stream.write_all(b"\n");
        let _ = stream.shutdown(std::net::Shutdown::Write);
        everything(&stream)
    };
    assert_eq!(ask(), "{\"ok\":1}\nraw");
    // The connection above may close a moment later.
    let until = Instant::now() + Duration::from_secs(10);
    while !ask().contains("busy") {
        assert!(Instant::now() < until, "the limit is never reached");
        if stuck.len() < CONNECTIONS {
            stuck.push(connect(&server));
        }
    }
    stuck.clear();
    while !ask().contains("ok") {
        assert!(
            Instant::now() < until,
            "the connections are never free again"
        );
    }
}

#[test]
fn the_socket_goes_away_with_the_server() {
    let directory = Directory::new("drop");
    let server = Server::start(&directory.0, echo()).unwrap();
    let path = server.path().to_owned();
    drop(server);
    assert!(!path.exists());

    // A crashed application leaves one behind, which a later start removes.
    let dead = directory.0.join("1.sock");
    drop(UnixListener::bind(&dead).unwrap());
    let live = Server::start(&directory.0, echo()).unwrap();
    remove_dead(&directory.0, Duration::ZERO);
    assert!(!dead.exists());
    assert!(live.path().exists());
}

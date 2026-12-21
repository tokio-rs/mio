#![cfg(all(unix, feature = "os-poll", feature = "net", not(miri)))] // Miri doesn't support Unix domain sockets.

use mio::net::UnixListener;
use mio::{Interest, Token};
use std::io::{self, Read};
use std::os::unix::net;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};
use std::thread;

#[macro_use]
mod util;
use util::{
    assert_send, assert_socket_close_on_exec, assert_socket_non_blocking, assert_sync,
    assert_would_block, expect_events, expect_no_events, init_with_poll, temp_file, ExpectEvent,
};

const DEFAULT_BUF_SIZE: usize = 64;
const TOKEN_1: Token = Token(0);

#[test]
fn unix_listener_send_and_sync() {
    assert_send::<UnixListener>();
    assert_sync::<UnixListener>();
}

#[test]
fn unix_listener_smoke() {
    #[allow(clippy::redundant_closure)]
    smoke_test(|path| UnixListener::bind(path), "unix_listener_smoke");
}

#[test]
fn unix_listener_from_std() {
    smoke_test(
        |path| {
            let listener = net::UnixListener::bind(path).unwrap();
            // `std::os::unix::net::UnixStream`s are blocking by default, so make sure
            // it is in non-blocking mode before wrapping in a Mio equivalent.
            listener.set_nonblocking(true).unwrap();
            Ok(UnixListener::from_std(listener))
        },
        "unix_listener_from_std",
    )
}

#[test]
fn unix_listener_local_addr() {
    let (mut poll, mut events) = init_with_poll();
    let barrier = Arc::new(Barrier::new(2));

    let path = temp_file("unix_listener_local_addr");
    let mut listener = UnixListener::bind(&path).unwrap();
    poll.registry()
        .register(
            &mut listener,
            TOKEN_1,
            Interest::WRITABLE.add(Interest::READABLE),
        )
        .unwrap();

    let handle = open_connections(path.clone(), 1, barrier.clone());
    expect_events(
        &mut poll,
        &mut events,
        vec![ExpectEvent::new(TOKEN_1, Interest::READABLE)],
    );

    let (stream, expected_addr) = listener.accept().unwrap();
    // getting pathname isn't supported on GNU/Hurd
    #[cfg(not(target_os = "hurd"))]
    assert_eq!(stream.local_addr().unwrap().as_pathname().unwrap(), &path);
    assert!(expected_addr.as_pathname().is_none());

    barrier.wait();
    handle.join().unwrap();
}

#[test]
fn unix_listener_register() {
    let (mut poll, mut events) = init_with_poll();

    let path = temp_file("unix_listener_register");
    let mut listener = UnixListener::bind(path).unwrap();
    poll.registry()
        .register(&mut listener, TOKEN_1, Interest::READABLE)
        .unwrap();
    expect_no_events(&mut poll, &mut events)
}

#[test]
fn unix_listener_reregister() {
    let (mut poll, mut events) = init_with_poll();
    let barrier = Arc::new(Barrier::new(2));

    let path = temp_file("unix_listener_reregister");
    let mut listener = UnixListener::bind(&path).unwrap();
    poll.registry()
        .register(&mut listener, TOKEN_1, Interest::WRITABLE)
        .unwrap();

    let handle = open_connections(path, 1, barrier.clone());
    expect_no_events(&mut poll, &mut events);

    poll.registry()
        .reregister(&mut listener, TOKEN_1, Interest::READABLE)
        .unwrap();
    expect_events(
        &mut poll,
        &mut events,
        vec![ExpectEvent::new(TOKEN_1, Interest::READABLE)],
    );
    // Complete handshake to unblock the client thread.
    #[cfg(target_os = "cygwin")]
    listener.accept().unwrap();

    barrier.wait();
    handle.join().unwrap();
}

#[test]
fn unix_listener_reregisters_after_would_block() {
    let (mut poll, mut events) = init_with_poll();
    let path = temp_file("unix_listener_reregisters_after_would_block");
    let mut listener = UnixListener::bind(&path).unwrap();
    poll.registry()
        .register(&mut listener, TOKEN_1, Interest::READABLE)
        .unwrap();

    let barrier = Arc::new(Barrier::new(2));
    let handle = thread::spawn({
        let barrier = barrier.clone();
        move || {
            let first = net::UnixStream::connect(&path).unwrap();
            barrier.wait();
            barrier.wait();
            let second = net::UnixStream::connect(&path).unwrap();
            drop((first, second));
        }
    });

    expect_events(
        &mut poll,
        &mut events,
        vec![ExpectEvent::new(TOKEN_1, Interest::READABLE)],
    );
    listener.accept().unwrap();
    barrier.wait();
    assert_would_block(listener.accept());

    barrier.wait();
    expect_events(
        &mut poll,
        &mut events,
        vec![ExpectEvent::new(TOKEN_1, Interest::READABLE)],
    );
    listener.accept().unwrap();
    handle.join().unwrap();
}

#[test]
fn unix_listener_deregister() {
    let (mut poll, mut events) = init_with_poll();
    let barrier = Arc::new(Barrier::new(2));

    let path = temp_file("unix_listener_deregister");
    let mut listener = UnixListener::bind(&path).unwrap();
    poll.registry()
        .register(&mut listener, TOKEN_1, Interest::READABLE)
        .unwrap();

    let handle = open_connections(path, 1, barrier.clone());

    poll.registry().deregister(&mut listener).unwrap();
    expect_no_events(&mut poll, &mut events);
    // Complete handshake to unblock the client thread.
    #[cfg(target_os = "cygwin")]
    listener.accept().unwrap();

    barrier.wait();
    handle.join().unwrap();
}

#[test]
#[cfg(any(target_os = "android", target_os = "linux"))]
fn unix_listener_abstract_namespace() {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::SocketAddr;

    let (mut poll, mut events) = init_with_poll();
    let barrier = Arc::new(Barrier::new(2));

    let num: u64 = rand::random();
    let name = format!("mio-abstract-uds-{num}");
    let address = SocketAddr::from_abstract_name(name.as_bytes()).unwrap();
    let mut listener = UnixListener::bind_addr(&address).unwrap();
    assert_eq!(
        listener.local_addr().unwrap().as_abstract_name(),
        address.as_abstract_name(),
    );

    poll.registry()
        .register(
            &mut listener,
            TOKEN_1,
            Interest::WRITABLE.add(Interest::READABLE),
        )
        .unwrap();
    expect_no_events(&mut poll, &mut events);

    let barrier2 = barrier.clone();
    let handle = thread::spawn(move || {
        let conn = net::UnixStream::connect_addr(&address).unwrap();
        barrier2.wait();
        drop(conn);
    });
    expect_events(
        &mut poll,
        &mut events,
        vec![ExpectEvent::new(TOKEN_1, Interest::READABLE)],
    );

    let (_, address) = listener.accept().unwrap();
    assert!(address.is_unnamed());

    barrier.wait();
    handle.join().unwrap();
}

#[test]
#[cfg(target_os = "linux")]
fn unix_listener_accept_108_byte_peer_path() {
    use std::mem;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;

    util::init();

    let listener_path = temp_file("unix_listener_accept_108");
    let listener = UnixListener::bind(&listener_path).unwrap();

    let mut client_addr: libc::sockaddr_un = unsafe { mem::zeroed() };
    client_addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    let sun_path_len = client_addr.sun_path.len();

    let prefix = temp_file("mio108");
    let prefix = prefix.to_str().unwrap();
    let client_path = format!("{prefix}{}", "a".repeat(sun_path_len - prefix.len()));
    assert_eq!(client_path.len(), sun_path_len);

    let client = unsafe {
        let fd = libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0);
        assert!(fd >= 0);
        OwnedFd::from_raw_fd(fd)
    };

    unsafe {
        std::ptr::copy_nonoverlapping(
            client_path.as_ptr(),
            client_addr.sun_path.as_mut_ptr().cast(),
            sun_path_len,
        );
        assert_eq!(
            libc::bind(
                client.as_raw_fd(),
                (&client_addr as *const libc::sockaddr_un).cast(),
                mem::size_of::<libc::sockaddr_un>() as libc::socklen_t,
            ),
            0
        );

        let mut server_addr: libc::sockaddr_un = mem::zeroed();
        server_addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
        let bytes = listener_path.as_os_str().as_bytes();
        std::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            server_addr.sun_path.as_mut_ptr().cast(),
            bytes.len(),
        );
        let server_len = (mem::size_of::<libc::sa_family_t>() + bytes.len() + 1) as libc::socklen_t;
        assert_eq!(
            libc::connect(
                client.as_raw_fd(),
                (&server_addr as *const libc::sockaddr_un).cast(),
                server_len,
            ),
            0
        );
    }

    let res = listener.accept();
    let _ = std::fs::remove_file(&client_path);
    let _ = std::fs::remove_file(&listener_path);

    match res {
        Ok((_stream, addr)) => assert_eq!(addr.as_pathname(), Some(Path::new(&client_path))),
        Err(err) => assert_eq!(err.kind(), io::ErrorKind::InvalidInput),
    }
}

#[test]
#[cfg(any(target_os = "android", target_os = "linux"))]
fn unix_listener_abstract_namespace_leading_nul() {
    #[cfg(target_os = "android")]
    use std::os::android::net::SocketAddrExt;
    #[cfg(target_os = "linux")]
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::SocketAddr;

    // An abstract name starting with a NUL byte must not be truncated by
    // one byte: the leading NUL of the abstract namespace is always
    // present, so the address length must account for it (see #2041).
    let num: u64 = rand::random();
    let name = format!("\0mio-abstract-uds-{num}");
    let address = SocketAddr::from_abstract_name(name.as_bytes()).unwrap();
    let listener = UnixListener::bind_addr(&address).unwrap();
    assert_eq!(
        listener.local_addr().unwrap().as_abstract_name(),
        address.as_abstract_name(),
    );

    // An empty abstract name binds as an empty abstract name, matching
    // `std`, not as an unnamed (autobind) socket.
    let address = SocketAddr::from_abstract_name(b"").unwrap();
    let listener = UnixListener::bind_addr(&address).unwrap();
    assert_eq!(
        listener.local_addr().unwrap().as_abstract_name(),
        Some(b"".as_slice()),
    );
}

fn smoke_test<F>(new_listener: F, test_name: &'static str)
where
    F: FnOnce(&Path) -> io::Result<UnixListener>,
{
    let (mut poll, mut events) = init_with_poll();
    let barrier = Arc::new(Barrier::new(2));
    let path = temp_file(test_name);

    let mut listener = new_listener(&path).unwrap();

    assert_socket_non_blocking(&listener);
    assert_socket_close_on_exec(&listener);

    poll.registry()
        .register(
            &mut listener,
            TOKEN_1,
            Interest::WRITABLE.add(Interest::READABLE),
        )
        .unwrap();
    expect_no_events(&mut poll, &mut events);

    let handle = open_connections(path, 1, barrier.clone());
    expect_events(
        &mut poll,
        &mut events,
        vec![ExpectEvent::new(TOKEN_1, Interest::READABLE)],
    );

    let (mut stream, _) = listener.accept().unwrap();

    let mut buf = [0; DEFAULT_BUF_SIZE];
    assert_would_block(stream.read(&mut buf));

    assert_would_block(listener.accept());
    assert!(listener.take_error().unwrap().is_none());

    barrier.wait();
    handle.join().unwrap();
}

fn open_connections(
    path: PathBuf,
    n_connections: usize,
    barrier: Arc<Barrier>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        for _ in 0..n_connections {
            let conn = net::UnixStream::connect(path.clone()).unwrap();
            barrier.wait();
            drop(conn);
        }
    })
}

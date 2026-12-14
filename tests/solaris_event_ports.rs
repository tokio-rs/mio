#![cfg(all(
    target_os = "solaris",
    feature = "os-poll",
    feature = "net",
    not(mio_unsupported_force_poll_poll)
))]

use std::io::{Read, Write};
use std::net;
use std::os::fd::AsRawFd;
use std::time::Duration;

use mio::net::{TcpListener, TcpStream};
use mio::{Events, Interest, Poll, Token};

const SOCKET: Token = Token(1);
const TIMEOUT: Duration = Duration::from_secs(1);

#[test]
fn listener_stays_registered_after_registry_clone_is_dropped() {
    let mut poll = Poll::new().unwrap();
    let mut listener = TcpListener::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let registry = poll.registry().try_clone().unwrap();
    registry
        .register(&mut listener, SOCKET, Interest::READABLE)
        .unwrap();
    drop(registry);

    let _client =
        net::TcpStream::connect_timeout(&listener.local_addr().unwrap(), TIMEOUT).unwrap();
    expect_port_readable(&mut poll);
    listener.accept().unwrap();
}

#[test]
fn stream_stays_registered_after_unrelated_registry_clone_is_dropped() {
    let server = net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut client =
        net::TcpStream::connect_timeout(&server.local_addr().unwrap(), TIMEOUT).unwrap();
    let (stream, _) = server.accept().unwrap();
    stream.set_nonblocking(true).unwrap();
    let mut stream = TcpStream::from_std(stream);
    let mut poll = Poll::new().unwrap();
    poll.registry()
        .register(&mut stream, SOCKET, Interest::READABLE)
        .unwrap();

    drop(poll.registry().try_clone().unwrap());
    client.set_write_timeout(Some(TIMEOUT)).unwrap();
    client.write_all(b"x").unwrap();
    expect_port_readable(&mut poll);
    let mut received = [0];
    stream.read_exact(&mut received).unwrap();
    assert_eq!(received, *b"x");
}

fn expect_port_readable(poll: &mut Poll) {
    let mut fd = libc::pollfd {
        fd: poll.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // Wait on the event port itself without consuming its event. Poll::poll
    // can recover readiness through fallback polling *after* the timeout,
    // which would hide the lost association.
    // SAFETY: fd points to a valid pollfd and poll keeps its descriptor alive.
    let ready = unsafe { libc::poll(&mut fd, 1, TIMEOUT.as_millis() as libc::c_int) };
    assert_eq!(ready, 1, "event port did not become readable");
    assert_ne!(fd.revents & libc::POLLIN, 0);

    let mut events = Events::with_capacity(4);
    poll.poll(&mut events, Some(Duration::ZERO)).unwrap();
    assert!(events
        .iter()
        .any(|event| event.token() == SOCKET && event.is_readable()));
}

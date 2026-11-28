#![cfg(not(target_os = "wasi"))]
#![cfg(all(feature = "os-poll", feature = "net"))]

use std::thread;
use std::time::Duration;

use mio::event::{self, Event, Events};
use mio::net::{TcpStream, UdpSocket};
use mio::{Interest, Token, Waker};

mod util;
use util::{assert_send, assert_sync, init_with_poll};

const WAKE_TOKEN: Token = Token(10);

#[test]
fn assert_event_source_implemented_for() {
    fn assert_event_source<E: event::Source>() {}

    assert_event_source::<Box<dyn event::Source>>();
    assert_event_source::<Box<TcpStream>>();
}

#[test]
fn events_all() {
    let (mut poll, mut events) = init_with_poll();
    assert_eq!(events.capacity(), 16);
    assert!(events.is_empty());

    let waker = Waker::new(poll.registry(), WAKE_TOKEN).unwrap();

    waker.wake().expect("unable to wake");
    poll.poll(&mut events, Some(Duration::from_millis(100)))
        .unwrap();

    assert!(!events.is_empty());

    for event in events.iter() {
        assert_eq!(event.token(), WAKE_TOKEN);
        assert!(event.is_readable());
    }

    events.clear();
    assert!(events.is_empty());
}

#[test]
fn events_iter_size_hint_and_count_track_position() {
    let (mut poll, mut events) = init_with_poll();

    let sender = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut sockets = Vec::new();
    for n in 0..3 {
        let mut socket = UdpSocket::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        poll.registry()
            .register(&mut socket, Token(n), Interest::READABLE)
            .unwrap();
        sockets.push(socket);
    }
    for socket in &sockets {
        sender.send_to(b"hi", socket.local_addr().unwrap()).unwrap();
    }
    // Let the datagrams land so all three sockets are ready in one batch.
    thread::sleep(Duration::from_millis(50));
    poll.poll(&mut events, Some(Duration::from_millis(500)))
        .unwrap();

    let total = events.iter().count();
    assert_eq!(total, sockets.len());

    let mut iter = events.iter();
    assert_eq!(iter.size_hint(), (total, Some(total)));
    iter.next().unwrap();
    assert_eq!(iter.size_hint(), (total - 1, Some(total - 1)));
    assert_eq!(iter.count(), total - 1);

    // `next` advances the position even once the events run out, so the
    // remaining length must not underflow.
    let mut iter = events.iter();
    while iter.next().is_some() {}
    assert!(iter.next().is_none());
    assert_eq!(iter.size_hint(), (0, Some(0)));
    assert_eq!(iter.count(), 0);
}

#[test]
fn is_event_send_sync() {
    assert_send::<Event>();
    assert_sync::<Event>();

    assert_send::<Events>();
    assert_sync::<Events>();
}

#![cfg(all(
    feature = "os-poll",
    target_os = "linux",
    any(target_env = "gnu", target_env = "musl"),
    not(miri),
    not(mio_unsupported_force_poll_poll),
    not(mio_unsupported_force_epoll_wait)
))]

mod epoll_pwait2_fallback;

/// A seccomp filter that rejects the call (rather than killing the process)
/// answers `EPERM`.
#[test]
fn sub_millisecond_timeout_falls_back_on_eperm() {
    epoll_pwait2_fallback::falls_back_to_epoll_wait(libc::EPERM);
}

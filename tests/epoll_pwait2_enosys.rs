#![cfg(all(
    feature = "os-poll",
    target_os = "linux",
    any(target_env = "gnu", target_env = "musl"),
    not(miri),
    not(mio_unsupported_force_poll_poll),
    not(mio_unsupported_force_epoll_wait)
))]

mod epoll_pwait2_fallback;

/// A kernel before 5.11 answers `ENOSYS`.
#[test]
fn sub_millisecond_timeout_falls_back_on_enosys() {
    epoll_pwait2_fallback::falls_back_to_epoll_wait(libc::ENOSYS);
}

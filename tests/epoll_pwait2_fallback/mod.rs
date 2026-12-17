//! Shared by the `epoll_pwait2_enosys` and `epoll_pwait2_eperm` tests. Each is
//! its own test binary, so its own process, because the selector remembers a
//! refused `epoll_pwait2` for the rest of the process.

use std::io;
use std::time::{Duration, Instant};

use mio::{Events, Poll};

#[repr(C)]
struct SockFilter {
    code: u16,
    jt: u8,
    jf: u8,
    k: u32,
}

#[repr(C)]
struct SockFprog {
    len: u16,
    filter: *const SockFilter,
}

/// Makes this thread's `epoll_pwait2` calls fail with `errno`, as a kernel
/// before 5.11 (`ENOSYS`) or a seccomp filter (`EPERM`) does. Other threads
/// are not affected.
fn refuse_epoll_pwait2(errno: i32) {
    const BPF_LD_W_ABS: u16 = 0x20; // BPF_LD | BPF_W | BPF_ABS
    const BPF_JMP_JEQ_K: u16 = 0x15; // BPF_JMP | BPF_JEQ | BPF_K
    const BPF_RET_K: u16 = 0x06; // BPF_RET | BPF_K
    const SECCOMP_MODE_FILTER: libc::c_ulong = 2;
    const SECCOMP_RET_ALLOW: u32 = 0x7fff_0000;
    const SECCOMP_RET_ERRNO: u32 = 0x0005_0000;

    let filter = [
        // Load `seccomp_data.nr`, the system call number, at offset 0.
        SockFilter {
            code: BPF_LD_W_ABS,
            jt: 0,
            jf: 0,
            k: 0,
        },
        SockFilter {
            code: BPF_JMP_JEQ_K,
            jt: 0,
            jf: 1,
            k: libc::SYS_epoll_pwait2 as u32,
        },
        SockFilter {
            code: BPF_RET_K,
            jt: 0,
            jf: 0,
            k: SECCOMP_RET_ERRNO | errno as u32,
        },
        SockFilter {
            code: BPF_RET_K,
            jt: 0,
            jf: 0,
            k: SECCOMP_RET_ALLOW,
        },
    ];
    let prog = SockFprog {
        len: filter.len() as u16,
        filter: filter.as_ptr(),
    };
    // SAFETY: `prog` and `filter` outlive the calls, which copy the filter.
    unsafe {
        assert_eq!(
            libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1 as libc::c_ulong, 0, 0, 0),
            0,
            "{}",
            io::Error::last_os_error()
        );
        assert_eq!(
            libc::prctl(
                libc::PR_SET_SECCOMP,
                SECCOMP_MODE_FILTER,
                &prog as *const SockFprog
            ),
            0,
            "{}",
            io::Error::last_os_error()
        );
    }
}

/// With `epoll_pwait2` refused with `errno`, a sub-millisecond timeout still
/// works: it is waited for with `epoll_wait`, rounded up to whole
/// milliseconds.
pub fn falls_back_to_epoll_wait(errno: i32) {
    refuse_epoll_pwait2(errno);

    let mut poll = Poll::new().unwrap();
    let mut events = Events::with_capacity(16);
    let timeout = Duration::from_micros(1_200);
    for _ in 0..3 {
        let start = Instant::now();
        poll.poll(&mut events, Some(timeout)).unwrap();
        let elapsed = start.elapsed();
        assert!(events.is_empty());
        assert!(elapsed >= Duration::from_millis(2), "{elapsed:?}");
    }
}

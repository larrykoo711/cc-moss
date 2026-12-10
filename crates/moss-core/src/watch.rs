//! Zero-dependency filesystem watcher backed by OS-native notifications
//! (`kqueue` on macOS, `inotify` on Linux) with an automatic 200ms `stat`
//! polling fallback.
//!
//! Designed for synchronous, single-threaded CLI loops (`events --follow`,
//! `wait`, and embedded Web Console SSE) without pulling in an async runtime
//! or external watcher crates.

#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::collections::HashMap;
use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::ffi::CString;
#[cfg(target_os = "macos")]
use std::os::fd::RawFd;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::os::unix::ffi::OsStrExt;

/// Default polling interval when falling back to `stat`-based polling.
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(200);

/// Maximum internal syscall wait slice when a caller supplies a `stop` flag,
/// so cross-thread `AtomicBool` updates wake the watcher promptly even without
/// an OS signal.
const STOP_POLL_SLICE: Duration = Duration::from_millis(50);

/// Maximum single `kevent` wait slice so huge `Duration` values (including
/// `Duration::MAX`, where `Instant::checked_add` returns `None`) never trigger
/// BSD/macOS `EINVAL` on oversized `timespec` values.
#[cfg(target_os = "macos")]
const MAX_KQUEUE_SLICE: Duration = Duration::from_secs(3600);

/// Maximum number of immediate directory entries inspected in polling fallback.
const MAX_POLL_DIR_ENTRIES: usize = 512;

/// Outcome of [`PathWatcher::wait_timeout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchEvent {
    Changed,
    Timeout,
    Interrupted,
}

/// Active backend chosen for a [`PathWatcher`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchBackendKind {
    Kqueue,
    Inotify,
    Polling,
}

/// Synchronous multi-path file and directory watcher.
pub struct PathWatcher {
    backend: Backend,
}

enum Backend {
    #[cfg(target_os = "macos")]
    Kqueue(KqueueWatcher),
    #[cfg(target_os = "linux")]
    Inotify(InotifyWatcher),
    Polling(PollingWatcher),
}

impl PathWatcher {
    /// Create a watcher using the OS-native backend (`kqueue` on macOS,
    /// `inotify` on Linux), automatically falling back to 200ms `stat` polling
    /// if native initialization fails.
    pub fn new(paths: &[PathBuf]) -> Self {
        let targets = normalize_targets(paths);

        #[cfg(target_os = "macos")]
        if let Some(kq) = KqueueWatcher::new(targets.clone()) {
            return Self {
                backend: Backend::Kqueue(kq),
            };
        }

        #[cfg(target_os = "linux")]
        if let Some(ino) = InotifyWatcher::new(targets.clone()) {
            return Self {
                backend: Backend::Inotify(ino),
            };
        }

        Self {
            backend: Backend::Polling(PollingWatcher::new(targets, DEFAULT_POLL_INTERVAL)),
        }
    }

    /// Create a watcher explicitly using the `stat` polling backend.
    pub fn new_polling(paths: &[PathBuf], interval: Duration) -> Self {
        let targets = normalize_targets(paths);
        let interval = if interval.is_zero() {
            Duration::from_millis(1)
        } else {
            interval
        };
        Self {
            backend: Backend::Polling(PollingWatcher::new(targets, interval)),
        }
    }

    /// Which backend is active for this watcher.
    pub fn backend_kind(&self) -> WatchBackendKind {
        match &self.backend {
            #[cfg(target_os = "macos")]
            Backend::Kqueue(_) => WatchBackendKind::Kqueue,
            #[cfg(target_os = "linux")]
            Backend::Inotify(_) => WatchBackendKind::Inotify,
            Backend::Polling(_) => WatchBackendKind::Polling,
        }
    }

    /// Block until any watched path changes, `timeout` elapses, or `stop` is
    /// raised. Automatically rebinds file descriptors after atomic `rename` or
    /// delete/recreate cycles, and watches parent directories for paths that do
    /// not yet exist.
    pub fn wait_timeout(&mut self, timeout: Duration, stop: Option<&AtomicBool>) -> WatchEvent {
        if is_stopped(stop) {
            return WatchEvent::Interrupted;
        }
        match &mut self.backend {
            #[cfg(target_os = "macos")]
            Backend::Kqueue(kq) => kq.wait_timeout(timeout, stop),
            #[cfg(target_os = "linux")]
            Backend::Inotify(ino) => ino.wait_timeout(timeout, stop),
            Backend::Polling(poll) => poll.wait_timeout(timeout, stop),
        }
    }

    #[cfg(test)]
    fn watched_handle_count(&self) -> usize {
        match &self.backend {
            #[cfg(target_os = "macos")]
            Backend::Kqueue(kq) => kq.watches.len(),
            #[cfg(target_os = "linux")]
            Backend::Inotify(ino) => ino.watches.len(),
            Backend::Polling(poll) => poll.targets.len(),
        }
    }
}

fn is_stopped(stop: Option<&AtomicBool>) -> bool {
    stop.is_some_and(|flag| flag.load(Ordering::Relaxed))
}

fn normalize_targets(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        if !path.as_os_str().is_empty() && seen.insert(path.clone()) {
            out.push(path.clone());
        }
    }
    out
}

/// Collect the deduplicated set of currently existing paths to monitor for
/// `targets`: each existing target itself, plus its existing parent directory
/// (or nearest existing non-root ancestor when the parent does not yet exist).
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn desired_watch_paths(targets: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut push = |p: PathBuf| {
        if seen.insert(p.clone()) {
            out.push(p);
        }
    };

    for target in targets {
        if target.exists() {
            push(target.clone());
        }
        if let Some(parent) = target.parent() {
            if !parent.as_os_str().is_empty() {
                if parent.exists() {
                    push(parent.to_path_buf());
                } else {
                    // Walk up to nearest existing ancestor so creating missing
                    // nested state directories wakes the watcher; avoid
                    // binding `/` unless `/` is the direct parent of target.
                    let mut cur = parent.parent();
                    while let Some(anc) = cur {
                        if anc.as_os_str().is_empty() {
                            break;
                        }
                        if anc.parent().is_none() {
                            break;
                        }
                        if anc.exists() {
                            push(anc.to_path_buf());
                            break;
                        }
                        cur = anc.parent();
                    }
                }
            }
        }
    }
    out
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn path_to_cstring(path: &Path) -> Option<CString> {
    CString::new(path.as_os_str().as_bytes()).ok()
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn path_dev_ino(path: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.dev(), meta.ino()))
}

// ---------------------------------------------------------------- macOS kqueue

#[cfg(target_os = "macos")]
struct KqueueEntry {
    fd: OwnedFd,
    dev_ino: Option<(u64, u64)>,
}

#[cfg(target_os = "macos")]
struct KqueueWatcher {
    kq: OwnedFd,
    targets: Vec<PathBuf>,
    watches: HashMap<PathBuf, KqueueEntry>,
}

#[cfg(target_os = "macos")]
impl KqueueWatcher {
    fn new(targets: Vec<PathBuf>) -> Option<Self> {
        // SAFETY: `libc::kqueue()` takes no pointers and returns a new fd or -1.
        let raw_kq = unsafe { libc::kqueue() };
        if raw_kq < 0 {
            return None;
        }
        // SAFETY: `raw_kq` is a freshly created, valid, uniquely owned fd.
        let kq = unsafe { OwnedFd::from_raw_fd(raw_kq) };
        // SAFETY: `kq` is a valid open file descriptor; setting FD_CLOEXEC prevents
        // leaking the descriptor into child processes.
        unsafe {
            let _ = libc::fcntl(kq.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
        }

        let mut watcher = Self {
            kq,
            targets,
            watches: HashMap::new(),
        };
        watcher.sync_watches(&HashSet::new());
        Some(watcher)
    }

    fn sync_watches(&mut self, revoked_fds: &HashSet<RawFd>) {
        let empty = HashSet::new();
        // Repeat while newly appearing parent/ancestor directories are bound so
        // a child created concurrently with binding its parent is never missed.
        for pass in 0..8 {
            let revoked = if pass == 0 { revoked_fds } else { &empty };
            let mut desired = desired_watch_paths(&self.targets);
            desired.sort_by_key(|p| p.components().count());
            let desired_set: HashSet<PathBuf> = desired.iter().cloned().collect();

            // Drop entries that are no longer desired, were revoked/renamed/deleted,
            // or whose on-disk (dev, ino) no longer matches the open descriptor.
            // Closing `OwnedFd` automatically deregisters its kevent from `kq`.
            self.watches.retain(|path, entry| {
                if !desired_set.contains(path) {
                    return false;
                }
                if revoked.contains(&entry.fd.as_raw_fd()) {
                    return false;
                }
                match (entry.dev_ino, path_dev_ino(path)) {
                    (Some(old), Some(cur)) => old == cur,
                    _ => false,
                }
            });

            let mut added_any = false;
            for path in desired {
                if self.watches.contains_key(&path) {
                    continue;
                }
                let Some(entry) = self.open_and_register(&path) else {
                    continue;
                };
                self.watches.insert(path, entry);
                added_any = true;
            }
            if !added_any {
                break;
            }
        }
    }

    fn open_and_register(&self, path: &Path) -> Option<KqueueEntry> {
        let cpath = path_to_cstring(path)?;
        // SAFETY: `cpath` is a NUL-terminated C string; `O_EVTONLY | O_CLOEXEC`
        // opens a descriptor strictly for event observation on macOS.
        let raw_fd = unsafe { libc::open(cpath.as_ptr(), libc::O_EVTONLY | libc::O_CLOEXEC) };
        if raw_fd < 0 {
            return None;
        }
        // SAFETY: `raw_fd` is a valid, freshly opened, uniquely owned fd.
        let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
        let dev_ino = fd_dev_ino(fd.as_raw_fd());

        // SAFETY: `libc::kevent` is a plain C struct; zero-initialization is valid.
        let mut ev: libc::kevent = unsafe { std::mem::zeroed() };
        ev.ident = fd.as_raw_fd() as libc::uintptr_t;
        ev.filter = libc::EVFILT_VNODE;
        ev.flags = libc::EV_ADD | libc::EV_CLEAR;
        ev.fflags = libc::NOTE_WRITE
            | libc::NOTE_EXTEND
            | libc::NOTE_ATTRIB
            | libc::NOTE_DELETE
            | libc::NOTE_RENAME
            | libc::NOTE_REVOKE;
        ev.data = 0;
        ev.udata = std::ptr::null_mut();

        // SAFETY: `self.kq` is a valid kqueue fd, `&ev` points to 1 initialized
        // kevent, and `eventlist` / `timeout` are null with `nevents == 0`.
        let rc = unsafe {
            libc::kevent(
                self.kq.as_raw_fd(),
                &ev,
                1,
                std::ptr::null_mut(),
                0,
                std::ptr::null(),
            )
        };
        if rc < 0 {
            return None;
        }
        Some(KqueueEntry { fd, dev_ino })
    }

    fn wait_timeout(&mut self, timeout: Duration, stop: Option<&AtomicBool>) -> WatchEvent {
        let deadline = Instant::now().checked_add(timeout);
        let mut events: [libc::kevent; 32] =
            // SAFETY: `libc::kevent` is a POD C struct; zero-init is valid.
            unsafe { std::mem::zeroed() };

        loop {
            if is_stopped(stop) {
                return WatchEvent::Interrupted;
            }
            let remaining = deadline.map(|d| d.saturating_duration_since(Instant::now()));
            let slice = match (remaining, stop.is_some()) {
                (Some(r), true) => r.min(STOP_POLL_SLICE),
                (Some(r), false) => r.min(MAX_KQUEUE_SLICE),
                (None, true) => STOP_POLL_SLICE,
                (None, false) => MAX_KQUEUE_SLICE,
            };
            let ts = duration_to_timespec(slice);

            // SAFETY: `self.kq` is a valid kqueue fd, `events` is a valid writable
            // array of length `events.len()`, and `ts` is a valid `timespec`.
            let n = unsafe {
                libc::kevent(
                    self.kq.as_raw_fd(),
                    std::ptr::null(),
                    0,
                    events.as_mut_ptr(),
                    events.len() as libc::c_int,
                    &ts,
                )
            };

            if n > 0 {
                let mut revoked = HashSet::new();
                collect_revoked(&events[..n as usize], &mut revoked);
                self.drain_ready(&mut events, &mut revoked);
                self.sync_watches(&revoked);
                return WatchEvent::Changed;
            }
            if n == 0 {
                if is_stopped(stop) {
                    return WatchEvent::Interrupted;
                }
                if timeout.is_zero() || deadline.is_some_and(|d| Instant::now() >= d) {
                    return WatchEvent::Timeout;
                }
                continue;
            }

            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                if is_stopped(stop) {
                    return WatchEvent::Interrupted;
                }
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    return WatchEvent::Timeout;
                }
                continue;
            }
            // Unexpected syscall error: avoid busy spinning.
            if is_stopped(stop) {
                return WatchEvent::Interrupted;
            }
            let backoff = deadline.map_or(DEFAULT_POLL_INTERVAL, |d| {
                d.saturating_duration_since(Instant::now())
                    .min(DEFAULT_POLL_INTERVAL)
            });
            if !backoff.is_zero() {
                std::thread::sleep(backoff);
            }
            return if is_stopped(stop) {
                WatchEvent::Interrupted
            } else {
                WatchEvent::Timeout
            };
        }
    }

    fn drain_ready(&self, events: &mut [libc::kevent], revoked: &mut HashSet<RawFd>) {
        let zero = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        for _ in 0..16 {
            // SAFETY: `self.kq` is valid, `events` is writable, `zero` requests non-blocking poll.
            let n = unsafe {
                libc::kevent(
                    self.kq.as_raw_fd(),
                    std::ptr::null(),
                    0,
                    events.as_mut_ptr(),
                    events.len() as libc::c_int,
                    &zero,
                )
            };
            if n <= 0 {
                break;
            }
            collect_revoked(&events[..n as usize], revoked);
            if (n as usize) < events.len() {
                break;
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn collect_revoked(events: &[libc::kevent], revoked: &mut HashSet<RawFd>) {
    let rebind_mask = libc::NOTE_DELETE | libc::NOTE_RENAME | libc::NOTE_REVOKE;
    for ev in events {
        if ev.filter == libc::EVFILT_VNODE && (ev.fflags & rebind_mask) != 0 {
            revoked.insert(ev.ident as RawFd);
        }
    }
}

#[cfg(target_os = "macos")]
fn fd_dev_ino(fd: RawFd) -> Option<(u64, u64)> {
    // SAFETY: `libc::stat` is a POD C struct; `fstat` fills it for a valid fd.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::fstat(fd, &mut st) };
    if rc != 0 {
        return None;
    }
    Some((st.st_dev as u64, st.st_ino as u64))
}

#[cfg(target_os = "macos")]
fn duration_to_timespec(d: Duration) -> libc::timespec {
    libc::timespec {
        tv_sec: d.as_secs().min(libc::time_t::MAX as u64) as libc::time_t,
        tv_nsec: d.subsec_nanos() as libc::c_long,
    }
}

// ---------------------------------------------------------------- Linux inotify

#[cfg(target_os = "linux")]
struct InotifyEntry {
    wd: libc::c_int,
    dev_ino: Option<(u64, u64)>,
}

#[cfg(target_os = "linux")]
struct InotifyDrain {
    revoked: HashSet<libc::c_int>,
    ignored: HashSet<libc::c_int>,
    had_real_event: bool,
}

#[cfg(target_os = "linux")]
struct InotifyWatcher {
    fd: OwnedFd,
    targets: Vec<PathBuf>,
    watches: HashMap<PathBuf, InotifyEntry>,
    /// Watch descriptors explicitly removed by [`Self::sync_watches`] via
    /// `inotify_rm_watch`, whose kernel-emitted `IN_IGNORED` notifications
    /// must not trigger spurious [`WatchEvent::Changed`] wakeups.
    self_removed_wds: HashSet<libc::c_int>,
}

#[cfg(target_os = "linux")]
impl InotifyWatcher {
    /// Explicit file targets keep `IN_CLOSE_WRITE` so completed in-place writes
    /// are always observed.
    const FILE_WATCH_MASK: u32 = libc::IN_MODIFY
        | libc::IN_CLOSE_WRITE
        | libc::IN_ATTRIB
        | libc::IN_MOVED_TO
        | libc::IN_MOVED_FROM
        | libc::IN_CREATE
        | libc::IN_DELETE
        | libc::IN_DELETE_SELF
        | libc::IN_MOVE_SELF;

    /// Directory watches intentionally omit `IN_CLOSE_WRITE`: directory mutations
    /// are already covered by `IN_MODIFY | IN_ATTRIB | IN_MOVED_TO |
    /// IN_MOVED_FROM | IN_CREATE | IN_DELETE`, while omitting `IN_CLOSE_WRITE`
    /// prevents `O_RDWR` open+close on lockfiles (e.g. `step-up/.lock`) from
    /// self-triggering a 100% CPU hot loop.
    const DIR_WATCH_MASK: u32 = libc::IN_MODIFY
        | libc::IN_ATTRIB
        | libc::IN_MOVED_TO
        | libc::IN_MOVED_FROM
        | libc::IN_CREATE
        | libc::IN_DELETE
        | libc::IN_DELETE_SELF
        | libc::IN_MOVE_SELF;

    fn new(targets: Vec<PathBuf>) -> Option<Self> {
        // SAFETY: `inotify_init1` takes only flags and returns a new fd or -1.
        let raw_fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if raw_fd < 0 {
            return None;
        }
        // SAFETY: `raw_fd` is a freshly created, valid, uniquely owned fd.
        let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
        let mut watcher = Self {
            fd,
            targets,
            watches: HashMap::new(),
            self_removed_wds: HashSet::new(),
        };
        watcher.sync_watches(&HashSet::new(), &HashSet::new());
        Some(watcher)
    }

    fn sync_watches(
        &mut self,
        revoked_wds: &HashSet<libc::c_int>,
        ignored_wds: &HashSet<libc::c_int>,
    ) {
        let empty = HashSet::new();
        // Repeat while newly appearing parent/ancestor directories are bound so
        // a child created concurrently with binding its parent is never missed.
        for pass in 0..8 {
            let revoked = if pass == 0 { revoked_wds } else { &empty };
            let ignored = if pass == 0 { ignored_wds } else { &empty };
            let mut desired = desired_watch_paths(&self.targets);
            desired.sort_by_key(|p| p.components().count());
            let desired_set: HashSet<PathBuf> = desired.iter().cloned().collect();

            let mut removed_wds = Vec::new();
            self.watches.retain(|path, entry| {
                let stale = !desired_set.contains(path)
                    || revoked.contains(&entry.wd)
                    || ignored.contains(&entry.wd)
                    || match (entry.dev_ino, path_dev_ino(path)) {
                        (Some(old), Some(cur)) => old != cur,
                        _ => true,
                    };
                if stale {
                    if !ignored.contains(&entry.wd) {
                        removed_wds.push(entry.wd);
                    }
                    false
                } else {
                    true
                }
            });

            for wd in removed_wds {
                let still_shared = self.watches.values().any(|entry| entry.wd == wd);
                if !still_shared {
                    // SAFETY: `self.fd` is a valid inotify fd and `wd` is a watch descriptor
                    // previously returned by `inotify_add_watch` that is no longer referenced.
                    let rc = unsafe { libc::inotify_rm_watch(self.fd.as_raw_fd(), wd) };
                    if rc == 0 {
                        self.self_removed_wds.insert(wd);
                    }
                }
            }

            let mut added_any = false;
            for path in desired {
                if self.watches.contains_key(&path) {
                    continue;
                }
                let Some(cpath) = path_to_cstring(&path) else {
                    continue;
                };
                let mask = if std::fs::metadata(&path).is_ok_and(|m| m.is_dir()) {
                    Self::DIR_WATCH_MASK
                } else {
                    Self::FILE_WATCH_MASK
                };
                // SAFETY: `self.fd` is a valid inotify fd and `cpath` is NUL-terminated.
                let wd =
                    unsafe { libc::inotify_add_watch(self.fd.as_raw_fd(), cpath.as_ptr(), mask) };
                if wd < 0 {
                    continue;
                }
                let dev_ino = path_dev_ino(&path);
                self.watches.insert(path, InotifyEntry { wd, dev_ino });
                added_any = true;
            }
            if !added_any {
                break;
            }
        }
    }

    fn wait_timeout(&mut self, timeout: Duration, stop: Option<&AtomicBool>) -> WatchEvent {
        let deadline = Instant::now().checked_add(timeout);
        loop {
            if is_stopped(stop) {
                return WatchEvent::Interrupted;
            }
            let remaining = deadline.map(|d| d.saturating_duration_since(Instant::now()));
            let timeout_ms = if timeout.is_zero() || remaining == Some(Duration::ZERO) {
                0
            } else {
                let slice = match (remaining, stop.is_some()) {
                    (Some(r), true) => r.min(STOP_POLL_SLICE),
                    (Some(r), false) => r,
                    (None, true) => STOP_POLL_SLICE,
                    (None, false) => Duration::from_millis(libc::c_int::MAX as u64),
                };
                slice.as_millis().clamp(1, libc::c_int::MAX as u128) as libc::c_int
            };

            let mut pfd = libc::pollfd {
                fd: self.fd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: `&mut pfd` points to 1 valid `pollfd` struct with a valid fd.
            let n = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
            if n > 0 {
                let batch = self.drain_events();
                if batch.had_real_event {
                    self.sync_watches(&batch.revoked, &batch.ignored);
                    return WatchEvent::Changed;
                }
                if is_stopped(stop) {
                    return WatchEvent::Interrupted;
                }
                if timeout.is_zero() || deadline.is_some_and(|d| Instant::now() >= d) {
                    return WatchEvent::Timeout;
                }
                continue;
            }
            if n == 0 {
                if is_stopped(stop) {
                    return WatchEvent::Interrupted;
                }
                if timeout.is_zero() || deadline.is_some_and(|d| Instant::now() >= d) {
                    return WatchEvent::Timeout;
                }
                continue;
            }

            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                if is_stopped(stop) {
                    return WatchEvent::Interrupted;
                }
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    return WatchEvent::Timeout;
                }
                continue;
            }

            if is_stopped(stop) {
                return WatchEvent::Interrupted;
            }
            let backoff = deadline.map_or(DEFAULT_POLL_INTERVAL, |d| {
                d.saturating_duration_since(Instant::now())
                    .min(DEFAULT_POLL_INTERVAL)
            });
            if !backoff.is_zero() {
                std::thread::sleep(backoff);
            }
            return if is_stopped(stop) {
                WatchEvent::Interrupted
            } else {
                WatchEvent::Timeout
            };
        }
    }

    fn drain_events(&mut self) -> InotifyDrain {
        let mut revoked = HashSet::new();
        let mut ignored = HashSet::new();
        let mut had_real_event = false;
        let mut buf = [0u8; 4096];
        let header_size = std::mem::size_of::<libc::inotify_event>();

        loop {
            // SAFETY: `self.fd` is a valid non-blocking inotify fd and `buf` is writable.
            let read_len = unsafe {
                libc::read(
                    self.fd.as_raw_fd(),
                    buf.as_mut_ptr().cast::<libc::c_void>(),
                    buf.len(),
                )
            };
            if read_len < 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                // `EAGAIN`/`EWOULDBLOCK` indicates the non-blocking queue is drained.
                break;
            }
            if read_len == 0 {
                break;
            }
            let total = read_len as usize;
            let mut offset = 0usize;
            while offset + header_size <= total {
                // SAFETY: `offset + header_size <= total <= buf.len()` and `read_unaligned`
                // safely handles arbitrary alignment in the byte buffer.
                let ev: libc::inotify_event = unsafe {
                    std::ptr::read_unaligned(buf.as_ptr().add(offset).cast::<libc::inotify_event>())
                };
                if (ev.mask & libc::IN_Q_OVERFLOW) != 0 {
                    had_real_event = true;
                    self.self_removed_wds.clear();
                } else if (ev.mask & libc::IN_IGNORED) != 0 {
                    ignored.insert(ev.wd);
                    let self_removed = self.self_removed_wds.remove(&ev.wd);
                    let other_bits = ev.mask & !libc::IN_IGNORED;
                    if !self_removed || other_bits != 0 {
                        had_real_event = true;
                    }
                } else {
                    had_real_event = true;
                    if (ev.mask & (libc::IN_DELETE_SELF | libc::IN_MOVE_SELF)) != 0 {
                        revoked.insert(ev.wd);
                    }
                }
                let step = header_size.saturating_add(ev.len as usize);
                if step == 0 {
                    break;
                }
                offset = offset.saturating_add(step);
            }
        }
        InotifyDrain {
            revoked,
            ignored,
            had_real_event,
        }
    }
}

// ---------------------------------------------------------------- Polling fallback

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileStamp {
    dev: u64,
    ino: u64,
    len: u64,
    mtime_sec: i64,
    mtime_nsec: i64,
    ctime_sec: i64,
    ctime_nsec: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TargetStamp {
    self_stamp: Option<FileStamp>,
    dir_entries: Vec<(Vec<u8>, Option<FileStamp>)>,
}

struct PollingWatcher {
    targets: Vec<PathBuf>,
    interval: Duration,
    last_snapshot: Vec<TargetStamp>,
}

impl PollingWatcher {
    fn new(targets: Vec<PathBuf>, interval: Duration) -> Self {
        let last_snapshot = snapshot_targets(&targets);
        Self {
            targets,
            interval,
            last_snapshot,
        }
    }

    fn wait_timeout(&mut self, timeout: Duration, stop: Option<&AtomicBool>) -> WatchEvent {
        if is_stopped(stop) {
            return WatchEvent::Interrupted;
        }
        let current = snapshot_targets(&self.targets);
        if current != self.last_snapshot {
            self.last_snapshot = current;
            return WatchEvent::Changed;
        }
        if timeout.is_zero() {
            return WatchEvent::Timeout;
        }

        let deadline = Instant::now().checked_add(timeout);
        loop {
            if is_stopped(stop) {
                return WatchEvent::Interrupted;
            }
            let remaining = deadline.map(|d| d.saturating_duration_since(Instant::now()));
            if remaining == Some(Duration::ZERO) {
                return WatchEvent::Timeout;
            }
            let mut sleep_for = remaining.map_or(self.interval, |r| r.min(self.interval));
            if stop.is_some() {
                sleep_for = sleep_for.min(STOP_POLL_SLICE);
            }
            std::thread::sleep(sleep_for);

            if is_stopped(stop) {
                return WatchEvent::Interrupted;
            }
            let current = snapshot_targets(&self.targets);
            if current != self.last_snapshot {
                self.last_snapshot = current;
                return WatchEvent::Changed;
            }
            if deadline.is_some_and(|d| Instant::now() >= d) {
                return WatchEvent::Timeout;
            }
        }
    }
}

fn snapshot_targets(targets: &[PathBuf]) -> Vec<TargetStamp> {
    targets.iter().map(|p| stamp_target(p)).collect()
}

fn stamp_target(path: &Path) -> TargetStamp {
    let Ok(meta) = std::fs::metadata(path) else {
        return TargetStamp {
            self_stamp: None,
            dir_entries: Vec::new(),
        };
    };
    let self_stamp = Some(meta_stamp(&meta));
    let mut dir_entries = Vec::new();
    if meta.is_dir() {
        if let Ok(rd) = std::fs::read_dir(path) {
            for entry in rd.flatten().take(MAX_POLL_DIR_ENTRIES) {
                let name = entry.file_name().into_encoded_bytes();
                let est = entry.metadata().ok().map(|m| meta_stamp(&m));
                dir_entries.push((name, est));
            }
            dir_entries.sort_by(|a, b| a.0.cmp(&b.0));
        }
    }
    TargetStamp {
        self_stamp,
        dir_entries,
    }
}

fn meta_stamp(meta: &std::fs::Metadata) -> FileStamp {
    FileStamp {
        dev: meta.dev(),
        ino: meta.ino(),
        len: meta.len(),
        mtime_sec: meta.mtime(),
        mtime_nsec: meta.mtime_nsec(),
        ctime_sec: meta.ctime(),
        ctime_nsec: meta.ctime_nsec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn native_backend_selected_on_supported_os() {
        let dir = tempfile::tempdir().unwrap();
        let watcher = PathWatcher::new(&[dir.path().to_path_buf()]);
        #[cfg(target_os = "macos")]
        assert_eq!(watcher.backend_kind(), WatchBackendKind::Kqueue);
        #[cfg(target_os = "linux")]
        assert_eq!(watcher.backend_kind(), WatchBackendKind::Inotify);
    }

    #[test]
    fn watch_detects_in_place_write() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("registry.changed");
        std::fs::write(&file, b"").unwrap();

        let mut watcher = PathWatcher::new(std::slice::from_ref(&file));
        let writer_path = file.clone();
        let writer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            std::fs::write(&writer_path, b"").unwrap();
        });

        let started = Instant::now();
        let ev = watcher.wait_timeout(Duration::from_secs(2), None);
        writer.join().unwrap();

        assert_eq!(ev, WatchEvent::Changed);
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "in-place write wakeup took too long: {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn watch_detects_missing_file_creation() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("state").join("registry.changed");

        let mut watcher = PathWatcher::new(std::slice::from_ref(&missing));
        let create_path = missing.clone();
        let writer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            std::fs::create_dir_all(create_path.parent().unwrap()).unwrap();
            std::fs::write(&create_path, b"first").unwrap();
        });

        let ev = watcher.wait_timeout(Duration::from_secs(2), None);
        writer.join().unwrap();
        assert_eq!(ev, WatchEvent::Changed);
        // Absorb any second-syscall snapshot delta if wait_timeout woke between
        // open(O_TRUNC) and write() inside std::fs::write.
        let _ = watcher.wait_timeout(Duration::ZERO, None);

        // Drain any second directory event from nested creation, then verify
        // in-place writes on the newly created file now wake the watcher directly.
        let _ = watcher.wait_timeout(Duration::from_millis(60), None);
        let write_path = missing.clone();
        let writer2 = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            std::fs::write(&write_path, b"second").unwrap();
        });
        let ev2 = watcher.wait_timeout(Duration::from_secs(2), None);
        writer2.join().unwrap();
        assert_eq!(ev2, WatchEvent::Changed);
    }

    #[test]
    fn watch_survives_atomic_rename_twice() {
        let dir = tempfile::tempdir().unwrap();
        let staging = tempfile::tempdir().unwrap();
        let target = dir.path().join("jobs.json");
        std::fs::write(&target, b"v0").unwrap();

        let mut watcher = PathWatcher::new(std::slice::from_ref(&target));

        for round in 1..=2 {
            let tmp = staging.path().join(format!("tmp-{round}"));
            std::fs::write(&tmp, format!("v{round}")).unwrap();
            let dst = target.clone();
            let mover = thread::spawn(move || {
                thread::sleep(Duration::from_millis(25));
                std::fs::rename(&tmp, &dst).unwrap();
            });
            let ev = watcher.wait_timeout(Duration::from_secs(2), None);
            mover.join().unwrap();
            assert_eq!(
                ev,
                WatchEvent::Changed,
                "rename round {round} must wake watcher"
            );
        }

        // Verify the watcher rebound to the latest inode by doing an in-place write
        // (which does not fire a parent directory event on macOS kqueue).
        let _ = watcher.wait_timeout(Duration::from_millis(50), None);
        let target_in_place = target.clone();
        let writer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(25));
            std::fs::write(&target_in_place, b"v3-in-place").unwrap();
        });
        let ev = watcher.wait_timeout(Duration::from_secs(2), None);
        writer.join().unwrap();
        assert_eq!(
            ev,
            WatchEvent::Changed,
            "in-place write after renames must wake watcher"
        );
    }

    #[test]
    fn watch_repeated_atomic_renames_do_not_leak_handles() {
        let dir = tempfile::tempdir().unwrap();
        let staging = tempfile::tempdir().unwrap();
        let target = dir.path().join("status.json");
        std::fs::write(&target, b"0").unwrap();

        let mut watcher = PathWatcher::new(std::slice::from_ref(&target));
        let initial_handles = watcher.watched_handle_count();
        assert!(initial_handles <= 2);

        for round in 1..=50 {
            let tmp = staging.path().join(format!("r-{round}"));
            std::fs::write(&tmp, format!("{round}")).unwrap();
            std::fs::rename(&tmp, &target).unwrap();
            let ev = watcher.wait_timeout(Duration::from_secs(1), None);
            assert_eq!(ev, WatchEvent::Changed, "round {round}");
            assert!(
                watcher.watched_handle_count() <= 2,
                "watched handle count grew on round {round}: {}",
                watcher.watched_handle_count()
            );
        }
        drop(watcher);
    }

    #[test]
    fn watch_detects_multi_path_directory_changes() {
        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();
        let mut watcher =
            PathWatcher::new(&[dir_a.path().to_path_buf(), dir_b.path().to_path_buf()]);

        let new_file = dir_b.path().join("proposal.md");
        let writer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            std::fs::write(&new_file, b"hello").unwrap();
        });
        let ev = watcher.wait_timeout(Duration::from_secs(2), None);
        writer.join().unwrap();
        assert_eq!(ev, WatchEvent::Changed);
        // Absorb any second-syscall snapshot delta if wait_timeout woke between
        // open(O_TRUNC) and write() inside std::fs::write.
        let _ = watcher.wait_timeout(Duration::ZERO, None);
    }

    #[test]
    fn watch_timeout_and_stop_interrupt() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("quiet");
        std::fs::write(&file, b"ok").unwrap();

        let mut watcher = PathWatcher::new(&[file]);
        let ev = watcher.wait_timeout(Duration::from_millis(80), None);
        assert_eq!(ev, WatchEvent::Timeout);

        // Pre-set stop returns Interrupted immediately.
        let stop = Arc::new(AtomicBool::new(true));
        let started = Instant::now();
        let ev = watcher.wait_timeout(Duration::from_secs(5), Some(&stop));
        assert_eq!(ev, WatchEvent::Interrupted);
        assert!(started.elapsed() < Duration::from_millis(200));

        // Background thread raising stop interrupts an active wait promptly.
        stop.store(false, Ordering::SeqCst);
        let flag = Arc::clone(&stop);
        let trigger = thread::spawn(move || {
            thread::sleep(Duration::from_millis(40));
            flag.store(true, Ordering::SeqCst);
        });
        let started = Instant::now();
        let ev = watcher.wait_timeout(Duration::from_secs(5), Some(&stop));
        trigger.join().unwrap();
        assert_eq!(ev, WatchEvent::Interrupted);
        assert!(started.elapsed() < Duration::from_millis(500));
    }

    #[test]
    fn polling_fallback_detects_write_and_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("registry.changed");
        std::fs::write(&file, b"").unwrap();

        let mut watcher =
            PathWatcher::new_polling(std::slice::from_ref(&file), Duration::from_millis(30));
        assert_eq!(watcher.backend_kind(), WatchBackendKind::Polling);

        // Quiet period -> Timeout.
        assert_eq!(
            watcher.wait_timeout(Duration::from_millis(70), None),
            WatchEvent::Timeout
        );

        // In-place write -> Changed.
        let writer_path = file.clone();
        let writer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(25));
            std::fs::write(&writer_path, b"updated").unwrap();
        });
        let ev = watcher.wait_timeout(Duration::from_secs(2), None);
        writer.join().unwrap();
        assert_eq!(ev, WatchEvent::Changed);
        // Absorb any second-syscall snapshot delta if wait_timeout woke between
        // open(O_TRUNC) and write() inside std::fs::write.
        let _ = watcher.wait_timeout(Duration::ZERO, None);

        // Stop flag -> Interrupted.
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let trigger = thread::spawn(move || {
            thread::sleep(Duration::from_millis(25));
            flag.store(true, Ordering::SeqCst);
        });
        let ev = watcher.wait_timeout(Duration::from_secs(5), Some(&stop));
        trigger.join().unwrap();
        assert_eq!(ev, WatchEvent::Interrupted);
    }

    #[test]
    fn huge_duration_does_not_panic_in_native_or_polling_watcher() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("huge-timeout");
        std::fs::write(&file, b"ok").unwrap();

        for mut watcher in [
            PathWatcher::new(std::slice::from_ref(&file)),
            PathWatcher::new_polling(std::slice::from_ref(&file), Duration::from_millis(20)),
        ] {
            let stop = Arc::new(AtomicBool::new(false));
            let flag = Arc::clone(&stop);
            let trigger = thread::spawn(move || {
                thread::sleep(Duration::from_millis(30));
                flag.store(true, Ordering::SeqCst);
            });
            let ev = watcher.wait_timeout(Duration::MAX, Some(&stop));
            trigger.join().unwrap();
            assert_eq!(ev, WatchEvent::Interrupted);
        }

        // Also confirm native watcher with `Duration::MAX` and `stop = None` wakes on write without panic.
        let mut watcher = PathWatcher::new(std::slice::from_ref(&file));
        let writer_path = file.clone();
        let writer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            std::fs::write(&writer_path, b"changed").unwrap();
        });
        let ev = watcher.wait_timeout(Duration::MAX, None);
        writer.join().unwrap();
        assert_eq!(ev, WatchEvent::Changed);
    }

    #[test]
    fn dir_watch_ignores_lockfile_open_close_and_rename_has_no_spurious_wakeup() {
        let dir = tempfile::tempdir().unwrap();
        // Watch a subdirectory so its parent (`dir.path()`) is isolated from
        // concurrent tests creating tempdirs in the OS temp root.
        let watched = dir.path().join("watched");
        std::fs::create_dir(&watched).unwrap();
        let lock = watched.join(".lock");
        std::fs::write(&lock, b"").unwrap();

        let mut dir_watcher = PathWatcher::new(&[watched]);
        // Opening an existing lockfile O_RDWR and closing without writing must not
        // self-trigger directory watches (regression guard for Linux IN_CLOSE_WRITE).
        {
            let _f = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&lock)
                .unwrap();
        }
        assert_eq!(
            dir_watcher.wait_timeout(Duration::from_millis(80), None),
            WatchEvent::Timeout
        );

        // After an atomic rename rebinds a watched file, no spurious second wakeup
        // (e.g. from self-removed Linux IN_IGNORED) should fire when quiet.
        let staging = dir.path().join("staging");
        let target_dir = dir.path().join("target");
        std::fs::create_dir(&staging).unwrap();
        std::fs::create_dir(&target_dir).unwrap();
        let target = target_dir.join("state.json");
        std::fs::write(&target, b"v1").unwrap();
        let mut file_watcher = PathWatcher::new(std::slice::from_ref(&target));
        let tmp = staging.join("tmp");
        std::fs::write(&tmp, b"v2").unwrap();
        std::fs::rename(&tmp, &target).unwrap();
        assert_eq!(
            file_watcher.wait_timeout(Duration::from_secs(1), None),
            WatchEvent::Changed
        );
        assert_eq!(
            file_watcher.wait_timeout(Duration::from_millis(80), None),
            WatchEvent::Timeout
        );
    }
}

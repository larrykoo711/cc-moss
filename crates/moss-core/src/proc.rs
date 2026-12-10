//! Process liveness, robust against pid reuse.

use std::process::{Command, Output};
use std::time::Duration;

use crate::command::{output_with_timeout, run_with_timeout};

const PS_TIMEOUT: Duration = Duration::from_millis(500);

/// Start times read from `/proc` carry this prefix, so they are never
/// confused with a `ps` start time recorded by an earlier version.
const PROC_PREFIX: &str = "proc:";

/// The process start time, or `None` if the pid is gone or it cannot be
/// read in time. Only compared for equality.
///
/// On Linux it is `/proc/<pid>/stat`'s start time (no process spawned).
/// Elsewhere it comes from `ps`, rendered in a fixed locale and timezone:
/// hooks and `ls` may run under different environments (F13).
pub fn start_time(pid: u32) -> Option<String> {
    match proc_start_time(pid) {
        ProcFs::Start(s) => Some(s),
        ProcFs::Gone => None,
        ProcFs::Unavailable => ps_start_time(pid),
    }
}

fn ps_start_time(pid: u32) -> Option<String> {
    match ps_liveness(pid, None) {
        (Liveness::Alive, start) => start,
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Liveness {
    Alive,
    Dead,
    /// The start time could not be read (`ps` too slow, missing, or not
    /// understanding the flags): we cannot tell.
    Unknown,
}

/// Whether `pid` is still the recorded process. A missing pid is dead; a pid
/// whose start time differs from the recorded one is another process (dead).
pub fn liveness(pid: u32, recorded_start: Option<&str>) -> Liveness {
    let from_proc = !matches!(recorded_start, Some(r) if !r.starts_with(PROC_PREFIX));
    if from_proc {
        match proc_start_time(pid) {
            ProcFs::Start(now) => return compare(&now, recorded_start),
            ProcFs::Gone => return Liveness::Dead,
            ProcFs::Unavailable => {}
        }
    }
    // A `/proc` start time cannot be compared with `ps` output; with `/proc`
    // gone, only ask whether the pid exists.
    let recorded_start = recorded_start.filter(|r| !r.starts_with(PROC_PREFIX));
    ps_liveness(pid, recorded_start).0
}

fn compare(now: &str, recorded_start: Option<&str>) -> Liveness {
    match recorded_start {
        Some(then) if then != now => Liveness::Dead,
        _ => Liveness::Alive,
    }
}

/// Liveness from `ps`, plus the start time it printed. On macOS the kernel
/// answers first, with the same start time `ps` would print: `ls` asked `ps`
/// once per session, about 8 ms each, most of its 1.5 s with 90 sessions.
fn ps_liveness(pid: u32, recorded_start: Option<&str>) -> (Liveness, Option<String>) {
    match kernel_info(pid) {
        Kernel::Found { zombie: true, .. } | Kernel::Gone => return (Liveness::Dead, None),
        Kernel::Found { start, .. } => return (compare(&start, recorded_start), Some(start)),
        Kernel::Unavailable => {}
    }
    let out = run_with_timeout(
        Command::new("ps")
            .args(["-o", "stat=", "-o", "lstart=", "-p", &pid.to_string()])
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .env("TZ", "UTC0"),
        PS_TIMEOUT,
    );
    classify_ps(out.ok().as_ref(), recorded_start)
}

/// Read a `ps -o stat= -o lstart= -p PID` result: the state, then the start
/// time. A zombie (state `Z`: exited, not yet reaped, common in containers
/// without an init process) is dead. A pid that is gone makes `ps` exit
/// non-zero quietly. A `ps` that complains on stderr (busybox knows neither
/// `-p` nor `lstart`) says nothing about the process, so that is unknown:
/// calling a live session dead would let restore run it twice.
fn classify_ps(out: Option<&Output>, recorded_start: Option<&str>) -> (Liveness, Option<String>) {
    let Some(out) = out else {
        return (Liveness::Unknown, None);
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let text = text.trim();
    if out.status.success() && !text.is_empty() {
        let (state, now) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        if state.starts_with('Z') {
            return (Liveness::Dead, None);
        }
        let now = now.trim();
        if now.is_empty() {
            return (Liveness::Unknown, None);
        }
        return (compare(now, recorded_start), Some(now.to_string()));
    }
    if !out.stderr.iter().all(u8::is_ascii_whitespace) {
        return (Liveness::Unknown, None);
    }
    (Liveness::Dead, None)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Debug, PartialEq, Eq)]
enum ProcFs {
    Start(String),
    /// `/proc` works but has no such pid.
    Gone,
    /// No usable `/proc` (not Linux, or not mounted): ask `ps`.
    Unavailable,
}

#[cfg(target_os = "linux")]
fn proc_start_time(pid: u32) -> ProcFs {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => parse_proc_stat(&stat),
        Err(_) if std::path::Path::new("/proc/self/stat").exists() => ProcFs::Gone,
        Err(_) => ProcFs::Unavailable,
    }
}

#[cfg(not(target_os = "linux"))]
fn proc_start_time(_pid: u32) -> ProcFs {
    ProcFs::Unavailable
}

/// Field 22 of `/proc/<pid>/stat` (start time in clock ticks after boot).
/// The command name (field 2) may contain spaces and parentheses, so fields
/// are counted from the last `)`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_proc_stat(stat: &str) -> ProcFs {
    let Some(close) = stat.rfind(')') else {
        return ProcFs::Unavailable;
    };
    // Fields from 3 on: the state, …, the start time as the 20th.
    let fields: Vec<&str> = stat[close + 1..].split_whitespace().collect();
    // A zombie has exited and only waits to be reaped (containers without
    // an init process may never reap it): it is gone.
    if matches!(fields.first(), Some(&"Z") | Some(&"X")) {
        return ProcFs::Gone;
    }
    match fields.get(19) {
        Some(ticks) if ticks.parse::<u64>().is_ok() => {
            ProcFs::Start(format!("{PROC_PREFIX}{ticks}"))
        }
        _ => ProcFs::Unavailable,
    }
}

/// True unless the process is known to be gone. An unanswered `ps` counts as
/// alive: offering a live session for restore would run it twice.
pub fn is_alive(pid: u32, recorded_start: Option<&str>) -> bool {
    liveness(pid, recorded_start) != Liveness::Dead
}

/// A cheap first look, for checks that run often: `false` when `pid` is
/// surely gone or has exited but is not reaped yet (a zombie), so callers ask
/// [`is_alive`] only then. `kill(pid, 0)` alone counts zombies as running, and
/// a session killed under a parent that doesn't reap it was never reported as
/// dropped. Linux reads `/proc`; macOS asks the kernel for the process state.
pub fn may_be_running(pid: u32) -> bool {
    let Ok(raw) = libc::pid_t::try_from(pid) else {
        return false;
    };
    match proc_start_time(pid) {
        ProcFs::Start(_) => return true,
        ProcFs::Gone => return false,
        ProcFs::Unavailable => {}
    }
    // SAFETY: signal 0 only checks that the process exists.
    let r = unsafe { libc::kill(raw, 0) };
    let exists = r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM);
    exists && !kernel_says_zombie(raw)
}

/// Exited but not reaped, or not answering (a zombie has no task to
/// describe): either way, let the closer look decide.
fn kernel_says_zombie(pid: libc::pid_t) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    !matches!(kernel_info(pid as u32), Kernel::Found { zombie: false, .. })
}

/// What the kernel says about a pid, without starting `ps`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, PartialEq, Eq)]
enum Kernel {
    /// The process, its start time as `ps -o lstart=` prints it.
    Found { zombie: bool, start: String },
    /// No such process.
    Gone,
    /// Not answered (another user's process, another system): ask `ps`.
    Unavailable,
}

#[cfg(target_os = "macos")]
fn kernel_info(pid: u32) -> Kernel {
    let Ok(raw) = libc::pid_t::try_from(pid) else {
        return Kernel::Unavailable;
    };
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: the buffer is a zeroed proc_bsdinfo of exactly `size` bytes.
    let got = unsafe {
        libc::proc_pidinfo(
            raw,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    if got != size {
        return match std::io::Error::last_os_error().raw_os_error() {
            Some(libc::ESRCH) => Kernel::Gone,
            _ => Kernel::Unavailable,
        };
    }
    match i64::try_from(info.pbi_start_tvsec).ok().and_then(ps_lstart) {
        Some(start) => Kernel::Found {
            zombie: info.pbi_status == libc::SZOMB,
            start,
        },
        None => Kernel::Unavailable,
    }
}

#[cfg(not(target_os = "macos"))]
fn kernel_info(_pid: u32) -> Kernel {
    Kernel::Unavailable
}

/// A start time in seconds, written as `ps -o lstart=` writes it under
/// `LC_ALL=C TZ=UTC0` (`%c`), so it compares equal to times recorded by `ps`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn ps_lstart(secs: i64) -> Option<String> {
    let at = time::OffsetDateTime::from_unix_timestamp(secs).ok()?;
    let short = |name: String| name.chars().take(3).collect::<String>();
    Some(format!(
        "{} {} {:>2} {:02}:{:02}:{:02} {}",
        short(at.weekday().to_string()),
        short(at.month().to_string()),
        at.day(),
        at.hour(),
        at.minute(),
        at.second(),
        at.year()
    ))
}

/// Parse a UTC `ps -o lstart=` timestamp (as written by [`start_time`] on macOS
/// and BSD) back to Unix epoch seconds. Returns `None` for Linux `proc:` ticks
/// or unrecognized formats.
pub fn parse_start_time_secs(recorded: &str) -> Option<i64> {
    if recorded.starts_with(PROC_PREFIX) {
        return None;
    }
    // Example: "Tue Dec  1 10:10:59 2026"
    let parts: Vec<&str> = recorded.split_whitespace().collect();
    if parts.len() != 5 {
        return None;
    }
    let month = match parts[1] {
        "Jan" => time::Month::January,
        "Feb" => time::Month::February,
        "Mar" => time::Month::March,
        "Apr" => time::Month::April,
        "May" => time::Month::May,
        "Jun" => time::Month::June,
        "Jul" => time::Month::July,
        "Aug" => time::Month::August,
        "Sep" => time::Month::September,
        "Oct" => time::Month::October,
        "Nov" => time::Month::November,
        "Dec" => time::Month::December,
        _ => return None,
    };
    let day: u8 = parts[2].parse().ok()?;
    let year: i32 = parts[4].parse().ok()?;
    let mut hms = parts[3].split(':');
    let hour: u8 = hms.next()?.parse().ok()?;
    let minute: u8 = hms.next()?.parse().ok()?;
    let second: u8 = hms.next()?.parse().ok()?;
    if hms.next().is_some() {
        return None;
    }
    let date = time::Date::from_calendar_date(year, month, day).ok()?;
    let clock = time::Time::from_hms(hour, minute, second).ok()?;
    Some(
        time::PrimitiveDateTime::new(date, clock)
            .assume_utc()
            .unix_timestamp(),
    )
}

/// Resolve a recorded [`start_time`] value back to Unix epoch seconds across platforms:
/// - macOS / BSD `ps -o lstart=` timestamps via [`parse_start_time_secs`];
/// - Linux `proc:<ticks>` values via cached [`boot_time_ms`] and `_SC_CLK_TCK`.
pub fn start_time_epoch_secs(recorded: &str) -> Option<i64> {
    if let Some(rest) = recorded.strip_prefix(PROC_PREFIX) {
        #[cfg(target_os = "linux")]
        {
            let boot_secs = boot_time_ms()? / 1000;
            let clk_tck = linux_clk_tck()?;
            return proc_ticks_to_epoch_secs(rest, boot_secs, clk_tck);
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = rest;
            return None;
        }
    }
    parse_start_time_secs(recorded)
}

#[cfg(target_os = "linux")]
fn linux_clk_tck() -> Option<i64> {
    // SAFETY: `sysconf(_SC_CLK_TCK)` is thread-safe and takes no pointers.
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    (hz > 0).then_some(hz as i64)
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn proc_ticks_to_epoch_secs(ticks_str: &str, boot_secs: i64, clk_tck: i64) -> Option<i64> {
    if clk_tck <= 0 {
        return None;
    }
    let ticks: u64 = ticks_str.parse().ok()?;
    let delta = i64::try_from(ticks / (clk_tck as u64)).ok()?;
    boot_secs.checked_add(delta)
}

/// When the machine booted, in Unix milliseconds; cached. `None` if unknown.
pub fn boot_time_ms() -> Option<i64> {
    static BOOT: std::sync::OnceLock<Option<i64>> = std::sync::OnceLock::new();
    *BOOT.get_or_init(read_boot_time_ms)
}

#[cfg(target_os = "macos")]
fn read_boot_time_ms() -> Option<i64> {
    // "{ sec = 1792026888, usec = 76729 } Thu Oct 15 09:14:48 2026"
    let out = output_with_timeout(
        Command::new("sysctl").args(["-n", "kern.boottime"]),
        PS_TIMEOUT,
    )?;
    let text = String::from_utf8_lossy(&out.stdout);
    let sec = text.split("sec = ").nth(1)?.split(',').next()?.trim();
    sec.parse::<i64>().ok().map(|s| s * 1000)
}

#[cfg(not(target_os = "macos"))]
fn read_boot_time_ms() -> Option<i64> {
    let stat = std::fs::read_to_string("/proc/stat").ok()?;
    let line = stat.lines().find(|l| l.starts_with("btime "))?;
    line[6..].trim().parse::<i64>().ok().map(|s| s * 1000)
}

/// Every process's parent, from one `ps` call.
pub fn parents() -> std::collections::HashMap<u32, u32> {
    let Some(out) = output_with_timeout(
        Command::new("ps").args(["-A", "-o", "pid=,ppid="]),
        Duration::from_secs(2),
    ) else {
        return Default::default();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            Some((f.next()?.parse().ok()?, f.next()?.parse().ok()?))
        })
        .collect()
}

/// One row from a single-shot process table snapshot (`ps -ww -A -o pid=,ppid=,stat=,args=`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessRow {
    pub pid: u32,
    pub ppid: u32,
    pub stat: String,
    pub args: String,
}

/// Capture all live (non-zombie) processes in a single `ps` invocation so
/// callers probing many sessions never fork `ps` per slot.
pub fn process_table() -> Vec<ProcessRow> {
    let Some(out) = output_with_timeout(
        Command::new("ps")
            .args(["-ww", "-A", "-o", "pid=,ppid=,stat=,args="])
            .env("LC_ALL", "C"),
        Duration::from_secs(2),
    ) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    parse_process_table(&String::from_utf8_lossy(&out.stdout))
}

/// Parse stdout from `ps -ww -A -o pid=,ppid=,stat=,args=`, skipping malformed
/// lines and zombie/dead (`Z`/`X`) rows.
pub fn parse_process_table(stdout: &str) -> Vec<ProcessRow> {
    let mut rows = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((pid_str, rest)) = trimmed.split_once(char::is_whitespace) else {
            continue;
        };
        let Ok(pid) = pid_str.parse::<u32>() else {
            continue;
        };
        let rest = rest.trim_start();
        let Some((ppid_str, rest)) = rest.split_once(char::is_whitespace) else {
            continue;
        };
        let Ok(ppid) = ppid_str.parse::<u32>() else {
            continue;
        };
        let rest = rest.trim_start();
        let Some((stat, args)) = rest.split_once(char::is_whitespace) else {
            continue;
        };
        if stat.starts_with('Z') || stat.starts_with('X') {
            continue;
        }
        let args = args.trim();
        if args.is_empty() {
            continue;
        }
        rows.push(ProcessRow {
            pid,
            ppid,
            stat: stat.to_string(),
            args: args.to_string(),
        });
    }
    rows
}

/// One step in a process's ancestor chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ancestor {
    pub pid: u32,
    pub ppid: u32,
    /// Unabbreviated executable basename (`ps -o ucomm=`, never `comm=` which
    /// macOS truncates to 16 characters of the full path).
    pub ucomm: String,
}

/// Walk up the process tree starting at `start_pid` for at most `max_hops`
/// entries, returning each ancestor's `(pid, ppid, ucomm)`.
///
/// Uses `ps -o ppid=,ucomm= -p <pid>` rather than `comm=`, which macOS
/// truncates to 16 characters (P2 probe).
pub fn ancestors(start_pid: u32, max_hops: usize) -> Vec<Ancestor> {
    let mut chain = Vec::with_capacity(max_hops);
    let mut pid = start_pid;
    let mut visited = std::collections::HashSet::with_capacity(max_hops);
    for _ in 0..max_hops {
        if pid == 0 || !visited.insert(pid) {
            break;
        }
        let Some(out) = output_with_timeout(
            Command::new("ps")
                .args(["-o", "ppid=,ucomm=", "-p", &pid.to_string()])
                .env("LC_ALL", "C"),
            PS_TIMEOUT,
        ) else {
            break;
        };
        if !out.status.success() {
            break;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let Some((ppid, ucomm)) = parse_ppid_ucomm(&text) else {
            break;
        };
        chain.push(Ancestor { pid, ppid, ucomm });
        if ppid == 0 || ppid == pid {
            break;
        }
        pid = ppid;
    }
    chain
}

fn parse_ppid_ucomm(output: &str) -> Option<(u32, String)> {
    let line = output.lines().map(str::trim).find(|l| !l.is_empty())?;
    let (ppid_str, ucomm) = line.split_once(char::is_whitespace)?;
    let ppid = ppid_str.parse::<u32>().ok()?;
    let ucomm = ucomm.trim();
    if ucomm.is_empty() {
        return None;
    }
    Some((ppid, ucomm.to_string()))
}

/// Full untruncated command line of `pid` (`ps -ww -o args= -p <pid>`).
pub fn command_args(pid: u32) -> Option<String> {
    let out = output_with_timeout(
        Command::new("ps")
            .args(["-ww", "-o", "args=", "-p", &pid.to_string()])
            .env("LC_ALL", "C"),
        PS_TIMEOUT,
    )?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// The executable image reported by the OS, not a mutable argv/title word.
pub fn executable(pid: u32) -> Option<std::path::PathBuf> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_link(format!("/proc/{pid}/exe")).ok()
    }
    #[cfg(target_os = "macos")]
    {
        let mut path = vec![0u8; 4096];
        // SAFETY: writable owned buffer of the supplied size; no process mutation.
        let size = unsafe {
            libc::proc_pidpath(
                pid as libc::c_int,
                path.as_mut_ptr().cast(),
                path.len() as u32,
            )
        };
        if size <= 0 {
            return None;
        }
        let end = path.iter().position(|byte| *byte == 0)?;
        use std::os::unix::ffi::OsStrExt;
        Some(std::path::PathBuf::from(std::ffi::OsStr::from_bytes(
            &path[..end],
        )))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    fn ps_out(code: i32, stdout: &str, stderr: &str) -> Output {
        Output {
            status: std::process::ExitStatus::from_raw(code << 8),
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
        }
    }

    const START: &str = "Thu Oct 15 09:14:48 2026";

    #[test]
    fn start_time_is_written_the_way_ps_writes_it() {
        // `%c` in the C locale: the day of the month padded with a space.
        assert_eq!(ps_lstart(0).as_deref(), Some("Thu Jan  1 00:00:00 1970"));
        assert_eq!(
            ps_lstart(1_792_056_888).as_deref(),
            Some("Thu Oct 15 09:34:48 2026")
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn kernel_start_time_matches_ps() {
        let pid = std::process::id();
        let out = Command::new("ps")
            .args(["-o", "lstart=", "-p", &pid.to_string()])
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .env("TZ", "UTC0")
            .output()
            .unwrap();
        let ps = String::from_utf8_lossy(&out.stdout).trim().to_string();
        assert_eq!(
            kernel_info(pid),
            Kernel::Found {
                zombie: false,
                start: ps
            }
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn kernel_knows_a_reaped_child_is_gone() {
        let mut child = Command::new("/usr/bin/true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        assert_eq!(kernel_info(pid), Kernel::Gone);
        assert_eq!(liveness(pid, Some(START)), Liveness::Dead);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn kernel_sees_a_zombie_as_dead() {
        let mut child = Command::new("/usr/bin/true").spawn().unwrap();
        let pid = child.id();
        std::thread::sleep(Duration::from_millis(300)); // exited, not reaped
        assert_eq!(liveness(pid, None), Liveness::Dead);
        child.wait().unwrap();
    }

    #[test]
    fn ps_that_rejects_the_flags_is_unknown_not_dead() {
        let busybox = ps_out(
            1,
            "",
            "ps: invalid option -- 'p'\nBusyBox v1.36.1 multi-call binary.\n",
        );
        assert_eq!(
            classify_ps(Some(&busybox), Some(START)).0,
            Liveness::Unknown
        );
        let bad_field = ps_out(1, "", "ps: bad -o argument 'lstart'\n");
        assert_eq!(classify_ps(Some(&bad_field), None).0, Liveness::Unknown);
    }

    #[test]
    fn quiet_ps_failure_is_dead() {
        assert_eq!(
            classify_ps(Some(&ps_out(1, "", "")), Some(START)).0,
            Liveness::Dead
        );
    }

    #[test]
    fn ps_start_time_is_compared() {
        let out = ps_out(0, &format!("Ss   {START}\n"), "");
        assert_eq!(
            classify_ps(Some(&out), Some(START)),
            (Liveness::Alive, Some(START.to_string()))
        );
        assert_eq!(classify_ps(Some(&out), Some("other")).0, Liveness::Dead);
        assert_eq!(classify_ps(Some(&out), None).0, Liveness::Alive);
        assert_eq!(
            classify_ps(None, Some(START)).0,
            Liveness::Unknown,
            "timeout"
        );
    }

    #[test]
    fn proc_stat_start_time_survives_odd_command_names() {
        let tail = "S 1 4242 4242 0 -1 4194560 1234 0 0 0 10 5 0 0 20 0 3 0 987654 1000000 500";
        let start = ProcFs::Start("proc:987654".into());
        assert_eq!(parse_proc_stat(&format!("4242 (claude) {tail}")), start);
        assert_eq!(
            parse_proc_stat(&format!("4242 (a) b (c) {tail}")),
            start,
            "a `)` inside the name"
        );
        assert_eq!(
            parse_proc_stat("4242 (claude) S 1"),
            ProcFs::Unavailable,
            "truncated"
        );
        assert_eq!(parse_proc_stat("garbage"), ProcFs::Unavailable);
    }

    #[test]
    fn a_zombie_may_not_be_running() {
        assert!(may_be_running(std::process::id()));
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        // Not waited for: it exits and stays a zombie until reaped below.
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while liveness(pid, None) != Liveness::Dead {
            assert!(std::time::Instant::now() < until, "no zombie");
            std::thread::sleep(Duration::from_millis(20));
        }
        // SAFETY: signal 0 only checks; the zombie still holds its pid.
        assert_eq!(unsafe { libc::kill(pid as libc::pid_t, 0) }, 0, "a zombie");
        assert!(!may_be_running(pid));
        child.wait().unwrap();
        assert!(!may_be_running(pid));
    }

    #[test]
    fn zombies_are_dead() {
        let tail = "1 4242 4242 0 -1 4194560 1234 0 0 0 10 5 0 0 20 0 3 0 987654 0 0";
        assert_eq!(
            parse_proc_stat(&format!("4242 (claude) Z {tail}")),
            ProcFs::Gone
        );
        assert_eq!(
            parse_proc_stat(&format!("4242 (Z) S {tail}")),
            ProcFs::Start("proc:987654".into()),
            "a name that looks like a state"
        );
        let zombie = ps_out(0, &format!("Z+   {START}\n"), "");
        assert_eq!(classify_ps(Some(&zombie), Some(START)).0, Liveness::Dead);
    }

    #[test]
    fn start_time_round_trips_through_liveness() {
        let me = std::process::id();
        let start = start_time(me).expect("own start time");
        if cfg!(target_os = "linux") {
            assert!(start.starts_with(PROC_PREFIX), "{start}");
        }
        assert_eq!(liveness(me, Some(&start)), Liveness::Alive);
        if cfg!(target_os = "linux") {
            assert_eq!(liveness(me, Some("proc:1")), Liveness::Dead);
        }
        assert_eq!(
            liveness(me, Some("Thu Jan  1 00:00:00 1970")),
            Liveness::Dead,
            "a `ps` start time from an earlier version still compares"
        );
    }

    #[test]
    fn parse_start_time_secs_round_trips_ps_lstart() {
        for secs in [0_i64, 1_796_119_859, 1_796_538_188] {
            let formatted = ps_lstart(secs).unwrap();
            assert_eq!(parse_start_time_secs(&formatted), Some(secs), "{formatted}");
        }
        assert_eq!(parse_start_time_secs("proc:987654"), None);
        assert_eq!(parse_start_time_secs("not a timestamp"), None);
    }

    #[test]
    fn start_time_epoch_secs_resolves_proc_ticks_and_current_process() {
        assert_eq!(
            proc_ticks_to_epoch_secs("12345", 1_700_000_000, 100),
            Some(1_700_000_123)
        );
        assert_eq!(proc_ticks_to_epoch_secs("bad", 1_700_000_000, 100), None);
        assert_eq!(proc_ticks_to_epoch_secs("12345", 1_700_000_000, 0), None);

        let me = std::process::id();
        let start = start_time(me).expect("own start time");
        let epoch = start_time_epoch_secs(&start).expect("own start epoch secs");
        let now_secs = crate::slot::now_ms() / 1000;
        assert!(
            epoch > 1_700_000_000 && epoch <= now_secs + 5,
            "unexpected epoch {epoch} vs now {now_secs} (raw={start})"
        );
    }

    #[test]
    fn parse_process_table_parses_rows_and_skips_zombies() {
        let sample = "\
  PID  PPID STAT ARGS
    1     0 Ss   /sbin/launchd
  100     1 S+   /opt/homebrew/bin/zsh -c npm run dev
  101   100 Sl   /usr/bin/node /work/my app/server.js --port 3000
  102   100 Z    <defunct>
  103   100 Z+   (sleep)
  104   100 X    [dead]
  105   100 S
  bad   100 S    /bin/echo nope
";
        let rows = parse_process_table(sample);
        assert_eq!(
            rows,
            vec![
                ProcessRow {
                    pid: 1,
                    ppid: 0,
                    stat: "Ss".into(),
                    args: "/sbin/launchd".into(),
                },
                ProcessRow {
                    pid: 100,
                    ppid: 1,
                    stat: "S+".into(),
                    args: "/opt/homebrew/bin/zsh -c npm run dev".into(),
                },
                ProcessRow {
                    pid: 101,
                    ppid: 100,
                    stat: "Sl".into(),
                    args: "/usr/bin/node /work/my app/server.js --port 3000".into(),
                },
            ]
        );
    }
}

//! Unified bounded subprocess runner with process-group isolation (`setpgid`),
//! capped stdout/stderr drain threads (preventing OOM and pipe deadlocks), and
//! graceful `SIGTERM` -> 350ms grace -> `killpg(SIGKILL)` timeout escalation.

use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Default per-stream capture cap (4 MiB).
pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;

/// Grace period between `SIGTERM` and `SIGKILL` on timeout.
pub const TERM_GRACE_PERIOD: Duration = Duration::from_millis(350);

/// Result of [`run_bounded`].
#[derive(Debug, Clone)]
pub struct RunOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub timed_out: bool,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
}

struct DrainResult {
    bytes: Vec<u8>,
    truncated: bool,
}

/// Run `cmd` in its own process group (`setpgid(0, 0)`), capturing at most
/// `max_bytes` from stdout and `max_bytes` from stderr (continuing to drain any
/// excess bytes so the child never blocks on a full pipe), and enforcing
/// `timeout` with `SIGTERM` -> 350ms grace -> `killpg(SIGKILL)`.
pub fn run_bounded(
    cmd: &mut Command,
    timeout: Duration,
    max_bytes: usize,
) -> io::Result<RunOutput> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    // SAFETY: `setpgid(0, 0)` is async-signal-safe (POSIX.1-2008) and isolates the
    // child and all its descendants into a dedicated process group whose PGID equals
    // the child's PID so timeout escalation kills the whole tree cleanly.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setpgid(0, 0) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let mut child = cmd.spawn()?;
    let pid = child.id() as libc::pid_t;
    let deadline = Instant::now() + timeout;

    let stdout_rx = spawn_bounded_drain(child.stdout.take(), max_bytes);
    let stderr_rx = spawn_bounded_drain(child.stderr.take(), max_bytes);

    let mut timed_out = false;
    let status = loop {
        match child.try_wait()? {
            Some(status) => break status,
            None if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(5));
            }
            None => {
                timed_out = true;
                // Step 1: Graceful SIGTERM to the entire process group.
                // SAFETY: `pid` is a live child process group leader created by `setpgid(0, 0)`.
                unsafe {
                    libc::killpg(pid, libc::SIGTERM);
                }
                let grace_deadline = Instant::now() + TERM_GRACE_PERIOD;
                let exited = loop {
                    if let Some(st) = child.try_wait()? {
                        break Some(st);
                    }
                    if Instant::now() >= grace_deadline {
                        break None;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                };
                if let Some(st) = exited {
                    break st;
                }
                // Step 2: Hard SIGKILL to the entire process group + direct child fallback.
                // SAFETY: `pid` is still owned by this parent until `child.wait()`.
                unsafe {
                    libc::killpg(pid, libc::SIGKILL);
                }
                let _ = child.kill();
                break child.wait()?;
            }
        }
    };

    // Collect drained streams with a short post-exit wait so a leaked grandchild
    // outside the process group can never hang the caller forever.
    let drain_wait = Duration::from_millis(500);
    let stdout_res = stdout_rx.recv_timeout(drain_wait).unwrap_or(DrainResult {
        bytes: Vec::new(),
        truncated: false,
    });
    let stderr_res = stderr_rx.recv_timeout(drain_wait).unwrap_or(DrainResult {
        bytes: Vec::new(),
        truncated: false,
    });

    Ok(RunOutput {
        status,
        stdout: stdout_res.bytes,
        stderr: stderr_res.bytes,
        timed_out,
        stdout_truncated: stdout_res.truncated,
        stderr_truncated: stderr_res.truncated,
    })
}

fn spawn_bounded_drain<R: Read + Send + 'static>(
    pipe: Option<R>,
    max_bytes: usize,
) -> mpsc::Receiver<DrainResult> {
    let (tx, rx) = mpsc::channel();
    match pipe {
        Some(mut reader) => {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let mut truncated = false;
                let mut chunk = [0u8; 8192];
                loop {
                    match reader.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => {
                            let remaining = max_bytes.saturating_sub(buf.len());
                            if remaining > 0 {
                                let take = n.min(remaining);
                                buf.extend_from_slice(&chunk[..take]);
                                if n > take {
                                    truncated = true;
                                }
                            } else {
                                truncated = true;
                            }
                        }
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
                let _ = tx.send(DrainResult {
                    bytes: buf,
                    truncated,
                });
            });
        }
        None => {
            let _ = tx.send(DrainResult {
                bytes: Vec::new(),
                truncated: false,
            });
        }
    }
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_exit_captures_stdout_and_stderr() {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "printf 'hello out'; printf 'hello err' >&2"]);
        let out = run_bounded(&mut cmd, Duration::from_secs(5), DEFAULT_MAX_OUTPUT_BYTES).unwrap();
        assert!(out.status.success());
        assert!(!out.timed_out);
        assert!(!out.stdout_truncated);
        assert!(!out.stderr_truncated);
        assert_eq!(out.stdout, b"hello out");
        assert_eq!(out.stderr, b"hello err");
    }

    #[test]
    fn timeout_escalates_sigterm_to_sigkill_on_process_group() {
        let mut cmd = Command::new("/bin/sh");
        // Trap SIGTERM so SIGKILL escalation must terminate both shell and child sleep.
        cmd.args(["-c", "trap '' TERM; sleep 30"]);
        let start = Instant::now();
        let out = run_bounded(
            &mut cmd,
            Duration::from_millis(150),
            DEFAULT_MAX_OUTPUT_BYTES,
        )
        .unwrap();
        let elapsed = start.elapsed();
        assert!(out.timed_out);
        assert!(!out.status.success());
        assert!(
            elapsed < Duration::from_secs(4),
            "timeout escalation took too long: {elapsed:?}"
        );
    }

    #[test]
    fn output_cap_truncates_without_deadlocking_child() {
        let mut cmd = Command::new("/bin/sh");
        // Write ~131 KiB (larger than typical 64 KiB OS pipe buffer) to verify continuous drain.
        cmd.args([
            "-c",
            "dd if=/dev/zero bs=1024 count=128 2>/dev/null | tr '\\0' 'A'",
        ]);
        let out = run_bounded(&mut cmd, Duration::from_secs(5), 1024).unwrap();
        assert!(out.status.success());
        assert!(!out.timed_out);
        assert!(out.stdout_truncated);
        assert!(!out.stderr_truncated);
        assert_eq!(out.stdout.len(), 1024);
        assert!(out.stdout.iter().all(|&b| b == b'A'));
    }
}

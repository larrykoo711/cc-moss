use std::process::Command;
use std::time::{Duration, Instant};

use moss_core::command::output_with_timeout;
use moss_core::proc::{is_alive, start_time};

#[test]
fn start_time_is_locale_and_timezone_independent() {
    // F13 / reviewer C2: hooks and `ls` can run under different locales.
    let me = std::process::id();
    let before = start_time(me).expect("own process has a start time");
    std::env::set_var("LC_ALL", "zh_CN.UTF-8");
    std::env::set_var("LANG", "de_DE.UTF-8");
    std::env::set_var("TZ", "Asia/Tokyo");
    let after = start_time(me).unwrap();
    assert_eq!(before, after);
    assert!(before.is_ascii(), "{before}");
}

#[test]
fn dead_pid_is_not_alive() {
    let mut child = Command::new("true").spawn().unwrap();
    let pid = child.id();
    child.wait().unwrap();
    assert!(!is_alive(pid, None));
}

#[test]
fn reused_pid_is_not_alive() {
    let me = std::process::id();
    assert!(is_alive(me, start_time(me).as_deref()));
    assert!(!is_alive(me, Some("Thu Jan  1 00:00:00 1970")));
}

#[test]
fn slow_command_times_out() {
    let t = Instant::now();
    let out = output_with_timeout(Command::new("sleep").arg("5"), Duration::from_millis(100));
    assert!(out.is_none());
    assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
}

#[test]
fn unreaped_child_is_not_alive() {
    // Exited but not waited for: a zombie, as in a container without init.
    let mut child = Command::new("true").spawn().unwrap();
    let pid = child.id();
    std::thread::sleep(Duration::from_millis(300));
    let alive = is_alive(pid, None);
    child.wait().unwrap();
    assert!(!alive, "a zombie counts as dead");
}

#[test]
fn ancestors_and_command_args_inspect_live_and_dead_processes() {
    use moss_core::proc::{ancestors, command_args};

    let me = std::process::id();
    assert!(ancestors(me, 0).is_empty());

    let chain = ancestors(me, 5);
    assert!(!chain.is_empty());
    assert_eq!(chain[0].pid, me);
    assert!(!chain[0].ucomm.is_empty());
    assert!(
        !chain[0].ucomm.contains('/'),
        "ucomm must be basename, not truncated path: {}",
        chain[0].ucomm
    );
    if chain.len() > 1 {
        assert_eq!(chain[0].ppid, chain[1].pid);
    }

    let args = command_args(me).expect("own process has command args");
    assert!(!args.is_empty());

    let mut child = Command::new("true").spawn().unwrap();
    let dead_pid = child.id();
    child.wait().unwrap();
    assert!(ancestors(dead_pid, 3).is_empty());
    assert_eq!(command_args(dead_pid), None);
}

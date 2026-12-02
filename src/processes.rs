//! The busiest processes, and quitting them.
//!
//! The kernel refuses per-process stats for other users' processes without root, and the busiest
//! ones are often root-owned (WindowServer, kernel_task, security agents). `/bin/ps` is setuid
//! root, so we ask it. A run takes ~75ms, so it runs in the background: `start` spawns it and the
//! next `finish` reads the output, by which time it's long done. Opening is the exception: it
//! waits for one run so the list is current, and the first details refresh a moment later waits
//! for another, so there is a window to measure.
//!
//! `ps`'s own %cpu is "a decaying average over up to a minute", so a process that just went busy
//! (or quiet) would take ages to show it. Instead each run also reads cumulative CPU time, and a
//! process's load is the change in it since the previous run over the wall time between them. The
//! first run after the popover opens has nothing to compare with and falls back to %cpu. Once there
//! is a baseline, a run less than [`MIN_WINDOW`] after it is too short to measure and reports
//! nothing new, so the list shown never jumps back to the decaying %cpu.

use std::{
    collections::HashMap,
    mem::MaybeUninit,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use objc2_app_kit::{
    NSApplicationActivationOptions, NSApplicationActivationPolicy, NSRunningApplication,
};

use crate::sys;

#[derive(Clone)]
pub struct Process {
    pub pid: libc::pid_t,
    pub name: String,
    /// CPU as a share of the whole machine, so it's on the same scale as the headline.
    pub cpu: f64,
    /// Physical footprint (Activity Monitor's "Memory") when we may read it, otherwise RSS.
    pub memory: u64,
    pub permission: Permission,
}

/// Whether we may quit a process, and if not, why. Derived once from its owner when parsed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Permission {
    /// It runs as us and isn't one of [`SESSION_CRITICAL`].
    Allowed,
    /// Root's, or ours but ends the session when quit.
    System,
    /// Another user's; signals to it are refused.
    OtherUser,
}

impl Permission {
    fn of(uid: libc::uid_t, our_uid: libc::uid_t, name: &str) -> Self {
        match uid {
            0 => Self::System,
            uid if uid != our_uid => Self::OtherUser,
            _ if SESSION_CRITICAL.contains(&name) => Self::System,
            _ => Self::Allowed,
        }
    }

    /// Why a row can't be quit, or None when it can.
    pub fn reason(self) -> Option<&'static str> {
        match self {
            Self::Allowed => None,
            Self::System => Some("System"),
            Self::OtherUser => Some("Other user"),
        }
    }
}

impl Process {
    pub fn quittable(&self) -> bool {
        self.permission == Permission::Allowed
    }
}

/// Processes of ours that end the session or the desktop when quit: `loginwindow` logs you out,
/// and the per-user `launchd` takes everything with it.
const SESSION_CRITICAL: [&str; 2] = ["loginwindow", "launchd"];

/// The busiest processes by CPU and by memory, busiest first.
#[derive(Default)]
pub struct Top {
    pub cpu: Vec<Process>,
    pub memory: Vec<Process>,
}

/// Runs closer together than this are too short to measure a rate from: CPU time only has a
/// resolution of 10ms. They report nothing and leave the earlier baseline in place.
const MIN_WINDOW: Duration = Duration::from_millis(400);

/// CPU seconds used so far, by process: `ps`'s name too, so a reused pid isn't compared with
/// the process it replaced.
type CpuTimes = HashMap<(libc::pid_t, String), f64>;

#[derive(Default)]
pub struct ProcessSampler {
    /// The run in flight, and when it was spawned.
    running: Option<(Child, Instant)>,
    /// The run to measure the next one against.
    baseline: Option<(Instant, CpuTimes)>,
}

impl Top {
    /// Whether either list has `pid`.
    pub fn lists(&self, pid: libc::pid_t) -> bool {
        self.cpu.iter().chain(&self.memory).any(|p| p.pid == pid)
    }
}

impl ProcessSampler {
    /// Whether a run is in flight, for `finish` to read.
    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    pub fn start(&mut self) {
        if self.running.is_none() {
            self.running = Command::new("/bin/ps")
                // Every process, executable name only, no header.
                .args(["-Aceo", "pid=,uid=,pcpu=,rss=,time=,comm="])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .ok()
                .map(|child| (child, Instant::now()));
        }
    }

    /// Waits for the run `start` began and returns its busiest `n` processes, or `None` when it
    /// started too soon after the baseline to measure, so the caller keeps what it has. Also reaps
    /// the child, so call it even when the result isn't needed. With no run, or one that failed,
    /// the list is empty.
    pub fn finish(&mut self, n: usize) -> Option<Top> {
        let Some((child, started)) = self.running.take() else {
            return Some(Top::default());
        };
        let stdout = child
            .wait_with_output()
            .map(|output| output.stdout)
            .unwrap_or_default();
        let window = self
            .baseline
            .as_ref()
            .map(|(at, _)| started.saturating_duration_since(*at));
        if window.is_some_and(|window| window < MIN_WINDOW) {
            return None;
        }
        // SAFETY: getuid has no preconditions.
        let uid = unsafe { libc::getuid() };
        let cores = logical_cores();
        let previous = self
            .baseline
            .as_ref()
            .zip(window)
            .map(|((_, times), window)| (window.as_secs_f64(), times));
        let mut times = CpuTimes::new();
        let mut all: Vec<Process> = String::from_utf8_lossy(&stdout)
            .lines()
            .filter_map(|line| parse(line, uid))
            .map(|(mut process, seconds)| {
                let key = (process.pid, process.name.clone());
                // Dividing every process by the same count keeps the order the sorts below
                // rely on.
                process.cpu =
                    match previous.and_then(|(window, before)| Some((window, before.get(&key)?))) {
                        Some((window, before)) => ((seconds - before) / window / cores).max(0.0),
                        // `ps` reports a share of one core, so 100% per core.
                        None => process.cpu / cores,
                    };
                times.insert(key, seconds);
                process
            })
            .collect();
        self.baseline = Some((started, times));
        Some(Top {
            cpu: busiest(&mut all, n, |p| p.cpu),
            memory: busiest(&mut all, n, |p| p.memory as f64),
        })
    }

    /// For closing: reaps any run in flight without reading it, and forgets the previous run, so
    /// nothing is parsed while closed and the next opening never measures against a stale one.
    pub fn discard(&mut self) {
        if let Some((mut child, _)) = self.running.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.baseline = None;
    }
}

fn logical_cores() -> f64 {
    // SAFETY: `hw.logicalcpu` is an int.
    unsafe { sys::sysctl::<i32>(c"hw.logicalcpu") }.map_or(1.0, |n| f64::from(n.max(1)))
}

/// Asks a process to quit, or forces it. Apps go through `NSRunningApplication`, so they run their
/// own quit path (save prompts, state restoration); anything else gets SIGTERM or SIGKILL. A
/// regular app that refuses is left alone: a signal would kill it without its save prompt.
/// True if the request was sent.
pub fn quit(pid: libc::pid_t, force: bool) -> bool {
    // pid 0 and negative pids address whole process groups, never one process.
    if pid <= 0 {
        return false;
    }
    if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
        let sent = if force {
            app.forceTerminate()
        } else {
            app.terminate()
        };
        // Background-only apps can refuse and have no windows to lose; a signal still reaches them.
        if sent || app.activationPolicy() != NSApplicationActivationPolicy::Prohibited {
            return sent;
        }
    }
    let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
    // SAFETY: kill has no memory-safety preconditions.
    unsafe { libc::kill(pid, signal) == 0 }
}

/// Brings an app's windows forward, which is where a stuck quit is usually waiting (a save
/// dialog). Never ends anything. True if the request was sent.
pub fn activate(pid: libc::pid_t) -> bool {
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid).is_some_and(|app| {
        app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows)
    })
}

/// Whether `pid` is still a process. Signal 0 only checks; EPERM means it exists but isn't ours.
pub fn is_alive(pid: libc::pid_t) -> bool {
    // SAFETY: kill has no memory-safety preconditions, and signal 0 sends nothing.
    pid > 0
        && (unsafe { libc::kill(pid, 0) } == 0
            || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM))
}

fn busiest(all: &mut [Process], n: usize, key: impl Fn(&Process) -> f64) -> Vec<Process> {
    all.sort_unstable_by(|a, b| key(b).total_cmp(&key(a)));
    all[..n.min(all.len())].to_vec()
}

/// Parses one `pid uid pcpu rss time comm` line into the process, with `cpu` as `ps`'s share of one
/// core, and the CPU seconds it has used. The name is last because it may contain spaces.
fn parse(line: &str, our_uid: libc::uid_t) -> Option<(Process, f64)> {
    let mut fields = line.split_whitespace();
    let pid: libc::pid_t = fields.next()?.parse().ok()?;
    let uid: libc::uid_t = fields.next()?.parse().ok()?;
    let cpu: f64 = fields.next()?.parse().ok()?;
    let rss_kib: u64 = fields.next()?.parse().ok()?;
    let seconds = parse_cpu_time(fields.next()?)?;
    let name = fields.collect::<Vec<_>>().join(" ");
    let permission = Permission::of(uid, our_uid, &name);
    let process = Process {
        pid,
        name,
        cpu: cpu / 100.0,
        memory: footprint(pid).unwrap_or(rss_kib * 1024),
        permission,
    };
    Some((process, seconds))
}

/// Seconds from `ps`'s CPU time: `MM:SS.ss`, `H:MM:SS.ss` or `D-HH:MM:SS`. Minutes may pass 59.
fn parse_cpu_time(text: &str) -> Option<f64> {
    let (days, clock) = match text.split_once('-') {
        Some((days, clock)) => (days.parse::<f64>().ok()?, clock),
        None => (0.0, text),
    };
    let seconds = clock.split(':').try_fold(0.0, |total, part| {
        let part: f64 = part
            .parse()
            .ok()
            .filter(|p: &f64| p.is_finite() && *p >= 0.0)?;
        Some(total * 60.0 + part)
    })?;
    Some(days * 86_400.0 + seconds)
}

fn footprint(pid: libc::pid_t) -> Option<u64> {
    let mut info = MaybeUninit::<libc::rusage_info_v4>::uninit();
    // SAFETY: `info` has room for a v4 record, which is what we ask for.
    let status =
        unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, info.as_mut_ptr().cast()) };
    // SAFETY: success means the kernel filled the record.
    (status == 0).then(|| unsafe { info.assume_init() }.ri_phys_footprint)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_names_with_spaces() {
        let (p, seconds) = parse(
            "  428   501  62.3 185664 1:02.50 Brave Browser Helper (Renderer)",
            501,
        )
        .unwrap();
        assert_eq!(p.name, "Brave Browser Helper (Renderer)");
        assert_eq!(p.cpu, 0.623);
        assert_eq!(seconds, 62.5);
        assert_eq!(p.permission, Permission::Allowed);
    }

    #[test]
    fn parses_cpu_time_formats() {
        assert_eq!(parse_cpu_time("0:00.04"), Some(0.04));
        assert_eq!(parse_cpu_time("14:30.53"), Some(870.53));
        assert_eq!(parse_cpu_time("128:16.70"), Some(7696.7));
        assert_eq!(parse_cpu_time("2:03:04.50"), Some(7384.5));
        assert_eq!(parse_cpu_time("1-02:03:04"), Some(93784.0));
        assert_eq!(parse_cpu_time(""), None);
        assert_eq!(parse_cpu_time("abc"), None);
        assert_eq!(parse_cpu_time("1:-5"), None);
    }

    fn permission(line: &str) -> Permission {
        parse(line, 501).unwrap().0.permission
    }

    #[test]
    fn says_why_a_process_cant_be_quit() {
        assert_eq!(
            permission("  96 0 12.0 1000 0:01.00 WindowServer"),
            Permission::System
        );
        assert_eq!(
            permission("  97 88 1.0 1000 0:01.00 mds"),
            Permission::OtherUser
        );
        assert_eq!(Permission::System.reason(), Some("System"));
        assert_eq!(Permission::OtherUser.reason(), Some("Other user"));
        assert_eq!(Permission::Allowed.reason(), None);
    }

    #[test]
    fn protects_session_critical_processes() {
        assert_eq!(
            permission("  80 501 0.1 9000 0:01.00 loginwindow"),
            Permission::System
        );
        assert_eq!(
            permission("  81 501 0.1 9000 0:01.00 Finder"),
            Permission::Allowed
        );
    }

    #[test]
    fn knows_which_pids_are_alive() {
        assert!(is_alive(std::process::id() as libc::pid_t));
        assert!(!is_alive(0));
        assert!(!is_alive(libc::pid_t::MAX));
    }

    #[test]
    fn skips_malformed_lines() {
        assert!(parse("", 501).is_none());
        assert!(parse("abc 501 1.0 10 0:00.00 name", 501).is_none());
    }

    #[test]
    fn never_signals_process_groups() {
        assert!(!quit(0, false));
        assert!(!quit(-1, false));
    }
}

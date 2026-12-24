import AppKit
import Foundation
import Darwin

// The busiest processes, and quitting them.
//
// The kernel refuses per-process stats for other users' processes without root, and the busiest
// ones are often root-owned (WindowServer, kernel_task, security agents). `/bin/ps` is setuid
// root, so we ask it. A run takes ~75ms, so it runs in the background: `start` spawns it and the
// next `finish` reads the output, by which time it's long done. Opening is the exception: it
// waits for one run so the list is current, and the first details refresh a moment later waits
// for another, so there is a window to measure.
//
// `ps`'s own %cpu is "a decaying average over up to a minute", so a process that just went busy
// (or quiet) would take ages to show it. Instead each run also reads cumulative CPU time, and a
// process's load is the change in it since the previous run over the wall time between them. The
// first run after the popover opens has nothing to compare with and falls back to %cpu. Once there
// is a baseline, a run less than `minWindow` after it is too short to measure and reports
// nothing new, so the list shown never jumps back to the decaying %cpu.

/// Runs closer together than this are too short to measure a rate from: CPU time only has a
/// resolution of 10ms. They report nothing and leave the earlier baseline in place.
private let minWindow: TimeInterval = 0.4

/// CPU seconds used so far, by process: `ps`'s name too, so a reused pid isn't compared with
/// the process it replaced.
private struct ProcessKey: Hashable {
    var pid: pid_t
    var name: String
}

private typealias CpuTimes = [ProcessKey: Double]

/// A monotonic clock reading in seconds that doesn't advance while the machine sleeps.
private func now() -> TimeInterval { ProcessInfo.processInfo.systemUptime }

final class ProcessSampler {
    private struct Run {
        var pid: pid_t
        /// The read end of `ps`'s stdout.
        var output: FileHandle
        var started: TimeInterval
    }

    /// Boot-time constant: logical core count never changes while running.
    private static let logicalCoresCount: Double = {
        let count: Int32? = Sys.sysctl("hw.logicalcpu")
        return Double(max(1, count ?? 1))
    }()

    /// The run in flight.
    private var running: Run?
    /// The run to measure the next one against.
    private var baseline: (at: TimeInterval, times: CpuTimes)?

    /// Whether a run is in flight, for `finish` to read.
    var isRunning: Bool { running != nil }

    func start() {
        guard running == nil else { return }
        let started = now()
        // Every process, executable name only, no header. The C locale keeps `ps`'s decimals as
        // points: launched from a shell with a comma-decimal locale it would print "7,9".
        guard let (pid, output) = spawn(
            "/bin/ps", ["-Aceo", "pid=,uid=,pcpu=,rss=,time=,comm="], environment: ["LC_ALL=C"])
        else { return }
        running = Run(pid: pid, output: output, started: started)
    }

    /// Waits for the run `start` began and returns its busiest `n` processes, or nil when it
    /// started too soon after the baseline to measure, so the caller keeps what it has. Also reaps
    /// the child, so call it even when the result isn't needed. With no run, or one that failed,
    /// the list is empty.
    func finish(_ n: Int) -> Top? {
        guard let run = running else { return Top() }
        running = nil
        // A plain blocking read and `waitpid`, not Foundation's `Process.waitUntilExit()`, which
        // spins the main run loop while it waits: that is slower, and lets timers fire inside.
        let data = (try? run.output.readToEnd()) ?? nil
        reap(run.pid)

        let window = baseline.map { max(0, run.started - $0.at) }
        if let window, window < minWindow { return nil }

        let ourUid = getuid()
        let cores = Self.logicalCoresCount
        let previous = baseline?.times
        var times = CpuTimes()
        let all: [TopProcess] = String(decoding: data ?? Data(), as: UTF8.self)
            .split(whereSeparator: \.isNewline)
            .compactMap { parsePsLine($0, ourUid: ourUid) }
            .map { parsed in
                var process = parsed.process
                let key = ProcessKey(pid: process.pid, name: process.name)
                // Dividing every process by the same count keeps the order the sorts below
                // rely on.
                if let window, let before = previous?[key] {
                    process.cpu = max(0, (parsed.cpuSeconds - before) / window / cores)
                } else {
                    // `ps` reports a share of one core, so 100% per core.
                    process.cpu /= cores
                }
                times[key] = parsed.cpuSeconds
                return process
            }
        baseline = (run.started, times)
        return Top(
            cpu: Self.busiest(all, n) { $0.cpu },
            memory: Self.busiest(all, n) { Double($0.memory) }
        )
    }

    /// For closing: reaps any run in flight without reading it, and forgets the previous run, so
    /// nothing is parsed while closed and the next opening never measures against a stale one.
    func discard() {
        if let run = running {
            kill(run.pid, SIGKILL)
            reap(run.pid)
        }
        running = nil
        baseline = nil
    }

    private static func busiest(
        _ all: [TopProcess], _ n: Int, by key: (TopProcess) -> Double
    ) -> [TopProcess] {
        guard n > 0 else { return [] }
        if n >= all.count {
            return all.sorted { key($0) > key($1) }
        }
        // Keep only the top `n` in descending order, avoiding a full O(N log N) sort of every
        // process on the system.
        var top: [TopProcess] = []
        top.reserveCapacity(n)
        for process in all {
            let value = key(process)
            if top.count == n, value <= key(top[n - 1]) {
                continue
            }
            var index = top.count
            while index > 0 && value > key(top[index - 1]) {
                index -= 1
            }
            if top.count == n {
                top.removeLast()
            }
            top.insert(process, at: index)
        }
        return top
    }
}

/// Runs `ProcessSampler` on a background serial queue so spawning `/bin/ps`, reading its output,
/// and querying per-process memory footprints never block the main thread.
final class AsyncProcessSampler: @unchecked Sendable {
    private let queue = DispatchQueue(label: "stats.processes", qos: .userInitiated)
    private let lock = NSLock()
    private var generation: UInt64 = 0
    private var inFlight = false
    /// Owned exclusively by `queue`.
    private let sampler = ProcessSampler()

    /// Runs a process sample in the background and delivers the result on the main actor.
    /// Coalesces overlapping requests so at most one sample runs at a time.
    func sample(_ n: Int, completion: @escaping @MainActor @Sendable (Top?) -> Void) {
        let gen: UInt64? = lock.withLock {
            if inFlight { return nil }
            inFlight = true
            return generation
        }
        guard let gen else { return }
        queue.async { [self] in
            let top: Top? = autoreleasepool {
                guard currentGeneration() == gen else { return nil }
                sampler.start()
                return sampler.finish(n)
            }
            let deliver = lock.withLock { () -> Bool in
                inFlight = false
                return generation == gen
            }
            guard deliver else { return }
            DispatchQueue.main.async {
                MainActor.assumeIsolated { completion(top) }
            }
        }
    }

    /// Cancels any pending delivery and forgets the baseline once the popover closes.
    func discard() {
        lock.withLock {
            generation &+= 1
        }
        queue.async { [self] in
            sampler.discard()
        }
    }

    private func currentGeneration() -> UInt64 {
        lock.withLock { generation }
    }
}

/// Spawns `path` with only `environment` (`NAME=value` entries), stdout piped back and stderr
/// discarded, returning its pid and the pipe's read end.
private func spawn(_ path: String, _ arguments: [String], environment: [String]) -> (pid_t, FileHandle)? {
    var pipe: [Int32] = [0, 0]
    guard Darwin.pipe(&pipe) == 0 else { return nil }
    let (readEnd, writeEnd) = (pipe[0], pipe[1])
    defer { close(writeEnd) }

    var actions: posix_spawn_file_actions_t?
    posix_spawn_file_actions_init(&actions)
    defer { posix_spawn_file_actions_destroy(&actions) }
    posix_spawn_file_actions_adddup2(&actions, writeEnd, STDOUT_FILENO)
    posix_spawn_file_actions_addopen(&actions, STDERR_FILENO, "/dev/null", O_WRONLY, 0)
    posix_spawn_file_actions_addclose(&actions, readEnd)

    let argv = ([path] + arguments).map { strdup($0) } + [nil]
    let envp = environment.map { strdup($0) } + [nil]
    defer { (argv + envp).forEach { free($0) } }
    var pid: pid_t = 0
    guard posix_spawn(&pid, path, &actions, nil, argv, envp) == 0 else {
        close(readEnd)
        return nil
    }
    return (pid, FileHandle(fileDescriptor: readEnd, closeOnDealloc: true))
}

/// Waits for a child to exit, retrying when a signal interrupts the wait.
private func reap(_ pid: pid_t) {
    var status: Int32 = 0
    while waitpid(pid, &status, 0) == -1 && errno == EINTR {}
}

enum Processes {
    /// Asks a process to quit, or forces it. Apps go through `NSRunningApplication`, so they run
    /// their own quit path (save prompts, state restoration); anything else gets SIGTERM or
    /// SIGKILL. A regular app that refuses is left alone: a signal would kill it without its save
    /// prompt. True if the request was sent.
    static func quit(_ pid: pid_t, force: Bool) -> Bool {
        // pid 0 and negative pids address whole process groups, never one process.
        guard pid > 0 else { return false }
        if let app = NSRunningApplication(processIdentifier: pid) {
            let sent = force ? app.forceTerminate() : app.terminate()
            // Background-only apps can refuse and have no windows to lose; a signal still reaches
            // them.
            if sent || app.activationPolicy != .prohibited { return sent }
        }
        return kill(pid, force ? SIGKILL : SIGTERM) == 0
    }

    /// Brings an app's windows forward, which is where a stuck quit is usually waiting (a save
    /// dialog). Never ends anything. True if the request was sent.
    static func activate(_ pid: pid_t) -> Bool {
        NSRunningApplication(processIdentifier: pid)?.activate(options: .activateAllWindows) ?? false
    }

    /// Whether `pid` is still a process. Signal 0 only checks; EPERM means it exists but isn't
    /// ours.
    static func isAlive(_ pid: pid_t) -> Bool {
        pid > 0 && (kill(pid, 0) == 0 || errno == EPERM)
    }
}

/// Parses one `pid uid pcpu rss time comm` line into the process, with `cpu` as `ps`'s share of one
/// core, and the CPU seconds it has used. The name is last because it may contain spaces.
func parsePsLine(
    _ line: some StringProtocol, ourUid: uid_t
) -> (process: TopProcess, cpuSeconds: Double)? {
    let fields = line.split(whereSeparator: \.isWhitespace)
    guard fields.count >= 6,
          let pid = pid_t(fields[0]),
          let uid = uid_t(fields[1]),
          let cpu = Double(fields[2]),
          let rssKib = UInt64(fields[3]),
          let seconds = parseCpuTime(fields[4])
    else { return nil }
    let name = fields[5...].joined(separator: " ")
    // `proc_pid_rusage` always fails with EPERM for other users' processes without root, so skip
    // the syscall for them and go straight to `ps`'s RSS.
    let memory = (uid == ourUid ? footprint(pid) : nil) ?? rssKib * 1024
    let process = TopProcess(
        pid: pid,
        name: name,
        cpu: cpu / 100,
        memory: memory,
        permission: Permission(uid: uid, ourUid: ourUid, name: name)
    )
    return (process, seconds)
}

/// Seconds from `ps`'s CPU time: `MM:SS.ss`, `H:MM:SS.ss` or `D-HH:MM:SS`. Minutes may pass 59.
func parseCpuTime(_ text: some StringProtocol) -> Double? {
    var days = 0.0
    var clock = Substring(text)
    if let dash = clock.firstIndex(of: "-") {
        guard let parsed = Double(clock[..<dash]) else { return nil }
        days = parsed
        clock = clock[clock.index(after: dash)...]
    }
    var seconds = 0.0
    for part in clock.split(separator: ":", omittingEmptySubsequences: false) {
        guard let value = Double(part), value.isFinite, value >= 0 else { return nil }
        seconds = seconds * 60 + value
    }
    return days * 86_400 + seconds
}

/// Physical footprint, which is Activity Monitor's "Memory". Nil for processes we may not read.
private func footprint(_ pid: pid_t) -> UInt64? {
    var info = rusage_info_v4()
    let status = withUnsafeMutablePointer(to: &info) {
        $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) {
            proc_pid_rusage(pid, RUSAGE_INFO_V4, $0)
        }
    }
    return status == 0 ? info.ri_phys_footprint : nil
}

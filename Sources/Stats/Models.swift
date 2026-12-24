import Darwin

// The values the samplers produce and the popover and menu bar show.

/// Graph history length. At a 2s interval this is the last 2 minutes.
let historyLen = 60
/// Rows in each tab's process table.
let topProcesses = 8
let sustainedLabel = "high for 30 seconds"

// MARK: CPU

struct CpuUsage {
    /// Share of total capacity, 0.0 to 1.0. `nice` time counts as user time.
    var user: Double
    var system: Double
    /// Busy share per logical core, in kernel order (efficiency cores first on Apple Silicon).
    var cores: [Double]
    var loadAverage: (Double, Double, Double)

    func percents() -> Percents {
        let system = wholePercent(system)
        // Two halves both round up, which at full load would total 101.
        let user = min(wholePercent(user), 100 - system)
        let total = system + user
        return Percents(system: system, user: user, total: total, idle: max(0, 100 - total))
    }

    /// Average busy share of the (efficiency, performance) cores.
    func byKind(efficiencyCores: Int) -> (efficiency: Double, performance: Double) {
        let split = min(efficiencyCores, cores.count)
        func average(_ slice: ArraySlice<Double>) -> Double {
            slice.isEmpty ? 0 : slice.reduce(0, +) / Double(slice.count)
        }
        return (average(cores[..<split]), average(cores[split...]))
    }
}

/// A share of 0.0 to 1.0 as a whole percent.
func wholePercent(_ fraction: Double) -> Int {
    Int((fraction * 100).rounded())
}

/// The figures every surface shows, rounded once so they add up: system and user are rounded
/// separately (user gives up a point when the two would pass 100), the total is their sum and
/// idle is what's left.
struct Percents {
    var system: Int
    var user: Int
    var total: Int
    var idle: Int
}

// MARK: Memory

enum Pressure {
    case normal, warning, critical
}

/// Memory, split the way Activity Monitor's Memory tab splits it.
struct Memory {
    var total: UInt64
    /// Anonymous memory processes have allocated, minus what they marked purgeable.
    var app: UInt64
    /// Memory the kernel has pinned; it can't be compressed or paged out.
    var wired: UInt64
    /// Space the compressor uses to hold compressed pages.
    var compressed: UInt64
    var swapUsed: UInt64
    var pressure: Pressure

    /// Activity Monitor's "Memory Used".
    var used: UInt64 { app + wired + compressed }
}

// MARK: Processes

/// One of the busiest processes, as `ps` reported it.
struct TopProcess: Sendable {
    var pid: pid_t
    var name: String
    /// CPU as a share of the whole machine, so it's on the same scale as the headline.
    var cpu: Double
    /// Physical footprint (Activity Monitor's "Memory") when we may read it, otherwise RSS.
    var memory: UInt64
    var permission: Permission

    var quittable: Bool { permission == .allowed }
}

/// Whether we may quit a process, and if not, why. Derived once from its owner when parsed.
enum Permission: Sendable {
    /// It runs as us and isn't session critical.
    case allowed
    /// Root's, or ours but ends the session when quit.
    case system
    /// Another user's; signals to it are refused.
    case otherUser

    /// Processes of ours that end the session or the desktop when quit: `loginwindow` logs you
    /// out, and the per-user `launchd` takes everything with it.
    static let sessionCritical: Set<String> = ["loginwindow", "launchd"]

    init(uid: uid_t, ourUid: uid_t, name: String) {
        self = if uid == 0 {
            .system
        } else if uid != ourUid {
            .otherUser
        } else if Self.sessionCritical.contains(name) {
            .system
        } else {
            .allowed
        }
    }

    /// Why a row can't be quit, or nil when it can.
    var reason: String? {
        switch self {
        case .allowed: nil
        case .system: "System"
        case .otherUser: "Other user"
        }
    }
}

/// The busiest processes by CPU and by memory, busiest first.
struct Top: Sendable {
    var cpu: [TopProcess] = []
    var memory: [TopProcess] = []

    /// Whether either list has `pid`.
    func lists(_ pid: pid_t) -> Bool {
        (cpu + memory).contains { $0.pid == pid }
    }
}

// MARK: Sensors

struct Readings: Sendable {
    /// CPU die temperature in °C (average of the CPU core sensors).
    var temperature: Double?
    /// Average CPU frequency in MHz since the previous sample, over every core.
    var frequency: Double?
}

// MARK: Popover

enum Tab: Int, CaseIterable {
    case cpu, memory
}

struct Sample {
    var cpu: CpuUsage
    var memory: Memory
}

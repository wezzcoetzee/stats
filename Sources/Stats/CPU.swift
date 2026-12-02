import Darwin

// System-wide and per-core CPU usage, from the kernel's per-core tick counters.

/// Cumulative ticks for one core, indexed by `CPU_STATE_*`.
private typealias Ticks = [UInt32]

/// Turns the kernel's ever-increasing tick counters into usage between two calls.
final class CpuSampler {
    private var previous: [Ticks]

    init() {
        previous = Self.readTicks()
    }

    /// Usage since the previous call, or nil if no ticks have elapsed yet.
    func sample() -> CpuUsage? {
        let before = previous
        let after = Self.readTicks()
        previous = after
        guard before.count == after.count else { return nil }

        let (user, system, idle, nice) = (
            Int(CPU_STATE_USER), Int(CPU_STATE_SYSTEM), Int(CPU_STATE_IDLE), Int(CPU_STATE_NICE)
        )
        var userTicks: UInt64 = 0, systemTicks: UInt64 = 0, allTicks: UInt64 = 0
        let cores = zip(before, after).map { before, after in
            // Counters are UInt32 and wrap, so subtract with wrapping.
            let delta = zip(after, before).map { UInt64($0 &- $1) }
            let total = delta.reduce(0, +)
            userTicks += delta[user] + delta[nice]
            systemTicks += delta[system]
            allTicks += total
            return total == 0 ? 0 : Double(total - delta[idle]) / Double(total)
        }

        guard allTicks > 0 else { return nil }
        return CpuUsage(
            user: Double(userTicks) / Double(allTicks),
            system: Double(systemTicks) / Double(allTicks),
            cores: cores,
            loadAverage: Self.loadAverage()
        )
    }

    private static func readTicks() -> [Ticks] {
        var cpuCount: natural_t = 0
        var info: processor_info_array_t?
        var infoCount: mach_msg_type_number_t = 0
        let status = host_processor_info(
            Sys.host(), PROCESSOR_CPU_LOAD_INFO, &cpuCount, &info, &infoCount
        )
        guard status == KERN_SUCCESS, let info else { return [] }
        // The kernel allocated the array in our address space for us to free.
        defer {
            vm_deallocate(
                Sys.task(), vm_address_t(bitPattern: info),
                vm_size_t(infoCount) * vm_size_t(MemoryLayout<integer_t>.size)
            )
        }

        let states = Int(CPU_STATE_MAX)
        return (0..<Int(cpuCount)).map { core in
            (0..<states).map { UInt32(bitPattern: info[core * states + $0]) }
        }
    }

    private static func loadAverage() -> (Double, Double, Double) {
        var load = [Double](repeating: 0, count: 3)
        getloadavg(&load, 3)
        return (load[0], load[1], load[2])
    }
}

enum CPU {
    /// How many of the logical cores are efficiency cores. 0 on Intel Macs.
    static func efficiencyCoreCount() -> Int {
        let count: Int32? = Sys.sysctl("hw.perflevel1.logicalcpu")
        return count.map(Int.init) ?? 0
    }
}

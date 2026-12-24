import Darwin

// System-wide and per-core CPU usage, from the kernel's per-core tick counters.

/// Cumulative ticks for one core, stored flat so sampling doesn't allocate per-core arrays.
private struct CoreTicks {
    var user: UInt32
    var system: UInt32
    var idle: UInt32
    var nice: UInt32
}

/// Turns the kernel's ever-increasing tick counters into usage between two calls.
final class CpuSampler {
    private var previous: [CoreTicks]

    init() {
        previous = Self.readTicks()
    }

    /// Usage since the previous call, or nil if no ticks have elapsed yet.
    func sample() -> CpuUsage? {
        let before = previous
        let after = Self.readTicks()
        previous = after
        guard before.count == after.count else { return nil }

        var userTicks: UInt64 = 0, systemTicks: UInt64 = 0, allTicks: UInt64 = 0
        var cores: [Double] = []
        cores.reserveCapacity(after.count)
        for i in after.indices {
            // Counters are UInt32 and wrap, so subtract with wrapping.
            let b = before[i], a = after[i]
            let user = UInt64(a.user &- b.user)
            let system = UInt64(a.system &- b.system)
            let idle = UInt64(a.idle &- b.idle)
            let nice = UInt64(a.nice &- b.nice)
            let total = user + system + idle + nice
            userTicks += user + nice
            systemTicks += system
            allTicks += total
            cores.append(total == 0 ? 0 : Double(total - idle) / Double(total))
        }

        guard allTicks > 0 else { return nil }
        return CpuUsage(
            user: Double(userTicks) / Double(allTicks),
            system: Double(systemTicks) / Double(allTicks),
            cores: cores,
            loadAverage: Self.loadAverage()
        )
    }

    private static func readTicks() -> [CoreTicks] {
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
        let (userIdx, systemIdx, idleIdx, niceIdx) = (
            Int(CPU_STATE_USER), Int(CPU_STATE_SYSTEM), Int(CPU_STATE_IDLE), Int(CPU_STATE_NICE)
        )
        let count = Int(cpuCount)
        var ticks: [CoreTicks] = []
        ticks.reserveCapacity(count)
        for core in 0..<count {
            let base = core * states
            ticks.append(CoreTicks(
                user: UInt32(bitPattern: info[base + userIdx]),
                system: UInt32(bitPattern: info[base + systemIdx]),
                idle: UInt32(bitPattern: info[base + idleIdx]),
                nice: UInt32(bitPattern: info[base + niceIdx])
            ))
        }
        return ticks
    }

    private static func loadAverage() -> (Double, Double, Double) {
        withUnsafeTemporaryAllocation(of: Double.self, capacity: 3) { buffer in
            buffer.initialize(repeating: 0)
            defer { buffer.deinitialize() }
            getloadavg(buffer.baseAddress, 3)
            return (buffer[0], buffer[1], buffer[2])
        }
    }
}

enum CPU {
    /// How many of the logical cores are efficiency cores. 0 on Intel Macs.
    static func efficiencyCoreCount() -> Int {
        let count: Int32? = Sys.sysctl("hw.perflevel1.logicalcpu")
        return count.map(Int.init) ?? 0
    }
}

import Darwin

// Memory, split the way Activity Monitor's Memory tab splits it. The type lives in Models.swift.

extension Memory {
    /// Physical RAM size and VM page size are boot-time constants.
    private static let totalBytes: UInt64? = Sys.sysctl("hw.memsize")
    private static let pageSize = UInt64(sysconf(_SC_PAGESIZE))

    static func sample() -> Memory? {
        var stats = vm_statistics64()
        var count = mach_msg_type_number_t(
            MemoryLayout<vm_statistics64>.size / MemoryLayout<integer_t>.size
        )
        let status = withUnsafeMutablePointer(to: &stats) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                host_statistics64(Sys.host(), HOST_VM_INFO64, $0, &count)
            }
        }
        guard status == KERN_SUCCESS, let total = totalBytes else {
            return nil
        }

        let pageSize = Self.pageSize
        func bytes(_ pages: UInt32) -> UInt64 { UInt64(pages) * pageSize }

        let swap: xsw_usage? = Sys.sysctl("vm.swapusage")
        let pressureLevel: Int32? = Sys.sysctl("kern.memorystatus_vm_pressure_level")
        // Values from <sys/kern_memorystatus.h>: 1 normal, 2 warn, 4 critical.
        let pressure: Pressure = switch pressureLevel {
        case 4: .critical
        case 2: .warning
        default: .normal
        }

        return Memory(
            total: total,
            app: bytes(stats.internal_page_count - min(stats.internal_page_count, stats.purgeable_count)),
            wired: bytes(stats.wire_count),
            compressed: bytes(stats.compressor_page_count),
            swapUsed: swap?.xsu_used ?? 0,
            pressure: pressure
        )
    }
}

import Foundation

/// The system primitives the samplers share.
enum Sys {
    /// `mach_host_self` adds a port reference on every call, so it is fetched once.
    private static let hostPort = mach_host_self()

    /// The Mach host port.
    static func host() -> mach_port_t { hostPort }

    static func task() -> mach_port_t { mach_task_self_ }

    /// Time since the machine booted.
    static func uptime() -> TimeInterval? {
        guard let boot: timeval = sysctl("kern.boottime") else { return nil }
        let uptime = Date.now.timeIntervalSince1970 - TimeInterval(boot.tv_sec)
        return uptime >= 0 ? uptime : nil
    }

    /// Reads a fixed-size `sysctl` value by name. Nil if the key is missing or the size differs,
    /// so `T` must be the plain C type the kernel stores under `name`.
    static func sysctl<T: BitwiseCopyable>(_ name: String) -> T? {
        withUnsafeTemporaryAllocation(of: T.self, capacity: 1) { buffer in
            var length = MemoryLayout<T>.size
            let status = sysctlbyname(name, buffer.baseAddress, &length, nil, 0)
            return status == 0 && length == MemoryLayout<T>.size ? buffer[0] : nil
        }
    }
}

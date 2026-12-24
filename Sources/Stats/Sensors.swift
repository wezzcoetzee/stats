import CPrivate
import Foundation
import IOKit

// CPU die temperature and average CPU frequency on Apple Silicon.
//
// Both are private APIs, declared in CPrivate:
//
// - Temperature: the `PMU tdie*` sensors (one per core) of the IOHID event system, which needs
//   no root. The matching services are found once and kept.
// - Frequency: IOReport's "CPU Core Performance States" residencies, i.e. how long each core
//   spent in each DVFS state. Weighting the state frequencies, which come from the `pmgr`
//   device in the IORegistry, by the time spent in each gives the average. Idle time is
//   excluded.
//
// Everything expensive happens in `Sensors.init`. A sensor that can't be set up reads nil.

/// A baseline older than this is dropped, so reopening the popover doesn't show an average over
/// everything since it was last open.
private let staleAfter = Duration.seconds(5)

private struct Sensors {
    private let temperature: Temperature?
    private var frequency: FrequencyReader?

    init() {
        temperature = Temperature()
        frequency = FrequencyReader()
    }

    /// Temperature right now, and the average frequency since the previous call
    /// (nil on the first call or if unavailable). Called every ~2s, only while the popover is open.
    mutating func sample() -> Readings {
        Readings(temperature: temperature?.read(), frequency: frequency?.sample())
    }
}

/// Runs `Sensors` on its own thread, because a sample waits ~11ms on the HID sensor reads and
/// the main thread shouldn't. Like `ProcessSampler`, `start` asks for a sample and the next
/// `finish` collects it. The thread (and the ~65ms sensor setup) only starts on the first request,
/// so it costs nothing if the popover is never opened, and it sleeps on a condition in between.
final class SensorSampler {
    private let mailbox = Mailbox()
    private var thread: Thread?

    func start() {
        if thread == nil {
            // The sensors hold CF objects that aren't Sendable, so they're made on the thread
            // itself and never leave it; only the mailbox is shared.
            let mailbox = mailbox
            let worker = Thread {
                var sensors = autoreleasepool { Sensors() }
                while true {
                    mailbox.awaitRequest()
                    let readings = autoreleasepool { sensors.sample() }
                    mailbox.deliver(readings)
                }
            }
            worker.name = "stats.sensors"
            worker.start()
            thread = worker
        }
        mailbox.request()
    }

    /// The newest reading that has finished since the last call, if any.
    func finish() -> Readings? {
        mailbox.take()
    }
}

/// The hand-off between the main thread and the worker. Everything mutable is behind `condition`,
/// which is what makes the `@unchecked Sendable` sound.
private final class Mailbox: @unchecked Sendable {
    private let condition = NSCondition()
    private var pending = 0
    private var latest: Readings?

    func request() {
        condition.withLock {
            pending += 1
            condition.signal()
        }
    }

    /// Blocks the worker until a request is pending, and consumes it.
    func awaitRequest() {
        condition.withLock {
            while pending == 0 { condition.wait() }
            pending -= 1
        }
    }

    func deliver(_ readings: Readings) {
        condition.withLock { latest = readings }
    }

    func take() -> Readings? {
        condition.withLock {
            defer { latest = nil }
            return latest
        }
    }
}

// MARK: Temperature

/// Product name prefix of the per-core die sensors. They carry no CPU-specific name, but there is
/// one per core (14 on an M4 Pro) and nothing else reports as `PMU tdie`.
private let dieSensor = "PMU tdie"
/// `kIOHIDEventTypeTemperature`; its float field is `type << 16`.
private let hidEventTemperature: Int64 = 15
/// Readings outside this range are sentinels for a sensor that isn't live (`-9200` and the like).
private let plausibleCelsius = 0.0..<150.0

private final class Temperature {
    /// The services belong to the client, so it is kept alive alongside them.
    private let client: IOHIDEventSystemClient
    /// The die sensors, one service per sensor.
    private let die: [IOHIDServiceClient]

    init?() {
        // Usage page 0xff00 / usage 5 is Apple's vendor temperature sensor class.
        let matching = ["PrimaryUsagePage": 0xff00, "PrimaryUsage": 5] as CFDictionary
        guard let client = IOHIDEventSystemClientCreate(nil) else { return nil }
        IOHIDEventSystemClientSetMatching(client, matching)
        guard let services = IOHIDEventSystemClientCopyServices(client) else { return nil }

        // Each sensor shows up as three services with the same name, so keep the first of each.
        var seen: Set<String> = []
        var die: [IOHIDServiceClient] = []
        for index in 0..<CFArrayGetCount(services) {
            let service = unsafeBitCast(CFArrayGetValueAtIndex(services, index), to: IOHIDServiceClient.self)
            guard let name = IOHIDServiceClientCopyProperty(service, "Product" as CFString) as? String,
                  name.hasPrefix(dieSensor), seen.insert(name).inserted
            else { continue }
            die.append(service)
        }

        self.client = client
        self.die = die
        guard read() != nil else { return nil }
    }

    /// Average of the live die sensors.
    func read() -> Double? {
        var sum = 0.0
        var count = 0
        for service in die {
            if let value = Self.celsius(of: service) {
                sum += value
                count += 1
            }
        }
        return count == 0 ? nil : sum / Double(count)
    }

    private static func celsius(of service: IOHIDServiceClient) -> Double? {
        guard let event = IOHIDServiceClientCopyEvent(service, hidEventTemperature, 0, 0) else { return nil }
        let celsius = IOHIDEventGetFloatValue(event, Int32(hidEventTemperature << 16))
        return plausibleCelsius.contains(celsius) ? celsius : nil
    }
}

// MARK: Frequency

/// IORegistry keys of the DVFS tables of the efficiency and performance clusters on M1 to M4.
/// M5 and later describe theirs in `acc-clusters` instead, which isn't read: no frequency there.
private let tableKeys = ["voltage-states1-sram", "voltage-states5-sram"]

private enum Tier: Int {
    case efficiency, performance
}

/// Per cluster: the frequency in MHz of each active state, lowest first.
private struct ClusterTable {
    var mhz: [Double]
    var cores = 0
}

/// One core's channel in the IOReport sample.
private struct CoreChannel {
    var id: UInt64
    var tier: Tier?
    /// Number of leading `IDLE` / `DOWN` / `OFF` states, which are not frequencies.
    var inactive: Int32
    /// This core's slice of the residency buffers: one entry per frequency in its table.
    var residencies: Range<Int>
}

private struct FrequencyReader {
    private let subscription: IOReportSubscription
    private let channels: CFMutableDictionary
    private var tables: [ClusterTable]
    private var cores: [CoreChannel] = []
    /// Cumulative residencies at the previous sample, and a reusable buffer for the next read.
    private var baseline: [Int64] = []
    private var scratch: [Int64] = []
    private var baselineAt: SuspendingClock.Instant?

    init?() {
        let tables = tableKeys.compactMap(readFrequencyTable)
        guard tables.count == tableKeys.count,
              let wanted = IOReportCopyChannelsInGroup("CPU Stats" as CFString, "CPU Core Performance States" as CFString, 0, 0, 0)
        else { return nil }
        var subscribed: CFMutableDictionary?
        guard let subscription = IOReportCreateSubscription(nil, wanted, &subscribed, 0, nil),
              let channels = subscribed
        else { return nil }

        self.subscription = subscription
        self.channels = channels
        self.tables = tables.map { ClusterTable(mhz: $0) }
        guard discoverCores() else { return nil }
    }

    /// Classifies the sampled channels and sizes the buffers, from one sample's names and states.
    private mutating func discoverCores() -> Bool {
        guard let items = createSample() else { return false }
        var total = 0
        for item in items {
            let name = IOReportChannelGetChannelName(item) as String?
            let tier: Tier? = switch name {
            case let name? where name.contains("ECPU"): .efficiency
            case let name? where name.contains("PCPU"): .performance
            default: nil
            }
            let states = IOReportStateGetCount(item)
            var inactive: Int32 = 0
            while inactive < states,
                  let state = IOReportStateGetNameForIndex(item, inactive) as String?,
                  ["IDLE", "DOWN", "OFF"].contains(state) {
                inactive += 1
            }

            // The table must be covered by the core's states, or the two don't describe the same
            // thing and the core is left out.
            let covered = tier.flatMap { tables[$0.rawValue].mhz.count <= Int(max(0, states - inactive)) ? $0 : nil }
            let width = covered.map { tables[$0.rawValue].mhz.count } ?? 0
            if let covered { tables[covered.rawValue].cores += 1 }
            cores.append(CoreChannel(
                id: IOReportChannelGetChannelID(item),
                tier: covered,
                inactive: inactive,
                residencies: total..<total + width
            ))
            total += width
        }
        baseline = Array(repeating: 0, count: total)
        scratch = Array(repeating: 0, count: total)
        return tables.allSatisfy { $0.cores > 0 }
    }

    /// The channel dictionaries of a fresh IOReport sample.
    private func createSample() -> [CFDictionary]? {
        guard let sample = IOReportCreateSamples(subscription, channels, nil) else { return nil }
        // The channel array is borrowed from `sample`, so `sample` must outlive the cast that
        // retains its items.
        return withExtendedLifetime(sample) {
            guard let items = CFDictionaryGetValue(
                sample, Unmanaged.passUnretained("IOReportChannels" as CFString).toOpaque())
            else { return nil }
            return unsafeBitCast(items, to: CFArray.self) as? [CFDictionary]
        }
    }

    /// The cumulative time each core has spent in each frequency state, written into `scratch`.
    private mutating func readResidencies() -> Bool {
        guard let items = createSample(), items.count == cores.count else { return false }
        for (item, core) in zip(items, cores) {
            guard IOReportChannelGetChannelID(item) == core.id else { return false }
            for (state, slot) in core.residencies.enumerated() {
                scratch[slot] = IOReportStateGetResidency(item, core.inactive + Int32(state))
            }
        }
        return true
    }

    /// Average frequency since the previous call.
    mutating func sample() -> Double? {
        let ok = readResidencies()
        let now = SuspendingClock.now
        let previousAt = baselineAt
        baselineAt = ok ? now : nil
        guard ok else { return nil }
        defer { swap(&baseline, &scratch) }
        guard let previousAt, now - previousAt <= staleAfter else { return nil }
        return average(from: baseline, to: scratch)
    }

    /// Residency-weighted average per cluster over every core in it, then over both clusters by
    /// core count, in MHz. A cluster that did no work reads as its lowest state.
    private func average(from before: [Int64], to after: [Int64]) -> Double {
        var weighted = [0.0, 0.0]
        var time = [0.0, 0.0]
        for core in cores {
            guard let tier = core.tier else { continue }
            let table = tables[tier.rawValue].mhz
            for (mhz, slot) in zip(table, core.residencies) {
                let spent = Double(max(0, after[slot] - before[slot]))
                weighted[tier.rawValue] += spent * mhz
                time[tier.rawValue] += spent
            }
        }
        let clusters = tables.indices.map { time[$0] > 0 ? weighted[$0] / time[$0] : tables[$0].mhz[0] }
        let coreCounts = tables.map { Double($0.cores) }
        return zip(clusters, coreCounts).map(*).reduce(0, +) / coreCounts.reduce(0, +)
    }
}

/// The frequencies in MHz of one `voltage-states*-sram` DVFS table of the `pmgr` device.
///
/// The table is a list of little-endian `(frequency, voltage)` `u32` pairs. M1 to M3 store Hz and
/// M4 stores kHz; no chip has a state above 100 GHz or below 100 MHz, so the magnitude tells.
private func readFrequencyTable(key: String) -> [Double]? {
    guard let pmgr = findPmgr() else { return nil }
    defer { IOObjectRelease(pmgr) }
    guard let property = IORegistryEntryCreateCFProperty(pmgr, key as CFString, nil, 0),
          let data = property.takeRetainedValue() as? Data
    else { return nil }

    let raw = stride(from: 0, to: data.count - 7, by: 8).map { offset in
        data[data.startIndex + offset..<data.startIndex + offset + 4]
            .reversed().reduce(UInt32(0)) { $0 << 8 | UInt32($1) }
    }
    let divisor = raw.contains { $0 >= 100_000_000 } ? 1e6 : 1e3
    return raw.isEmpty ? nil : raw.map { Double($0) / divisor }
}

/// The IORegistry device holding the DVFS tables: `pmgr` up to M5, `pmgr-child` after.
/// The caller releases the returned entry.
private func findPmgr() -> io_registry_entry_t? {
    var iterator: io_iterator_t = 0
    guard IOServiceGetMatchingServices(kIOMainPortDefault, IOServiceMatching("AppleARMIODevice"), &iterator) == KERN_SUCCESS else { return nil }
    defer { IOObjectRelease(iterator) }

    var name = [CChar](repeating: 0, count: MemoryLayout<io_name_t>.size)
    while case let entry = IOIteratorNext(iterator), entry != 0 {
        if IORegistryEntryGetName(entry, &name) == KERN_SUCCESS, ["pmgr", "pmgr-child"].contains(String(decoding: name.prefix { $0 != 0 }.map(UInt8.init(bitPattern:)), as: UTF8.self)) {
            return entry
        }
        IOObjectRelease(entry)
    }
    return nil
}

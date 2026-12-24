import AppKit

// What the popover shows and how far the pointer, keyboard and quits have got with it.

extension StatsView {
    /// A process as listed: with its app's name and icon when it's an app.
    struct Row {
        var process: TopProcess
        /// The executable name from `ps`, so a reused pid isn't mistaken for the process it replaced.
        let command: String
        /// The app's icon; processes that aren't apps get a symbol when drawn.
        let icon: NSImage?
        /// An app with a UI that can be brought forward, which is where a stuck quit usually waits.
        let activatable: Bool
        /// Gone since this list was shown, which only held lists can be.
        var exited = false

        /// Whether a quit request makes sense for this row.
        var canQuit: Bool { process.quittable && !exited }
    }

    struct Hover: Equatable {
        let row: Int
        /// The process shown in that row, so a click never lands on one that moved in after.
        let pid: pid_t
        let onQuit: Bool
    }

    /// A mouse button held down on a row, until it's released.
    struct Press {
        let target: Hover
        /// The pointer is still on the target. Letting go elsewhere cancels.
        var inside: Bool
    }

    /// A tab's keyboard row, by pid so it follows its process when the rows reorder.
    struct Selection {
        var pid: pid_t?
        /// Where the selection was when its process went away, which the next ↑/↓ continues from.
        var cursor: Int?
    }

    /// A force quit of an app waiting for a second ⌥-press.
    struct Confirm {
        /// How long a row asks to "Confirm" a force quit of an app.
        static let duration: Duration = .seconds(3)
        /// The longest a second press counts as part of the first one's double-click.
        static let hastyMax: TimeInterval = 0.5

        let pid: pid_t
        let at = SuspendingClock.now

        var active: Bool { at.elapsed < Self.duration }

        /// Armed within the system's double-click interval, so a second press is the first one's
        /// double-click, not a decision. Capped well inside `duration`, since a slow double-click
        /// setting (up to 5s) would otherwise make the confirmation unreachable.
        @MainActor var hasty: Bool {
            at.elapsed < .seconds(min(NSEvent.doubleClickInterval, Self.hastyMax))
        }
    }

    /// What a plain quit does: asks the process to quit, or brings a stuck app forward.
    enum PlainAction {
        case quit, show
    }

    /// What a row's value column says instead of the figure, once we've tried to quit it.
    enum QuitState {
        case quitting, stuck, failed

        var text: String {
            switch self {
            case .quitting: "Quitting…"
            case .stuck: "Still running"
            case .failed: "Couldn't quit"
            }
        }
    }

    /// A quit request, from the moment we sent it (or failed to).
    struct Quit {
        /// How long a quit request may take before the row says the process is still running.
        static let stuckAfter: Duration = .seconds(5)
        /// How long a row says "Couldn't quit".
        static let failedFor: Duration = .seconds(3)
        /// How often a pending quit is checked for the process being gone.
        static let poll: TimeInterval = 0.3

        let pid: pid_t
        /// For announcing it once the process is gone.
        let name: String
        let at = SuspendingClock.now
        /// The request couldn't be sent.
        let failed: Bool
        /// The state last drawn, so the timer redraws when a deadline passes.
        var shown: QuitState?

        init(pid: pid_t, name: String, failed: Bool) {
            self.pid = pid
            self.name = name
            self.failed = failed
            shown = state
        }

        /// Worth polling: a request still inside its "Quitting…" window, or a failure still on
        /// show. Past `stuckAfter` the regular samples are quick enough, so the timer can stop.
        var pending: Bool { state == .quitting || state == .failed }

        /// Nil once a failure has been shown long enough.
        var state: QuitState? {
            let age = at.elapsed
            if failed {
                return age < Self.failedFor ? .failed : nil
            }
            return age >= Self.stuckAfter ? .stuck : .quitting
        }
    }

    /// How a process row is drawn, from the model's pointer, keyboard and quit state.
    struct RowState {
        let canQuit: Bool
        let hovered: Bool
        let selected: Bool
        /// The pointer is on a ✕ that would quit.
        let armed: Bool
        /// The ✕ is armed and the mouse button is down on it.
        let pressed: Bool
        /// Waiting for a second ⌥-press to force quit it.
        let confirming: Bool
        /// On its way out, so its name is secondary and its icon fades.
        let dimmed: Bool
        let quitState: QuitState?
        let plain: PlainAction?
    }

    /// A sample whose layers stack from 0 to 1 in a graph.
    protocol StackedSample {
        var total: Double { get }
        /// Cumulative top of `layer` (0-indexed from the bottom), clamped to 0...1.
        func stackedTop(_ layer: Int) -> Double
    }

    /// Stacked bottom to top: system, user.
    struct CpuPoint: StackedSample {
        var system: Double
        var user: Double

        var total: Double { system + user }

        func stackedTop(_ layer: Int) -> Double {
            let sum = layer == 0 ? system : system + user
            return min(max(sum, 0), 1)
        }
    }

    /// Stacked bottom to top, as shares of total memory: app, wired, compressed.
    struct MemoryPoint: StackedSample {
        var app: Double
        var wired: Double
        var compressed: Double

        var total: Double { app + wired + compressed }

        func stackedTop(_ layer: Int) -> Double {
            let sum = switch layer {
            case 0: app
            case 1: app + wired
            default: app + wired + compressed
            }
            return min(max(sum, 0), 1)
        }
    }

    /// Fixed-capacity ring buffer for graph history: O(1) append with zero per-tick allocations.
    struct History<Element> {
        private var storage: [Element] = []
        private var head = 0

        var count: Int { storage.count }
        var indices: Range<Int> { 0..<storage.count }
        var last: Element? { storage.isEmpty ? nil : self[storage.count - 1] }

        subscript(index: Int) -> Element {
            storage[(head + index) % storage.count]
        }

        mutating func append(_ element: Element) {
            if storage.count < historyLen {
                if storage.isEmpty {
                    storage.reserveCapacity(historyLen)
                }
                storage.append(element)
            } else {
                storage[head] = element
                head = (head + 1) % historyLen
            }
        }
    }

    @MainActor struct Model {
        /// The CPU counts as busy when the last 30s (15 samples) averaged at least this much.
        static let sustainedCpu = 0.9
        static let sustainedSamples = historyLen / 4
        /// What the Memory column's figure is, since it can top the App figure above it.
        static let footprintNote = "footprint, includes compressed memory"
        static let noSelections = Array(repeating: Selection(), count: Tab.allCases.count)

        var latest: Sample?
        var cpuHistory = History<CpuPoint>()
        var memoryHistory = History<MemoryPoint>()
        var readings = Readings()
        var byCpu: [Row] = []
        var byMemory: [Row] = []
        var hover: Hover?
        var press: Press?
        /// Each tab remembers its own selection, indexed by tab.
        var selections = noSelections
        /// Processes we asked to quit, until a sample stops listing them.
        var quits: [Quit] = []
        var confirm: Confirm?
        /// The newest sample, held while the pointer is over the rows.
        var held: Top?

        func rows(_ tab: Tab) -> [Row] {
            switch tab {
            case .cpu: byCpu
            case .memory: byMemory
            }
        }

        func row(_ tab: Tab, _ index: Int) -> Row? {
            let rows = self.rows(tab)
            return rows.indices.contains(index) ? rows[index] : nil
        }

        /// Runs `change` on both tabs' rows.
        mutating func changeRows(_ change: (inout [Row]) -> Void) {
            change(&byCpu)
            change(&byMemory)
        }

        var pressure: Pressure { latest?.memory.pressure ?? .normal }

        /// Adds a sample to the history, and says whether the memory pressure changed.
        mutating func record(_ sample: Sample) -> Bool {
            let (cpu, memory) = (sample.cpu, sample.memory)
            cpuHistory.append(CpuPoint(system: cpu.system, user: cpu.user))
            let total = Double(memory.total)
            memoryHistory.append(MemoryPoint(
                app: Double(memory.app) / total,
                wired: Double(memory.wired) / total,
                compressed: Double(memory.compressed) / total
            ))
            let changed = pressure != memory.pressure
            latest = sample
            return changed
        }

        /// Drops per-visit state (process rows with app icons, sensor readings, held samples and
        /// transient UI state) when the popover closes, so nothing stays retained while closed.
        mutating func clearTransient() {
            readings = Readings()
            byCpu.removeAll()
            byMemory.removeAll()
            hover = nil
            press = nil
            held = nil
            quits.removeAll()
            confirm = nil
        }

        /// Whether the last `sustainedSamples` samples of system plus user averaged `sustainedCpu`.
        var cpuSustained: Bool {
            guard cpuHistory.count >= Self.sustainedSamples else { return false }
            let start = cpuHistory.count - Self.sustainedSamples
            var sum = 0.0
            for i in start..<cpuHistory.count {
                sum += cpuHistory[i].total
            }
            return sum / Double(Self.sustainedSamples) >= Self.sustainedCpu
        }

        func quitState(_ pid: pid_t) -> QuitState? {
            quits.first { $0.pid == pid }?.state
        }

        /// What a plain quit (⌘⌫, a click, VoiceOver's "Quit") does to this row.
        func plainAction(_ row: Row) -> PlainAction? {
            guard row.canQuit else { return nil }
            switch quitState(row.process.pid) {
            // A request in flight isn't re-sent; a failed one may be retried.
            case .quitting: return nil
            // It has had its polite request. An app may be waiting on a dialog to show.
            case .stuck: return row.activatable ? .show : nil
            case .failed, nil: return .quit
            }
        }

        /// The row whose ✕ is armed: under the pointer, and not given up on by dragging off it.
        func armedRow(_ tab: Tab) -> Int? {
            guard let hover, hover.onQuit, press?.inside != false,
                  row(tab, hover.row)?.canQuit == true
            else { return nil }
            return hover.row
        }

        func selection(_ tab: Tab) -> Selection {
            selections[tab.rawValue]
        }

        mutating func select(_ tab: Tab, _ pid: pid_t?) {
            selections[tab.rawValue] = Selection(pid: pid)
        }

        /// The index of `tab`'s selected row, if its process is listed.
        func selectedIndex(_ tab: Tab) -> Int? {
            guard let pid = selection(tab).pid else { return nil }
            return rows(tab).firstIndex { $0.process.pid == pid }
        }

        /// The listed process `pid`, if we may quit it.
        func quittable(_ tab: Tab, _ pid: pid_t) -> Row? {
            rows(tab).first { $0.process.pid == pid && $0.canQuit }
        }

        func confirming(_ pid: pid_t) -> Bool {
            confirm.map { $0.pid == pid && $0.active } ?? false
        }

        /// Runs `change` on the rows. A selected row that goes away leaves nothing selected rather
        /// than handing the selection to a process the user didn't pick: its index is kept as the
        /// cursor for the next ↑/↓. Says whether that happened to `shown`'s selection.
        mutating func keepingSelection(_ shown: Tab, _ change: (inout Model) -> Void) -> Bool {
            let at = Tab.allCases.map(selectedIndex)
            change(&self)
            var lost = false
            for tab in Tab.allCases where selection(tab).pid != nil && selectedIndex(tab) == nil {
                selections[tab.rawValue] = Selection(cursor: at[tab.rawValue])
                lost = lost || tab == shown
            }
            return lost
        }

        /// Shows `top`, and returns what to announce: the quits that finished (processes it no
        /// longer lists that are gone; one that's unlisted but alive is dropped without a word)
        /// and a selection that went away. The caller announces once the model is updated, since
        /// VoiceOver may ask for the elements.
        mutating func apply(_ top: Top, shown tab: Tab) -> [String] {
            let byCpu = listing(top.cpu), byMemory = listing(top.memory)
            let lost = keepingSelection(tab) { model in
                model.byCpu = byCpu
                model.byMemory = byMemory
            }

            let listed = Set((byCpu + byMemory).map(\.process.pid))
            let gone = quits.filter { !listed.contains($0.pid) }
            quits.removeAll { !listed.contains($0.pid) }

            // Rows can shift under a still pointer, and no mouse event will say so.
            if let hover, row(tab, hover.row)?.process.pid != hover.pid {
                self.hover = nil
            }

            let quit = gone
                .filter { !$0.failed && !Processes.isAlive($0.pid) }
                .map { "\($0.name) quit" }
            return quit + (lost ? [StatsView.noSelection] : [])
        }

        /// Names and icons each process, reusing the previous lookup for processes already listed.
        private func listing(_ processes: [TopProcess]) -> [Row] {
            let known = byCpu + byMemory
            return processes.map { process in
                var process = process
                if let row = known.first(where: { $0.process.pid == process.pid && $0.command == process.name }) {
                    process.name = row.process.name
                    return Row(process: process, command: row.command, icon: row.icon, activatable: row.activatable)
                }
                let command = process.name
                let app = NSRunningApplication(processIdentifier: process.pid)
                process.name = app?.localizedName ?? command
                // Daemons and helpers outside an .app get a generic executable icon; the terminal
                // symbol reads lighter, so only .app bundles keep theirs.
                let icon = app?.bundleURL?.pathExtension == "app" ? app?.icon : nil
                return Row(
                    process: process,
                    command: command,
                    icon: icon,
                    activatable: app.map { $0.activationPolicy != .prohibited } ?? false
                )
            }
        }

        /// Updates the figures of the rows shown from a newer `top`, leaving their order and
        /// membership alone. A row `top` doesn't list keeps its last figures, and is marked exited
        /// if its process is gone.
        mutating func refreshFigures(_ top: Top) {
            let fresh = top.cpu + top.memory
            changeRows { rows in
                for i in rows.indices {
                    let process = rows[i].process
                    let match = fresh.first { $0.pid == process.pid && $0.name == rows[i].command }
                    rows[i].exited = match == nil && !Processes.isAlive(process.pid)
                    if let match {
                        rows[i].process.cpu = match.cpu
                        rows[i].process.memory = match.memory
                    }
                }
            }
        }

        /// How the process row at `index` of `tab` is drawn. Its row must exist.
        func rowState(_ tab: Tab, _ index: Int) -> RowState {
            let row = rows(tab)[index]
            let quitState = self.quitState(row.process.pid)
            let armed = armedRow(tab) == index
            return RowState(
                canQuit: row.canQuit,
                hovered: hover?.row == index,
                selected: selection(tab).pid == row.process.pid,
                armed: armed,
                pressed: armed && press.map { $0.target.row == index && $0.target.onQuit } == true,
                confirming: confirming(row.process.pid),
                dimmed: row.exited || quitState == .quitting,
                quitState: quitState,
                plain: plainAction(row)
            )
        }

        /// What VoiceOver says for a process row: the name, the figure and any state.
        func rowLabel(_ tab: Tab, _ row: Row) -> String {
            let process = row.process
            let figure = switch tab {
            case .cpu: "\(decimals(process.cpu * 100, 1)) percent CPU"
            case .memory: "\(byteText(process.memory)) \(Self.footprintNote)"
            }
            var parts = [process.name]
            // Same-named rows are told apart by their pid.
            if rows(tab).contains(where: { $0.process.pid != process.pid && $0.process.name == process.name }) {
                parts.append("pid \(process.pid)")
            }
            parts.append(figure)
            if let state = quitState(process.pid) {
                parts.append(state.text.trimmingCharacters(in: ["…"]).lowercased())
            }
            if confirming(process.pid) {
                parts.append("confirm force quit")
            }
            if row.exited {
                parts.append("exited")
            }
            if let reason = process.permission.reason {
                parts.append("can't quit: \(reason.lowercased())")
            }
            return parts.joined(separator: ", ")
        }
    }
}

extension SuspendingClock.Instant {
    fileprivate var elapsed: Duration { .now - self }
}

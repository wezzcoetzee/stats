import AppKit

private let intervalSeconds = 2.0
/// An extra sample this soon after launch, so "Collecting…" is rarely seen, and an extra
/// process and sensor refresh this soon after opening, so they don't wait for the next tick.
private let extraTickSeconds = 0.5
/// A second refresh this soon after opening: the frequency is an average between two sensor
/// samples, so it only appears with this one.
private let frequencyTickSeconds = 1.0
/// A transient popover can close on the status button's mouse-down, so the button's action,
/// which comes on mouse-up, would reopen it. An open request this soon after a close is ignored.
private let reopenGuard = Duration.milliseconds(250)
/// The user default that remembers the last tab.
private let tabKey = "tab"

@MainActor
final class Controller: NSObject, NSPopoverDelegate {
    private let statusItem = NSStatusBar.system.statusItem(withLength: MenuBarLabel.width)
    private let label = MenuBarLabel()
    private let popover = NSPopover()
    private let view = StatsView(opaque: false)
    private let cpu = CpuSampler()
    private let processes = ProcessSampler()
    private let sensors = SensorSampler()
    /// Watches for clicks in other apps while the popover is open, to close it.
    private var clickMonitor: Any?
    /// When the popover last began to close.
    private var closedAt: SuspendingClock.Instant?

    override init() {
        super.init()
        // Remembers where you ⌘-drag the item to, across launches.
        statusItem.autosaveName = "stats"

        let viewController = NSViewController()
        viewController.view = view
        popover.behavior = .transient
        popover.contentViewController = viewController
        popover.delegate = self

        view.tabs.target = self
        view.tabs.action = #selector(switchTab(_:))
        showTab(Tab(rawValue: UserDefaults.standard.integer(forKey: tabKey)) ?? .cpu)
        view.onClose = { [popover] in popover.performClose(nil) }
        view.onQuitFinished = { [weak self] in self?.refreshAfterQuit() }

        if let button = statusItem.button {
            label.frame = button.bounds
            label.autoresizingMask = [.width, .height]
            button.addSubview(label)
            button.setAccessibilityLabel("Stats")
            button.target = self
            button.action = #selector(togglePopover)
        }

        schedule(after: intervalSeconds, repeats: true) { [weak self] in self?.refresh() }
            // Let macOS fire us alongside other wakeups instead of on an exact beat.
            .tolerance = intervalSeconds * 0.1
        schedule(after: extraTickSeconds) { [weak self] in self?.refresh() }
    }

    // MARK: Popover delegate

    func popoverWillClose(_ notification: Notification) {
        closedAt = .now
    }

    func popoverDidClose(_ notification: Notification) {
        // A close that finishes animating after a quick reopen mustn't strip the new monitor.
        guard !popover.isShown else { return }
        removeClickMonitor()
        // Temperature and frequency would be stale on the next opening, so drop them and
        // any sample still waiting; uptime and the processes are refreshed on open.
        _ = sensors.finish()
        processes.discard()
        view.clearReadings()
        view.stopQuitTimer()
        statusItem.button?.highlight(false)
    }

    // MARK: Actions

    @objc private func switchTab(_ sender: NSSegmentedControl) {
        guard let tab = Tab(rawValue: sender.selectedSegment) else { return }
        UserDefaults.standard.set(tab.rawValue, forKey: tabKey)
        showTab(tab)
    }

    @objc private func togglePopover() {
        if popover.isShown {
            popover.performClose(nil)
            return
        }
        if let closedAt, .now - closedAt < reopenGuard { return }
        guard let button = statusItem.button else { return }
        // Whatever the pointer or keys last pointed at belongs to the previous opening.
        view.resetInteraction()
        // One blocking run so the list is current on open, and the baseline for the next. No
        // overlapped run yet: it would start too close to this one to measure. The details
        // refresh below waits for one instead, then later runs overlap the ticks.
        processes.start()
        if let top = processes.finish(topProcesses) {
            view.setProcesses(top)
        }
        // Readings arrive from the next tick on; until then the view shows the last ones, so
        // don't wait the full interval for it.
        sensors.start()
        for seconds in [extraTickSeconds, frequencyTickSeconds] {
            schedule(after: seconds) { [weak self] in self?.refreshDetails() }
        }

        // Becoming active lets a click anywhere else close the popover.
        NSApplication.shared.activate()
        popover.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
        button.highlight(true)
        closeOnClickElsewhere()
        view.focus()
    }

    // MARK: Refreshing

    private func showTab(_ tab: Tab) {
        view.setTab(tab)
        popover.contentSize = view.frame.size
    }

    private func refresh() {
        if let usage = cpu.sample(), let memory = Memory.sample() {
            show(Sample(cpu: usage, memory: memory))
        }
        // The processes and sensors don't depend on the system sample.
        refreshDetails()
    }

    private func show(_ sample: Sample) {
        let cpu = sample.cpu.percents().total
        let pressure = sample.memory.pressure
        let used = Double(sample.memory.used) / Double(sample.memory.total)
        view.record(sample)
        guard let button = statusItem.button else { return }
        let sustained = view.cpuSustained
        // CPU turns orange once it's been high for a while, memory with any pressure.
        let memoryTint: MenuBarLabel.Tint = switch pressure {
        case .normal: .plain
        case .warning: .warning
        case .critical: .critical
        }
        label.rows = [
            .init(value: percentText(cpu), tint: sustained ? .warning : .plain),
            .init(value: percent(used), tint: memoryTint),
        ]
        let busy = sustained ? ", \(sustainedLabel)" : ""
        let pressureText = pressurePhrase(pressure).map { ", \($0)" } ?? ""
        button.setAccessibilityLabel(
            "CPU \(cpu) percent\(busy), memory \(wholePercent(used)) percent\(pressureText)")
    }

    /// Processes and sensors are the expensive samples, so they only run while it's open.
    private func refreshDetails() {
        guard popover.isShown else {
            // Nothing is read while closed; a run left over from the opening is reaped unread.
            processes.discard()
            return
        }
        // Right after opening nothing is in flight: run one and wait (~75ms), so this refresh
        // measures the window since the opening's run. Every regular tick reads the previous one.
        if !processes.isRunning {
            processes.start()
        }
        // Nothing new when the run was too close to the last to measure.
        if let top = processes.finish(topProcesses) {
            view.setProcesses(top)
        }
        processes.start()
        if let readings = sensors.finish() {
            view.setReadings(readings)
        }
        sensors.start()
    }

    /// A quit just finished, so the table is a row short. The run in flight started before the
    /// process went and may still list it, so it's reaped and a fresh one is waited for.
    private func refreshAfterQuit() {
        if popover.isShown {
            _ = processes.finish(topProcesses)
            processes.start()
        }
        refreshDetails()
    }

    // MARK: Click monitor

    /// A transient popover closes when another window takes a click, but not always: a click on
    /// the desktop or another app's menu bar item can leave it open. A global monitor sees every
    /// click in other apps; it's only installed while the popover is open, so it costs nothing
    /// the rest of the time. `popoverDidClose` removes it.
    private func closeOnClickElsewhere() {
        removeClickMonitor()
        clickMonitor = NSEvent.addGlobalMonitorForEvents(
            matching: [.leftMouseDown, .rightMouseDown, .otherMouseDown]
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.popover.performClose(nil) }
        }
    }

    private func removeClickMonitor() {
        if let clickMonitor {
            NSEvent.removeMonitor(clickMonitor)
        }
        clickMonitor = nil
    }
}

@discardableResult
@MainActor
private func schedule(after seconds: TimeInterval, repeats: Bool = false, _ action: @escaping @MainActor () -> Void) -> Timer {
    Timer.scheduledTimer(withTimeInterval: seconds, repeats: repeats) { _ in
        MainActor.assumeIsolated(action)
    }
}

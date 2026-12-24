import AppKit

// The popover. A CPU / Memory tab switch over one custom view that draws the chosen tab in
// drawRect:, so there's no view tree or layout engine to run, and AppKit only calls it while
// the popover is on screen. The tab switch and the settings menu are the only subviews.
//
// Both tabs are the same height and start their process rows at the same y, so the table and
// footer never jump when switching.
//
// Hovering a process row we may quit swaps its icon for a ✕ and, with the pointer on it, the CPU
// or memory figure for "Quit" (or "Force Quit" while ⌥ is held), and the footer's hint for
// "⌥ force quit". The armed ✕ is a red disc with a white cross, dimmer while pressed. A click
// acts on mouse-up, and only if the pointer is still on the ✕ it went down on, so dragging off
// cancels (the ✕ goes back to grey while off it). The row stays, dimmed and reading "Quitting…",
// until the process is gone, or "Still running" if it outlasts Quit.stuckAfter. If the request
// can't be sent the row reads "Couldn't quit" for Quit.failedFor. A row's quit state wins over
// "Quit"; only ⌥ still offers "Force Quit". A quit finishes when the process is gone
// (`kill(pid, 0)`), not when it drops out of the top 8. While a quit is pending and the popover
// is open, a timer polls for that every Quit.poll and redraws at the deadlines (a confirmation's
// too), and drops the row of a finished quit at once. With nothing pending there is no timer.
// Only ⌥ (click, ⌥⌘⌫, VoiceOver's "Force Quit") ever force quits. Force quitting an app, which may
// hold unsaved work, from the mouse or keyboard first reads "Confirm" for Confirm.duration and
// needs a second ⌥-press on the same row, ignored inside the double-click interval of the first
// (or as a double-click), and the armed row reads "Confirm" only while ⌥ is held; other
// processes, and VoiceOver's action, go straight through. A request that finds the process
// already gone counts as a finished quit, not a failure. When a quit finishes, the view asks its
// owner for a refill of the table (onQuitFinished) rather than waiting for the next sample. On a
// "Still running" app a plain click, ⌘⌫ or VoiceOver's "Quit" brings the app forward instead,
// since it is usually waiting on a save dialog, and the armed row reads "Show"; a stuck non-app
// has no plain action. Processes we may not quit have no ✕: their icon stays (an app's, dimmer at
// 0.4, or a lock), and on hover or selection the figure gives way to why: "System" (root's,
// `loginwindow`, `launchd`) or "Other user". Names are primary, except secondary on rows on their
// way out. A name that doesn't fit is shortened in the middle, and a tooltip on every row gives it
// in full with the pid.
//
// While the pointer is over the rows, new process samples are held and applied when it leaves,
// so rows never move under a click; only their figures keep updating. Each held sample also
// checks the shown rows that it no longer lists: one whose process is gone reads "Exited",
// dimmed, and its ✕ does nothing. A sample that shows a quit finished is applied at once and the
// pointer's hover is dropped, so the next click needs a fresh mouse move.
//
// The view is first responder while the popover is open: ↑/↓ select a row (so does clicking one
// outside its ✕), ⌘⌫ quits it (⌥⌘⌫ forces; either beeps when it can send nothing), ⌘1/⌘2 switch
// tabs, ⌘Q quits Stats and Esc closes. ⌘⌫ and ⌥⌘⌫ ignore key auto-repeat. Each tab remembers its own selection,
// which follows its process across updates. When the process goes away nothing is selected
// (VoiceOver hears "No selection"), and the next ↓ lands on the row now at its index, ↑ on the one
// above. A selected row keeps its figure (or its reason, when it can't be quit). The footer's hint
// follows the selected row's state. Quits are announced to VoiceOver as they start, finish or
// fail, and ↑/↓ announce the row they land on; its label adds the pid when another listed row has
// the same name.
//
// The CPU figures come from CpuUsage.percents(), rounded once so the headline is System plus
// User, and the headline turns orange, with " · high for 30s" after it, under the menu bar's
// rule: see cpuSustained. Memory rows' tooltip and VoiceOver label say the figure is a footprint
// that includes compressed memory.
//
// VoiceOver sees the same layout. Every drawing function reports what it draws, with its frame
// and a stable Key, to an Items. drawRect: passes a disabled one; accessibilityChildren runs the
// same drawing code once into a throwaway 1-pixel bitmap with a recording one, so the frames and
// labels can't drift from the drawing and nothing extra runs unless VoiceOver asks. Elements are
// matched by key, so they survive chips appearing and rows reordering. Purely visual hints (the
// keyboard hint, the pressure dot on the CPU tab) aren't reported.
//
// The 10pt table headers and footer hints use smallSecondary(), stronger than the system's
// secondary colour in the light appearance. Status text uses warningText(), warningLarge() and
// criticalText(), darker in the light appearance to stay readable; dots keep the system colours.
// Graph bands, core bars and legend swatches are the system colours tinted by tint(_:), whose
// alpha follows the appearance and Increase Contrast.
//
// The view is split across files: this one has its lifecycle, events, keyboard and the quit
// flow; ViewModel.swift what it shows; ViewDrawing.swift both tabs' drawing;
// ViewAccessibility.swift the VoiceOver elements; ViewStyle.swift fonts, colours and formatting.

@MainActor final class StatsView: NSView {
    /// The CPU / Memory switch. Its owner sets the target, since switching resizes the popover.
    let tabs = StatsView.makeTabSwitch()
    /// What Esc does.
    var onClose: (() -> Void)?
    /// What happens when a quit finishes (the process is gone) while the popover is open.
    var onQuitFinished: (() -> Void)?

    private(set) var model = Model()
    private(set) var tab = Tab.cpu
    let efficiencyCores = CPU.efficiencyCoreCount()
    /// Paint a window background. The popover supplies its own; offscreen snapshots don't.
    private let paintsBackground: Bool
    let settings = StatsView.makeSettingsMenu()
    /// VoiceOver's elements, built when it first asks and kept so its focus survives updates.
    var elements: [Slot] = []
    /// Polls pending quits and a confirmation's deadline. Only exists while either is pending and
    /// the popover is open.
    private var quitTimer: Timer?
    /// The rows VoiceOver was last told about, so a layout change is posted only when they differ.
    private var toldRows: [pid_t] = []
    /// Tracks whether ⌥ was held on the last flagsChanged event, to avoid redundant redraws.
    private var optionHeld = false

    init(opaque: Bool) {
        paintsBackground = opaque
        super.init(frame: NSRect(x: 0, y: 0, width: Layout.width, height: Layout.height))
        addSubview(tabs)
        addSubview(settings)
        addTrackingArea(NSTrackingArea(
            rect: .zero,
            options: [.mouseMoved, .mouseEnteredAndExited, .activeAlways, .inVisibleRect],
            owner: self,
            userInfo: nil
        ))
        setTab(.cpu)
    }

    required init?(coder: NSCoder) {
        fatalError("StatsView is built in code")
    }

    // MARK: Drawing

    // Top-left origin, so layout reads top to bottom.
    override var isFlipped: Bool { true }

    override func draw(_ dirtyRect: NSRect) {
        if paintsBackground {
            NSColor.windowBackgroundColor.setFill()
            NSBezierPath(rect: bounds).fill()
        }
        painter(Items(recording: false)).draw()
    }

    func painter(_ items: Items) -> Painter {
        Painter(model: model, tab: tab, efficiencyCores: efficiencyCores, items: items)
    }

    // The tab switch and the settings menu are real views, so they stay in the children,
    // around the drawn items, in visual order.
    override func accessibilityChildren() -> [Any]? {
        accessibilityElements()
    }

    // MARK: Owner's API

    /// Makes this the first responder, so it gets the keys. Needs the view to be in a window.
    func focus() {
        window?.makeFirstResponder(self)
    }

    /// Shows `tab` and resizes to fit it.
    func setTab(_ tab: Tab) {
        dropPointer()
        self.tab = tab
        tabs.selectedSegment = tab.rawValue
        showPressureDot(model.pressure)
        setFrameSize(NSSize(width: Layout.width, height: Layout.height))
        let size = settings.frame.size
        settings.setFrameOrigin(NSPoint(
            x: Layout.width - Layout.pad - size.width,
            y: Layout.height - Layout.pad - size.height
        ))
        // Clicking the switch makes it first responder; the keys belong to the view.
        focus()
        rowsChanged()
        needsDisplay = true
        // A different set of items, so VoiceOver should look again.
        postLayoutChanged()
    }

    /// Forgets the pointer, every tab's keyboard row and any confirmation. For opening, when
    /// whatever they pointed at belongs to the last visit. Also repaints, since the samples
    /// recorded while closed didn't.
    func resetInteraction() {
        dropPointer()
        model.selections = Model.noSelections
        model.confirm = nil
        syncQuitTimer()
        needsDisplay = true
    }

    /// Adds a sample to the history, and repaints only while the popover is on screen: a closed
    /// popover keeps its window offscreen, and AppKit would still repaint the view in it on
    /// every tick.
    func record(_ sample: Sample) {
        if model.record(sample) {
            showPressureDot(sample.memory.pressure)
        }
        if window?.isVisible == true {
            needsDisplay = true
        }
    }

    /// Whether the CPU averaged 90% or more over the last 30 seconds. The menu bar and the
    /// popover's headline both turn orange on it.
    var cpuSustained: Bool { model.cpuSustained }

    /// Releases transient per-visit state (process rows and their app icons, sensor readings,
    /// tooltips, VoiceOver elements, and pending quit polling) when the popover closes.
    func clearPopoverState() {
        stopQuitTimer()
        model.clearTransient()
        removeAllToolTips()
        elements.removeAll()
        toldRows.removeAll()
        optionHeld = false
    }

    func setReadings(_ readings: Readings) {
        model.readings = Readings(
            temperature: readings.temperature,
            // Frequency is an average since the previous sample, so the first sample after
            // opening has none. Keep showing the last one rather than flicker.
            frequency: readings.frequency ?? model.readings.frequency
        )
        needsDisplay = true
    }

    /// Shows a new process sample, unless the pointer is over the rows: then it waits for the
    /// pointer to leave. A sample that shows a quit finished doesn't wait: the finished row goes
    /// now, and the pointer's hover with it, so the next click needs a fresh mouse move.
    func setProcesses(_ top: Top) {
        let finished = model.quits.contains {
            !$0.failed && !top.lists($0.pid) && !Processes.isAlive($0.pid)
        }
        var announcements: [String] = []
        if model.hover != nil && !finished {
            model.refreshFigures(top)
            model.held = top
        } else {
            model.hover = nil
            model.held = nil
            announcements = model.apply(top, shown: tab)
            rowsChanged()
        }
        needsDisplay = true
        announce(announcements)
    }

    /// For `--snapshot --hover`: the pointer on the ✕ of the first process we may quit.
    func hoverFirstQuit() {
        let rows = model.rows(tab)
        setHover(rows.firstIndex { $0.process.quittable }.map {
            Hover(row: $0, pid: rows[$0].process.pid, onQuit: true)
        })
    }

    /// For when the popover closes, whatever is still pending.
    func stopQuitTimer() {
        quitTimer?.invalidate()
        quitTimer = nil
    }

    // MARK: Pressure dot

    /// Marks the Memory segment with the pressure's colour, except on the Memory tab, whose own
    /// chip says it.
    private func showPressureDot(_ pressure: Pressure) {
        let segment = Tab.memory.rawValue
        tabs.setImage(tab == .memory ? nil : Self.pressureDot(pressure), forSegment: segment)
        let tip = pressurePhrase(pressure).map { "\(Self.memoryTip), \($0)" } ?? Self.memoryTip
        tabs.setToolTip(tip, forSegment: segment)
    }

    // MARK: Mouse

    // The popover's first click should hit a ✕, not just focus the window.
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func mouseMoved(with event: NSEvent) {
        setHover(hover(at: event))
    }

    override func mouseExited(with event: NSEvent) {
        setHover(nil)
    }

    // Only act on what's drawn under the pointer: the list is held while the pointer is over
    // it, but a stale ✕ must still never reach another process. Mouse-down arms the target;
    // mouse-up acts if the pointer is still on it.
    override func mouseDown(with event: NSEvent) {
        let at = hover(at: event)
        let next = model.hover.flatMap { $0 == at ? Press(target: $0, inside: true) : nil }
        if next != nil || model.press != nil {
            model.press = next
            needsDisplay = true
        }
    }

    override func mouseDragged(with event: NSEvent) {
        guard let target = model.press?.target else { return }
        let inside = target == hover(at: event)
        if model.press?.inside != inside {
            model.press?.inside = inside
            needsDisplay = true
        }
    }

    override func mouseUp(with event: NSEvent) {
        let at = hover(at: event)
        let press = model.press
        if press != nil {
            model.press = nil
            needsDisplay = true
        }
        guard let target = press?.target, target == at, model.hover == at else { return }
        if target.onQuit && model.row(tab, target.row)?.canQuit == true {
            let force = event.modifierFlags.contains(.option)
            // A plain double-click's second click never counts. A forced one goes on to the
            // confirm, whose own guard is capped, since a slow double-click setting would
            // otherwise count every confirming click as part of a double-click.
            if force || event.clickCount <= 1 {
                requestQuit(target.pid, force: force)
            }
        } else {
            model.select(tab, target.pid)
            needsDisplay = true
        }
    }

    private func hover(at event: NSEvent) -> Hover? {
        let point = convert(event.locationInWindow, from: nil)
        // Until the first sample, only "Collecting…" is drawn, so there are no rows to hit.
        guard model.latest != nil,
              point.y >= Layout.rowsTop,
              (Layout.pad - 5...Layout.width - Layout.pad + 5).contains(point.x)
        else { return nil }
        let index = Int((point.y - Layout.rowsTop) / Layout.row)
        return model.row(tab, index).map {
            Hover(row: index, pid: $0.process.pid, onQuit: point.x < Layout.quitEdge)
        }
    }

    private func setHover(_ hover: Hover?) {
        guard model.hover != hover else { return }
        model.hover = hover
        var announcements: [String] = []
        if let hover {
            // The pointer takes over from the keyboard, unless it's on the selected row.
            if model.selection(tab).pid != hover.pid {
                model.select(tab, nil)
            }
        } else if let top = model.held {
            model.held = nil
            announcements = model.apply(top, shown: tab)
            rowsChanged()
        }
        needsDisplay = true
        announce(announcements)
    }

    /// Forgets the pointer, applying any held sample. For tab switches, when what it pointed at
    /// is stale; each tab keeps its keyboard row.
    private func dropPointer() {
        setHover(nil)
        model.press = nil
    }

    // MARK: Quitting

    /// Asks `pid` to quit, if it's a listed process we may quit, and marks its row. Only `force`
    /// ever force quits. A row already quitting only takes a force; so does a stuck one, except
    /// that a stuck app is brought forward instead, to show the dialog it's waiting on. Says
    /// whether the request was sent. Every way to quit, from mouse to VoiceOver, comes through here.
    @discardableResult
    func quitProcess(_ pid: pid_t, force: Bool) -> Bool {
        guard let row = model.quittable(tab, pid) else { return false }
        let name = row.process.name
        if !force {
            switch model.plainAction(row) {
            case nil:
                return false
            case .show:
                let shown = Processes.activate(pid)
                if shown {
                    announce("Showing \(name)")
                }
                return shown
            case .quit:
                break
            }
        }
        // A process that exited before the request landed is a finished quit, not a failure.
        let sent = Processes.quit(pid, force: force)
        let failed = !sent && Processes.isAlive(pid)
        model.quits.removeAll { $0.pid == pid }
        model.quits.append(Quit(pid: pid, name: name, failed: failed))
        model.confirm = nil
        syncQuitTimer()
        needsDisplay = true
        announce("\(failed ? "Couldn't quit" : "Quitting") \(name)")
        return !failed
    }

    /// A quit from the mouse or keyboard. Force quitting an app, which may hold unsaved work,
    /// first asks for a second ⌥-press on the same row within Confirm.duration (one inside the
    /// double-click interval of the first is ignored); anything else, and VoiceOver's "Force
    /// Quit" action, goes straight to quitProcess. Says whether it did something.
    @discardableResult
    private func requestQuit(_ pid: pid_t, force: Bool) -> Bool {
        guard force, let app = model.quittable(tab, pid), app.activatable else {
            return quitProcess(pid, force: force)
        }
        if let confirm = model.confirm, confirm.pid == pid, confirm.active {
            return confirm.hasty || quitProcess(pid, force: force)
        }
        model.confirm = Confirm(pid: pid)
        syncQuitTimer()
        needsDisplay = true
        announce("Force quit \(app.process.name)? Press again to confirm")
        return true
    }

    /// Runs while a quit or a confirmation is pending: drops the rows of quits that finished,
    /// and redraws when a quit or confirmation passes a deadline. Stops the timer when nothing is
    /// pending any more.
    private func checkQuits() {
        var redraw = false
        if let confirm = model.confirm, !confirm.active {
            model.confirm = nil
            redraw = true
        }
        var gone: [Quit] = []
        model.quits.removeAll { quit in
            let finished = !quit.failed && !Processes.isAlive(quit.pid)
            if finished {
                gone.append(quit)
            }
            return finished
        }
        for i in model.quits.indices {
            let state = model.quits[i].state
            redraw = redraw || model.quits[i].shown != state
            model.quits[i].shown = state
        }
        var lost = false
        if !gone.isEmpty {
            redraw = true
            // As when a sample shows a quit finished: the next click needs a fresh mouse move.
            model.hover = nil
            model.press = nil
            // A held sample predates the quit and may still list the process.
            model.held = nil
            let pids = Set(gone.map(\.pid))
            lost = model.keepingSelection(tab) { model in
                model.changeRows { $0.removeAll { pids.contains($0.process.pid) } }
            }
            rowsChanged()
        }
        if redraw {
            needsDisplay = true
        }
        syncQuitTimer()
        announce(gone.map { "\($0.name) quit" } + (lost ? [Self.noSelection] : []))
        // The rows left are one short of a full table until the next sample.
        if !gone.isEmpty {
            onQuitFinished?()
        }
    }

    /// Runs the timer exactly while a quit or a confirmation is pending.
    private func syncQuitTimer() {
        let pending = model.confirm != nil || model.quits.contains { $0.pending }
        if !pending {
            stopQuitTimer()
        } else if quitTimer == nil {
            // The timer is scheduled on the main run loop, so it fires on the main thread.
            quitTimer = Timer.scheduledTimer(withTimeInterval: Quit.poll, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated { self?.checkQuits() }
            }
        }
    }

    // MARK: Rows, tooltips and announcements

    /// After the shown rows change: rebuilds their tooltips, and tells VoiceOver to look again
    /// when different processes are listed (not every tick, when only figures move).
    private func rowsChanged() {
        refreshTooltips()
        let pids = model.rows(tab).map(\.process.pid)
        if toldRows != pids {
            toldRows = pids
            postLayoutChanged()
        }
    }

    private func postLayoutChanged() {
        NSAccessibility.post(element: self, notification: .layoutChanged)
    }

    /// One tooltip rectangle per row on this tab. The row's index goes in the user data, and
    /// view(_:stringForToolTip:point:userData:) decides what to say.
    private func refreshTooltips() {
        removeAllToolTips()
        for row in model.rows(tab).indices {
            let frame = NSRect(
                x: Layout.nameX,
                y: Layout.rowsTop + CGFloat(row) * Layout.row,
                width: Layout.width - Layout.pad - Layout.nameX,
                height: Layout.row
            )
            // An index, never dereferenced; row 0 is a nil pointer, which reads back as 0.
            addToolTip(frame, owner: self, userData: UnsafeMutableRawPointer(bitPattern: row))
        }
    }

    private func announce(_ announcements: [String]) {
        announcements.forEach(announce)
    }

    /// Has VoiceOver say `text`.
    private func announce(_ text: String) {
        NSAccessibility.post(
            element: self,
            notification: .announcementRequested,
            userInfo: [.announcement: text]
        )
    }

    // MARK: Keyboard

    override var acceptsFirstResponder: Bool { true }

    override func keyDown(with event: NSEvent) {
        if !handleKey(event) {
            // Routes Esc to cancelOperation(_:), and beeps at keys nothing wants.
            interpretKeyEvents([event])
        }
    }

    // ⌥ switches "Quit" to "Force Quit" on an armed row.
    override func flagsChanged(with event: NSEvent) {
        let option = event.modifierFlags.contains(.option)
        guard option != optionHeld else { return }
        optionHeld = option
        if model.armedRow(tab) != nil || model.confirm != nil {
            needsDisplay = true
        }
    }

    override func cancelOperation(_ sender: Any?) {
        onClose?()
    }

    private func handleKey(_ event: NSEvent) -> Bool {
        let flags = event.modifierFlags
        let command = flags.contains(.command)
        let force = flags.contains(.option)
        switch (command, event.keyCode) {
        case (false, KeyCode.up): moveSelection(-1)
        case (false, KeyCode.down): moveSelection(1)
        // Holding the key mustn't repeat the quit, or confirm a force quit by itself.
        case (true, KeyCode.delete) where event.isARepeat: break
        case (true, KeyCode.delete):
            guard let pid = model.selection(tab).pid, requestQuit(pid, force: force) else {
                NSSound.beep()
                break
            }
        case (true, KeyCode.one): selectTab(.cpu)
        case (true, KeyCode.two): selectTab(.memory)
        // A menu bar app has no main menu to carry ⌘Q, and the settings menu only offers it.
        case (true, KeyCode.q): NSApplication.shared.terminate(nil)
        default: return false
        }
        return true
    }

    /// Moves the keyboard's row by `step`, starting from the end it's heading away from.
    private func moveSelection(_ step: Int) {
        // The pointer may still be over the rows; the keyboard takes over from it.
        setHover(nil)
        let rows = model.rows(tab)
        guard let last = rows.indices.last else { return }
        let next = switch (model.selectedIndex(tab), model.selection(tab).cursor) {
        case let (index?, _): min(max(index + step, 0), last)
        // The selection went away: land on the row now at its index, or the one above.
        case let (nil, cursor?) where step > 0: min(cursor, last)
        case let (nil, cursor?): min(max(cursor - 1, 0), last)
        case (nil, nil) where step > 0: 0
        case (nil, nil): last
        }
        let label = model.rowLabel(tab, rows[next])
        model.select(tab, rows[next].process.pid)
        needsDisplay = true
        announce(label)
    }

    /// Switches tabs the way a click on the switch does, so the owner handles both alike.
    private func selectTab(_ tab: Tab) {
        tabs.selectedSegment = tab.rawValue
        tabs.sendAction(tabs.action, to: tabs.target)
    }

    // MARK: Subviews

    private static let cpuTip = "CPU (⌘1)"
    private static let memoryTip = "Memory (⌘2)"
    /// What VoiceOver hears when the selected row's process goes away.
    static let noSelection = "No selection"

    private static func makeTabSwitch() -> NSSegmentedControl {
        let tabs = NSSegmentedControl(
            labels: ["CPU", "Memory"],
            trackingMode: .selectOne,
            target: nil,
            action: nil
        )
        tabs.segmentDistribution = .fillEqually
        tabs.setToolTip(cpuTip, forSegment: Tab.cpu.rawValue)
        tabs.setToolTip(memoryTip, forSegment: Tab.memory.rawValue)
        tabs.frame = NSRect(x: Layout.pad, y: Layout.pad, width: Layout.inner, height: Layout.tabsHeight)
        return tabs
    }

    /// A gear that pulls down Open at Login and Quit Stats. ⌘Q itself is handled in handleKey.
    private static func makeSettingsMenu() -> NSPopUpButton {
        let button = NSPopUpButton(frame: .zero, pullsDown: true)
        button.controlSize = .small
        button.imagePosition = .imageOnly
        (button.cell as? NSPopUpButtonCell)?.arrowPosition = .noArrow
        button.toolTip = "Settings"
        button.setAccessibilityLabel("Settings")
        // A pull-down shows its first item on the button and leaves it out of the menu.
        let face = NSMenuItem()
        face.image = NSImage(systemSymbolName: "gearshape", accessibilityDescription: "Settings")
        let quit = NSMenuItem(title: "Quit Stats", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        quit.target = NSApplication.shared
        for item in [face, LoginMenuItem(), .separator(), quit] {
            button.menu?.addItem(item)
        }
        button.sizeToFit()
        // sizeToFit still leaves room for the arrow it doesn't draw.
        button.frame.size.width = 24
        return button
    }
}

extension StatsView: NSViewToolTipOwner {
    // A row's full name and pid, which tells apart processes with the same name.
    func view(
        _ view: NSView,
        stringForToolTip tag: NSView.ToolTipTag,
        point: NSPoint,
        userData data: UnsafeMutableRawPointer?
    ) -> String {
        guard let row = model.row(tab, Int(bitPattern: data)) else { return "" }
        let note = tab == .memory ? "\nMemory \(Model.footprintNote)" : ""
        return "\(row.process.name)\npid \(row.process.pid)\(note)"
    }
}

private enum KeyCode {
    static let one: UInt16 = 18
    static let two: UInt16 = 19
    static let q: UInt16 = 12
    static let delete: UInt16 = 51
    static let down: UInt16 = 125
    static let up: UInt16 = 126
}

/// What colour alone says about the memory pressure, for VoiceOver and tooltips.
func pressurePhrase(_ pressure: Pressure) -> String? {
    switch pressure {
    case .normal: nil
    case .warning: "memory pressure warning"
    case .critical: "memory pressure critical"
    }
}

import AppKit

// Both tabs' drawing. Each function draws its part and reports it to the pass's Items, so
// VoiceOver's elements come from the same code (see the notes at the top of StatsView.swift).

extension StatsView {
    enum Layout {
        static let width: CGFloat = 300
        static let pad: CGFloat = 14
        static let inner = width - 2 * pad

        // Section heights. drawCpu and drawMemory step through the same ones, and both end exactly
        // at rowsTop: the Memory graph takes whatever height the CPU tab spends on legend, core
        // bars and load.
        static let tabsHeight: CGFloat = 24
        /// Where drawing starts, under the tab switch.
        static let top = pad + tabsHeight + 12
        static let header: CGFloat = 38
        static let chips: CGFloat = 28
        /// The CPU graph and the gap under it.
        static let graph: CGFloat = 80
        static let line: CGFloat = 18
        static let legend = line + 4
        /// A legend sits this much closer to its graph than to what follows.
        static let legendLift: CGFloat = 4
        /// Graph wells and row highlights.
        static let radius: CGFloat = 5
        static let coreBars: CGFloat = 26
        /// The bars and the captions under them.
        static let cores = coreBars + 6 + line
        /// The gap, separator and gap between sections.
        static let sectionBreak: CGFloat = 20
        static let tableHeader: CGFloat = 18
        static let row: CGFloat = 20
        /// Gap, separator, gap and the Quit Stats button.
        static let footer = 6 + 1 + 8 + 20 + pad
        /// Extra space above the load average, which sits apart from the core captions.
        static let loadGap: CGFloat = 4
        /// The memory legend is a grid of this many rows.
        static let memoryLegendRows: CGFloat = 2
        /// Between the chips and the process table: graph, legend, cores and load average on the
        /// CPU tab.
        static let body = graph + legend + cores + loadGap + line + sectionBreak
        /// Its legend is drawn `legendLift` above where it's laid out, which the graph gets back.
        static let memoryGraph = body - memoryLegendRows * line - sectionBreak + legendLift
        /// Where the process rows start, and the whole popover's height. The same on both tabs.
        static let rowsTop = top + header + chips + body + tableHeader
        static let height = rowsTop + CGFloat(topProcesses) * row + footer
        /// The process rows' ✕ / icon column; clicks left of this edge quit.
        static let quitEdge = pad + 24
        /// Where a process row's name starts.
        static let nameX = pad + 23
        static let selectionAlpha: CGFloat = 0.25
        /// The CPU legend's relative column widths, sized so each fits its label and a value at 100%.
        static let cpuLegendShares: [CGFloat] = [1.15, 1, 0.85]
        /// Compressed is the widest memory label, so the first column gets the larger share.
        static let memoryLegendShares: [CGFloat] = [11, 9]
    }

    /// One drawing pass over the shown tab.
    @MainActor struct Painter {
        let model: Model
        let tab: Tab
        let efficiencyCores: Int
        let items: Items
        let style = Styles()
        let palette = Palette()

        func draw() {
            guard let sample = model.latest else {
                centered("Collecting…", label: "Collecting", key: "collecting",
                         in: NSRect(x: 0, y: 0, width: Layout.width, height: Layout.height))
                return
            }
            let y = switch tab {
            case .cpu: drawCpu(sample.cpu)
            case .memory: drawMemory(sample.memory)
            }
            assert(y == Layout.rowsTop, "drawCpu/drawMemory and the layout constants disagree")
            processTable()
            separator(Layout.height - Layout.footer + 6)
            footerHint()
        }

        /// The keys that do something now, level with the Quit Stats button's label, and short
        /// enough to stay clear of it (the longest is the first). A selected row says what its keys
        /// do, if anything. VoiceOver has the keys' own announcements.
        private func footerHint() {
            let rows = model.rows(tab)
            let hints: [(keys: String, action: String)] =
                if rows.contains(where: { model.confirming($0.process.pid) }) {
                    [("⌥", "again to force quit")]
                } else if model.armedRow(tab) != nil {
                    [("⌥", "force quit")]
                } else if let index = model.selectedIndex(tab) {
                    switch model.plainAction(rows[index]) {
                    case .quit: [("⌘⌫", "quit"), ("⌥⌘⌫", "force")]
                    case .show: [("⌘⌫", "show"), ("⌥⌘⌫", "force")]
                    case nil where rows[index].canQuit: [("⌥⌘⌫", "force quit")]
                    case nil: []
                    }
                } else {
                    [("↑↓", "select"), ("⌘⌫", "quit process")]
                }
            let y = Layout.height - Layout.pad - 16
            var x = Layout.pad
            for hint in hints {
                x = style.hintKey.draw(hint.keys, x: x, y: y) + 3
                x = style.hint.draw(hint.action, x: x, y: y) + 10
            }
        }

        // MARK: CPU

        /// Draws the CPU tab down to the process rows, and returns where they start.
        private func drawCpu(_ cpu: CpuUsage) -> CGFloat {
            var y = Layout.top
            let percents = cpu.percents()
            let busy = model.cpuSustained
            let frame = header(busy ? style.bigWarning : style.big, y, percentText(percents.total),
                               busy ? " · high for 30s" : "")
            items.add("headline", .text, frame) {
                "CPU \(percentText(percents.total))\(busy ? ", \(sustainedLabel)" : "")"
            }
            y += Layout.header

            let readings = model.readings
            // Uptime first: it's always there, so the others appearing never shift it.
            let chips = [
                Sys.uptime().map { Chip(key: "uptime", text: "Up \(uptimeText($0))", style: style.chip) },
                readings.temperature.map(temperatureChip),
                readings.frequency.map {
                    Chip(key: "frequency", text: "\(decimals($0 / 1000, 2)) GHz", style: style.chip)
                },
            ].compactMap { $0 }
            chipRow(chips, y)
            y += Layout.chips

            let graphFrame = NSRect(x: Layout.pad, y: y, width: Layout.inner, height: Layout.graph - 8)
            graph(model.cpuHistory, [palette.system, palette.user], graphFrame)
            items.add("graph", .graph, graphFrame) {
                graphSummary("CPU", "system and user", model.cpuHistory)
            }
            y += Layout.graph

            legendGrid([
                Legend(label: "System", value: percentText(percents.system), color: palette.system),
                Legend(label: "User", value: percentText(percents.user), color: palette.user),
                Legend(label: "Idle", value: percentText(percents.idle), color: nil),
            ], shares: Layout.cpuLegendShares, y: y - Layout.legendLift)
            y += Layout.legend

            coreBars(cpu, NSRect(x: Layout.pad, y: y, width: Layout.inner, height: Layout.coreBars))
            y += Layout.cores

            y += Layout.loadGap
            let (one, five, fifteen) = cpu.loadAverage
            // Short, so three pairs fit at any value; VoiceOver gets the full name.
            style.secondary.draw("Load", x: Layout.pad, y: y)
            // Each value ends at a legend column's end, with its caption just before it: 1m under
            // the System value, 5m under User's and 15m at the margin. Digits are monospaced, so
            // the pairs only move when a value gains or loses a digit.
            func pair(_ name: String, _ value: Double, _ right: CGFloat) {
                let valueX = style.bodyMono.drawRight(loadText(value), right: right, y: y)
                style.secondary.drawRight(name, right: valueX - 4, y: y)
            }
            pair("1m", one, columnRight(Layout.cpuLegendShares, 0))
            pair("5m", five, columnRight(Layout.cpuLegendShares, 1))
            pair("15m", fifteen, Layout.width - Layout.pad)
            items.add("load", .text, NSRect(x: Layout.pad, y: y, width: Layout.inner, height: Layout.line)) {
                "Load average: 1 minute \(loadText(one)), 5 minutes \(loadText(five)), 15 minutes \(loadText(fifteen))"
            }
            y += Layout.line + Layout.sectionBreak
            separator(y - Layout.sectionBreak / 2)
            return y + Layout.tableHeader
        }

        /// One bar per core, performance cores first, then efficiency cores, each group captioned
        /// like a legend entry with its average load.
        private func coreBars(_ cpu: CpuUsage, _ frame: NSRect) {
            let split = min(efficiencyCores, cpu.cores.count)
            let (efficiency, performance) = (cpu.cores[..<split], cpu.cores[split...])
            let bars = performance.map { ($0, palette.performance) } + efficiency.map { ($0, palette.efficiency) }

            let gap: CGFloat = 3
            // The two kinds of core are set apart by a wider gap.
            let extra: CGFloat = efficiency.isEmpty || performance.isEmpty ? 0 : 6 - gap
            let count = CGFloat(max(cpu.cores.count, 1))
            let barWidth = (frame.width - gap * (count - 1) - extra) / count
            func barX(_ i: Int) -> CGFloat {
                frame.minX + CGFloat(i) * (barWidth + gap) + (i >= performance.count ? extra : 0)
            }
            let bottom = frame.minY + frame.height
            for (i, (value, color)) in bars.enumerated() {
                let x = barX(i)
                fill(NSRect(x: x, y: frame.minY, width: barWidth, height: frame.height), .well, radius: 2)
                // Never thinner than 2pt, so an idle core still shows.
                let height = max(value * frame.height, 2)
                let top = bottom - height
                let area = NSBezierPath(roundedRect: NSRect(x: x, y: top, width: barWidth, height: height),
                                        xRadius: 2, yRadius: 2)
                let edge = NSBezierPath()
                edge.move(to: NSPoint(x: x + 2, y: top + 0.5))
                edge.line(to: NSPoint(x: x + barWidth - 2, y: top + 0.5))
                band(area, edge: edge, color)
            }

            items.add("cores", .graph, frame) {
                let order = efficiency.isEmpty ? "" : ", performance cores first"
                let loads = bars.map { percent($0.0) }.joined(separator: ", ")
                return "Load per core, \(cpu.cores.count) cores\(order): \(loads)"
            }
            let load = cpu.byKind(efficiencyCores: efficiencyCores)
            let captionY = bottom + 6
            let name = efficiency.isEmpty ? "Cores" : "P-cores"
            legendItem(Legend(label: name, value: percent(load.performance), color: palette.performance),
                       x: frame.minX, y: captionY)
            if !efficiency.isEmpty {
                let caption = Legend(label: "E-cores", value: percent(load.efficiency), color: palette.efficiency)
                // Under its first bar, unless that would run past the margin.
                let x = min(barX(performance.count), frame.minX + frame.width - caption.width(style))
                legendItem(caption, x: x, y: captionY)
            }
        }

        // MARK: Memory

        /// Draws the Memory tab down to the process rows, and returns where they start.
        private func drawMemory(_ memory: Memory) -> CGFloat {
            var y = Layout.top
            // The headline is the sum of the legend's rounded parts, and Available is what's left
            // of the total, so the figures on screen add up.
            let usedTenths = [memory.app, memory.wired, memory.compressed].map(gibTenths).reduce(0, +)
            let usedGib = Double(usedTenths) / 10
            let used = decimals(usedGib, 1)
            let total = decimals(gibibytes(memory.total), 0)
            let share = percent(Double(memory.used) / Double(memory.total))
            let (name, color, chipStyle, big): (String, NSColor, TextStyle, TextStyle) =
                switch memory.pressure {
                case .normal: ("normal", .systemGreen, style.chip, style.big)
                case .warning: ("warning", .systemOrange, style.chip, style.bigWarning)
                case .critical: ("critical", .systemRed, style.chipAlert, style.bigCritical)
                }
            let frame = header(big, y, used, " / \(total) GB · \(share)")
            items.add("headline", .text, frame) { "Memory \(used) of \(total) GB used, \(share)" }
            y += Layout.header

            chipRow([
                Chip(key: "pressure", text: "Pressure \(name)", style: chipStyle, lead: .dot(color)),
                Chip(key: "swap", text: "Swap \(byteText(memory.swapUsed))", style: style.chip),
            ], y)
            y += Layout.chips

            // The graph and its legend share these, so they can't disagree.
            let app = Legend(label: "App", value: byteText(memory.app), color: .systemBlue)
            let wired = Legend(label: "Wired", value: byteText(memory.wired), color: .systemGray)
            let compressed = Legend(label: "Compressed", value: byteText(memory.compressed), color: .systemPurple)
            let graphFrame = NSRect(x: Layout.pad, y: y, width: Layout.inner, height: Layout.memoryGraph - 8)
            graph(model.memoryHistory, [app, wired, compressed].compactMap(\.color), graphFrame)
            items.add("graph", .graph, graphFrame) {
                graphSummary("Memory", "app, wired and compressed", model.memoryHistory)
            }
            y += Layout.memoryGraph

            // Rows read in the graph's stack order, top to bottom. Available includes file cache
            // the system gives back on demand, so it isn't "free".
            let available = max(Double(memory.total) - usedGib * Double(1 << 30), 0)
            legendGrid([
                compressed, wired, app,
                Legend(label: "Available", value: byteText(UInt64(available)), color: nil),
            ], shares: Layout.memoryLegendShares, y: y - Layout.legendLift)
            y += Layout.memoryLegendRows * Layout.line + Layout.sectionBreak - Layout.legendLift
            separator(y - Layout.sectionBreak / 2)
            return y + Layout.tableHeader
        }

        // MARK: Shared parts

        /// The headline number, with a smaller suffix on its baseline. Returns the frame it covers.
        private func header(_ valueStyle: TextStyle, _ y: CGFloat, _ value: String, _ suffix: String) -> NSRect {
            let valueEnd = valueStyle.draw(value, x: Layout.pad, y: y)
            let end = style.secondary.draw(suffix, x: valueEnd, y: y + 15)
            return NSRect(x: Layout.pad, y: y, width: end - Layout.pad, height: Layout.header - 4)
        }

        /// `text` in the middle of `area`.
        private func centered(_ text: String, label: String, key: String, in area: NSRect) {
            let size = style.secondary.size(text)
            let frame = NSRect(
                x: area.minX + (area.width - size.width) / 2,
                y: area.minY + (area.height - size.height) / 2,
                width: size.width,
                height: size.height
            )
            style.secondary.draw(text, x: frame.minX, y: frame.minY)
            items.add(key, .text, frame) { label }
        }

        /// The CPU temperature in the user's unit, with a thermometer in place of a "CPU" prefix.
        private func temperatureChip(_ celsius: Double) -> Chip {
            // The Temperature setting, not the measurement system: the two can differ.
            let metric = UnitTemperature(forLocale: .current) != .fahrenheit
            let value = decimals(metric ? celsius : celsius * 9 / 5 + 32, 0)
            let thermometer = symbol(
                "thermometer.medium",
                .init(hierarchicalColor: .secondaryLabelColor),
                font: (Styles.chipSize, .regular)
            )
            return Chip(
                key: "temperature",
                text: "\(value) °\(metric ? "C" : "F")",
                label: "CPU temperature \(value) degrees",
                style: style.chip,
                lead: thermometer.map(Lead.symbol)
            )
        }

        /// Small rounded pills, left to right.
        private func chipRow(_ chips: [Chip], _ y: CGFloat) {
            var x = Layout.pad
            for chip in chips {
                let leadWidth = chip.lead?.width ?? 0
                let width = chip.style.width(chip.text) + 14 + leadWidth
                let frame = NSRect(x: x, y: y, width: width, height: 18)
                fill(frame, .quaternaryLabelColor, radius: 9)
                chip.lead?.draw(x: x + 7, y: y)
                chip.style.draw(chip.text, x: x + 7 + leadWidth, y: y + 2)
                items.add(chip.key, .text, frame) { chip.label ?? chip.text }
                x += width + 6
            }
        }

        /// Where a legend column's values end: its right edge, less the gutter before the next
        /// column.
        private func columnRight(_ shares: [CGFloat], _ column: Int) -> CGFloat {
            let total = shares.reduce(0, +)
            let gutter: CGFloat = column + 1 < shares.count ? 14 : 0
            return Layout.pad + shares[...column].reduce(0, +) / total * Layout.inner - gutter
        }

        /// Entries in columns of the given relative widths, row by row from `y`. Each column starts
        /// at a fixed x, so a value changing width never moves its neighbours, and values end at
        /// their column's right edge (the margin for the last column).
        private func legendGrid(_ entries: [Legend], shares: [CGFloat], y: CGFloat) {
            let total = shares.reduce(0, +)
            for (i, entry) in entries.enumerated() {
                let column = i % shares.count
                let x = Layout.pad + shares[..<column].reduce(0, +) / total * Layout.inner
                let rowY = y + CGFloat(i / shares.count) * Layout.line
                legendItem(entry, x: x, y: rowY, valueRight: columnRight(shares, column))
            }
        }

        /// Draws a swatch, the label and the value at `x`. The value follows the label, or ends at
        /// `valueRight` when that's given.
        private func legendItem(_ entry: Legend, x: CGFloat, y: CGFloat, valueRight: CGFloat? = nil) {
            let swatch = NSRect(x: x, y: y + 4, width: 8, height: 8)
            if let color = entry.color {
                fill(swatch, tint(color), radius: 2)
            } else {
                fill(swatch, .well, radius: 2)
                NSColor.secondaryLabelColor.setStroke()
                NSBezierPath(roundedRect: NSRect(x: x + 0.5, y: y + 4.5, width: 7, height: 7),
                             xRadius: 1.5, yRadius: 1.5).stroke()
            }
            let labelEnd = style.secondary.draw(entry.label, x: x + 13, y: y)
            let end: CGFloat
            if let valueRight {
                style.bodyMono.drawRight(entry.value, right: valueRight, y: y)
                end = valueRight
            } else {
                end = style.bodyMono.draw(entry.value, x: labelEnd + 5, y: y)
            }
            items.add(entry.label, .text, NSRect(x: x, y: y, width: end - x, height: Layout.line)) {
                "\(entry.label) \(entry.value)"
            }
        }

        /// History as stacked areas, newest sample on the right, `colors[0]` at the bottom. Each
        /// sample's layers are shares of the same whole, so the scale is fixed from 0 to 100%.
        private func graph(_ history: [[Double]], _ colors: [NSColor], _ frame: NSRect) {
            let bottom = frame.minY + frame.height
            fill(frame, .well, radius: Layout.radius)
            guard history.count >= 2 else { return }

            let step = frame.width / CGFloat(historyLen - 1)
            let firstX = frame.minX + frame.width - step * CGFloat(history.count - 1)
            func point(_ i: Int, _ share: Double) -> NSPoint {
                // One point shorter, so a 100% sample's 1pt top line stays inside the well.
                NSPoint(x: firstX + step * CGFloat(i), y: bottom - share * (frame.height - 1))
            }
            // Where each layer ends in each sample, stacked on the ones below.
            let tops = history.map { layers in
                var sum = 0.0
                return layers.map { share in
                    sum = min(max(sum + share, 0), 1)
                    return sum
                }
            }

            NSGraphicsContext.saveGraphicsState()
            NSBezierPath(roundedRect: frame, xRadius: Layout.radius, yRadius: Layout.radius).addClip()
            for (layer, color) in colors.enumerated() {
                let edge = NSBezierPath()
                edge.move(to: point(0, tops[0][layer]))
                for i in tops.indices.dropFirst() {
                    edge.line(to: point(i, tops[i][layer]))
                }
                let area = NSBezierPath()
                area.append(edge)
                for i in tops.indices.reversed() {
                    area.line(to: point(i, layer == 0 ? 0 : tops[i][layer - 1]))
                }
                area.close()
                band(area, edge: edge, color)
            }
            NSGraphicsContext.restoreGraphicsState()
        }

        /// "CPU history, last 2 minutes: system and user, now 43%, peak 71%". Each sample's layers
        /// add up to its share of the whole.
        private func graphSummary(_ name: String, _ layers: String, _ history: [[Double]]) -> String {
            func total(_ sample: [Double]) -> Double { min(sample.reduce(0, +), 1) }
            let now = history.last.map(total) ?? 0
            let peak = history.map(total).reduce(0, max)
            return "\(name) history, last 2 minutes: \(layers), now \(percent(now)), peak \(percent(peak))"
        }

        // MARK: Process table

        private func processTable() {
            let headerY = Layout.rowsTop - Layout.tableHeader
            style.label.draw("PROCESS", x: Layout.pad, y: headerY)
            style.label.drawRight(tab == .cpu ? "CPU" : "MEMORY", right: Layout.width - Layout.pad, y: headerY)

            let rows = model.rows(tab)
            guard !rows.isEmpty else {
                let table = CGFloat(topProcesses) * Layout.row
                centered("No process data", label: "No process data", key: "no-processes",
                         in: NSRect(x: 0, y: Layout.rowsTop, width: Layout.width, height: table))
                return
            }

            for (i, row) in rows.enumerated() {
                let y = Layout.rowsTop + CGFloat(i) * Layout.row
                let process = row.process
                let rowFrame = NSRect(x: Layout.pad - 5, y: y, width: Layout.inner + 10, height: Layout.row)
                let state = model.rowState(tab, i)
                items.record {
                    Item(
                        key: Key("row", i),
                        role: .process,
                        frame: rowFrame,
                        label: model.rowLabel(tab, row),
                        quit: row.canQuit ? process.pid : nil,
                        selected: state.selected
                    )
                }

                let slot = NSRect(x: Layout.pad, y: y + 2, width: 16, height: 16)
                let highlighted = state.hovered || state.selected
                if highlighted {
                    let highlight = state.selected
                        ? NSColor.controlAccentColor.withAlphaComponent(Layout.selectionAlpha)
                        : NSColor.quaternaryLabelColor
                    fill(rowFrame, highlight, radius: Layout.radius)
                }
                // A ✕ only where there's something to quit; the rest keep their icon.
                if highlighted && state.canQuit {
                    let cross = state.armed ? armedCross() : .init(hierarchicalColor: .secondaryLabelColor)
                    if let image = symbol("xmark.circle.fill", cross) {
                        drawImage(image, in: slot, fraction: state.armed && state.pressed ? 0.6 : 1)
                    }
                } else {
                    // An app's icon fades when it can't be quit; the symbols that stand in for
                    // other processes carry that themselves, in a lock, and sit smaller than the
                    // slot so they read quieter than an app.
                    let fraction: CGFloat = state.dimmed || (!process.quittable && row.icon != nil) ? 0.4 : 1
                    if let icon = row.icon {
                        drawImage(icon, in: slot, fraction: fraction)
                    } else if let icon = symbol(process.quittable ? "terminal" : "lock",
                                                .init(hierarchicalColor: .secondaryLabelColor)) {
                        drawImage(icon, in: NSRect(x: Layout.pad + 2, y: y + 4, width: 12, height: 12), fraction: fraction)
                    }
                }

                let text = rowText(row, state)
                text.valueStyle.drawRight(text.value, right: Layout.width - Layout.pad, y: y + 2)
                text.nameStyle.draw(text.name, x: Layout.nameX, y: y + 2)
            }
        }

        /// The texts of a process row: the value column and the name, which gives way to it.
        private func rowText(_ row: Row, _ state: RowState) -> (value: String, valueStyle: TextStyle, name: String, nameStyle: TextStyle) {
            let process = row.process
            let option = NSEvent.modifierFlags.contains(.option)
            // The ✕ offers a quit; a selected row keeps its figure, since the footer has the keys.
            let (value, valueStyle): (String, TextStyle) =
                if row.exited {
                    ("Exited", style.secondary)
                } else if state.confirming && (option || !state.armed) {
                    // An armed row says what a plain click would do until ⌥ is held again.
                    ("Confirm", style.armed)
                } else if let quitState = state.quitState, !(state.armed && option) {
                    if state.armed && state.plain == .show {
                        // What a plain click does on a stuck app.
                        ("Show", style.warning)
                    } else {
                        (quitState.text, quitState == .quitting ? style.secondary : style.warning)
                    }
                } else if let reason = process.permission.reason, state.hovered || state.selected {
                    (reason, style.secondary)
                } else if state.armed {
                    (option ? "Force Quit" : "Quit", style.armed)
                } else {
                    (tab == .cpu ? "\(decimals(process.cpu * 100, 1))%" : byteText(process.memory), style.bodyMono)
                }

            // Every row keeps room for a figure, so names don't shift as figures change.
            let figureWidth = style.bodyMono.width(tab == .cpu ? "100.0%" : "888.8 MB")
            let right = Layout.width - Layout.pad
            let nameEnd = min(right - valueStyle.width(value), right - figureWidth) - 8
            let nameStyle = state.dimmed ? style.secondary : style.body
            let name = nameStyle.truncateMiddle(process.name, maxWidth: nameEnd - Layout.nameX)
            return (value, valueStyle, name, nameStyle)
        }
    }

    /// A legend entry. No colour means the swatch is the graph's empty well, outlined.
    struct Legend {
        let label: String
        let value: String
        let color: NSColor?

        /// How wide legendItem draws it when the value follows the label.
        func width(_ style: Styles) -> CGFloat {
            13 + style.secondary.width(label) + 5 + style.bodyMono.width(value)
        }
    }

    struct Chip {
        let key: String
        let text: String
        /// What VoiceOver says, when the text alone isn't enough.
        var label: String?
        let style: TextStyle
        var lead: Lead?
    }

    /// What a chip shows before its text.
    enum Lead {
        case dot(NSColor)
        case symbol(NSImage)

        /// Its width and the gap after it.
        var width: CGFloat {
            switch self {
            case .dot: 10
            case .symbol: 12
            }
        }

        func draw(x: CGFloat, y: CGFloat) {
            switch self {
            case .dot(let color): fill(NSRect(x: x, y: y + 6, width: 6, height: 6), color, radius: 3)
            case .symbol(let image): drawImage(image, in: NSRect(x: x, y: y + 3, width: 8, height: 12), fraction: 1)
            }
        }
    }

    private static let dotSize: CGFloat = 7
    private static let dotGap: CGFloat = 4

    /// The Memory segment's mark when pressure isn't normal: a dot in the pressure chip's colour.
    static func pressureDot(_ pressure: Pressure) -> NSImage? {
        guard let description = pressurePhrase(pressure) else { return nil }
        // The transparent margin on the right is the gap to the segment's label.
        let size = NSSize(width: dotSize + dotGap, height: dotSize)
        let dot = NSImage(size: size, flipped: false) { _ in
            let color: NSColor = pressure == .critical ? .systemRed : .systemOrange
            fill(NSRect(x: 0, y: 0, width: dotSize, height: dotSize), color, radius: dotSize / 2)
            return true
        }
        dot.accessibilityDescription = description
        return dot
    }
}

// MARK: Drawing helpers

/// How graph bands and core bars are drawn: a soft `area` under a crisp 1pt `edge` along its top.
@MainActor private func band(_ area: NSBezierPath, edge: NSBezierPath, _ color: NSColor) {
    tint(color).setFill()
    area.fill()
    color.setStroke()
    edge.lineWidth = 1
    edge.stroke()
}

/// An SF Symbol, at a font's point size and weight if given: the ✕ over a hovered or selected
/// row's icon, the stand-in for processes that aren't apps, and the thermometer.
private func symbol(
    _ name: String,
    _ config: NSImage.SymbolConfiguration,
    font: (size: CGFloat, weight: NSFont.Weight)? = nil
) -> NSImage? {
    let image = NSImage(systemSymbolName: name, accessibilityDescription: nil)
    guard let font else { return image?.withSymbolConfiguration(config) }
    return image?.withSymbolConfiguration(config.applying(.init(pointSize: font.size, weight: font.weight)))
}

/// The armed ✕: a solid red disc with a white cross.
private func armedCross() -> NSImage.SymbolConfiguration {
    .init(paletteColors: [.white, .systemRed])
}

/// Draws `image` as large as fits in `slot` without distorting it, centred.
private func drawImage(_ image: NSImage, in slot: NSRect, fraction: CGFloat) {
    let natural = image.size
    let scale = min(slot.width / natural.width, slot.height / natural.height)
    let size = NSSize(width: natural.width * scale, height: natural.height * scale)
    let frame = NSRect(
        x: slot.minX + (slot.width - size.width) / 2,
        y: slot.minY + (slot.height - size.height) / 2,
        width: size.width,
        height: size.height
    )
    image.draw(in: frame, from: .zero, operation: .sourceOver, fraction: fraction, respectFlipped: true, hints: nil)
}

private func separator(_ y: CGFloat) {
    fill(NSRect(x: StatsView.Layout.pad, y: y, width: StatsView.Layout.inner, height: 1), .separatorColor, radius: 0)
}

private func fill(_ frame: NSRect, _ color: NSColor, radius: CGFloat) {
    color.setFill()
    NSBezierPath(roundedRect: frame, xRadius: radius, yRadius: radius).fill()
}

extension NSColor {
    /// The quinary label color behind graph wells and empty bars. The macOS 26 SDK only accepts
    /// `quinaryLabel`, and the macOS 27 SDK deprecates that spelling in favour of `quinaryLabelColor`.
    /// Drop the branch once CI builds with Xcode 27.
    #if compiler(>=6.4)
    static let well = NSColor.quinaryLabelColor
    #else
    static let well = NSColor.quinaryLabel
    #endif
}

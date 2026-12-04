import AppKit

// VoiceOver's view of the popover. The drawing code reports each item it draws to an Items;
// accessibilityChildren replays a drawing pass into a throwaway bitmap to collect them, and keeps
// one element per item key so VoiceOver's place survives updates.

extension StatsView {
    /// What VoiceOver should make of a drawn item.
    enum ItemRole {
        case text, graph, process

        var role: NSAccessibility.Role {
            switch self {
            case .text: .staticText
            case .graph: .image
            case .process: .group
            }
        }
    }

    /// Names a drawn item across passes: a kind and, for repeated kinds, a position.
    struct Key: Hashable {
        let kind: String
        let index: Int

        init(_ kind: String, _ index: Int = 0) {
            self.kind = kind
            self.index = index
        }
    }

    /// A drawn item for VoiceOver: where it is, in view coordinates, and what it says.
    struct Item {
        let key: Key
        let role: ItemRole
        let frame: NSRect
        let label: String
        /// A process row we may quit, which gets "Quit" and "Force Quit" actions for this pid.
        var quit: pid_t?
        /// The keyboard's row.
        var selected = false
    }

    /// Collects Items while drawing. Disabled, recording costs a branch: labels are built by
    /// closures that only run when recording.
    final class Items {
        private(set) var recorded: [Item]?

        init(recording: Bool) {
            recorded = recording ? [] : nil
        }

        func add(_ kind: String, _ role: ItemRole, _ frame: NSRect, label: () -> String) {
            record { Item(key: Key(kind), role: role, frame: frame, label: label()) }
        }

        func record(_ item: () -> Item) {
            recorded?.append(item())
        }
    }

    /// An accessibility element for the item with the same key in the last pass.
    struct Slot {
        let key: Key
        let role: ItemRole
        /// The pid its custom actions were built for.
        var quit: pid_t?
        let element: NSAccessibilityElement
    }

    /// VoiceOver's custom actions on a row we may quit, and whether each forces.
    private static let quitActions = [(name: "Quit", force: false), (name: "Force Quit", force: true)]

    /// The accessibility children: the tab switch, the drawn items, then the settings menu. An element is
    /// reused for the item with its key, with a new label and frame, so VoiceOver keeps its place.
    func accessibilityElements() -> [Any] {
        let items = drawnItems()
        var previous = Dictionary(elements.map { ($0.key, $0) }, uniquingKeysWith: { $1 })
        elements = items.map { item in
            if var slot = previous.removeValue(forKey: item.key), slot.role == item.role {
                update(&slot, item)
                return slot
            }
            return makeSlot(item)
        }
        return [tabs] + elements.map(\.element) + [settings]
    }

    /// The items the current tab draws, from a drawing pass into a bitmap that's thrown away.
    private func drawnItems() -> [Item] {
        let items = Items(recording: true)
        if let bitmap = bitmapImageRepForCachingDisplay(in: NSRect(x: 0, y: 0, width: 1, height: 1)),
           let context = NSGraphicsContext(bitmapImageRep: bitmap) {
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = context
            painter(items).draw()
            NSGraphicsContext.restoreGraphicsState()
        }
        return items.recorded ?? []
    }

    private func makeSlot(_ item: Item) -> Slot {
        let element = NSAccessibilityElement()
        element.setAccessibilityParent(self)
        element.setAccessibilityRole(item.role.role)
        var slot = Slot(key: item.key, role: item.role, element: element)
        update(&slot, item)
        return slot
    }

    /// Gives the element the item's label, frame and selection, and its quit actions, named in
    /// its help, for the item's pid if that changed.
    private func update(_ slot: inout Slot, _ item: Item) {
        if slot.quit != item.quit {
            let actions = item.quit.map { pid in
                Self.quitActions.map { quitAction($0.name, pid, force: $0.force) }
            }
            slot.element.setAccessibilityCustomActions(actions ?? [])
            slot.element.setAccessibilityHelp(item.quit.map { _ in
                "Actions: " + Self.quitActions.map(\.name).joined(separator: ", ")
            })
            slot.quit = item.quit
        }
        // The frame is in the view's flipped coordinates, but the parent space has its origin at
        // the bottom left, so the y axis is mirrored.
        var frame = item.frame
        frame.origin.y = Layout.height - frame.minY - frame.height
        slot.element.setAccessibilityFrameInParentSpace(frame)
        slot.element.setAccessibilityLabel(item.label)
        slot.element.setAccessibilitySelected(item.selected)
    }

    /// Routes through quitProcess, so it shares the quit flow, its deny-list and its "Quitting…"
    /// state. The handler holds the view weakly, since the elements it hangs off are the view's own.
    private func quitAction(_ name: String, _ pid: pid_t, force: Bool) -> NSAccessibilityCustomAction {
        NSAccessibilityCustomAction(name: name) { [weak self] in
            self?.quitProcess(pid, force: force) ?? false
        }
    }
}

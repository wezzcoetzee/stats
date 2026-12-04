import AppKit
import ServiceManagement

/// "Open at Login" in the settings menu. It's the app's own login item, the same switch as its row
/// in System Settings → Login Items, so its state is read from macOS each time the menu opens
/// rather than kept here. The item is its own target, so the menu holding it is all it needs.
@MainActor final class LoginMenuItem: NSMenuItem, NSMenuItemValidation {
    init() {
        super.init(title: "Open at Login", action: #selector(toggle), keyEquivalent: "")
        target = self
    }

    required init(coder: NSCoder) {
        fatalError("LoginMenuItem is built in code")
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        state = SMAppService.mainApp.status == .enabled ? .on : .off
        return true
    }

    @objc private func toggle() {
        let service = SMAppService.mainApp
        do {
            switch service.status {
            case .enabled: try service.unregister()
            // Switched off in System Settings, where only the user can switch it back on.
            case .requiresApproval: SMAppService.openSystemSettingsLoginItems()
            default: try service.register()
            }
        } catch {
            NSAlert(error: error).runModal()
        }
    }
}

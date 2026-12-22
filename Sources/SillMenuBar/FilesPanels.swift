import AppKit
import SillHostCore

/// Palmdesk.app's files to a device (docs/files-plan.md §7.5): the Open panel of Send Files to ‹device›… (the status
/// menu), files dropped on the menu bar icon, and the Open panel that answers a device's Get Files from ‹Mac›…. Every
/// panel is shown with `begin`, never `runModal` (the modal-loop rule), so it may start from a Task too. What is
/// chosen goes to the coordinator, whose FileHub keeps the rules (the switch, the pairing, the lock, one at a time).
/// Main actor.
@MainActor
final class FilesPanels {
    private weak var coordinator: StreamCoordinator?
    /// The Open panel up for each device's pick, until it closes or the pick ends.
    private var pickPanels: [StreamCoordinator.FilesPick: NSOpenPanel] = [:]

    init(coordinator: StreamCoordinator) {
        self.coordinator = coordinator
        coordinator.onFilesPick = { [weak self] pick in self?.showPick(pick) }
        coordinator.onFilesPickClosed = { [weak self] pick in self?.closePick(pick) }
    }

    /// Send Files to ‹name›…: the panel, then its files offered to `ids` (every device that takes files when nil).
    func chooseAndSend(to ids: [ObjectIdentifier]?, name: String) {
        let panel = Self.panel(prompt: "Send", message: "Choose files to send to \(name).")
        NSApp.activate(ignoringOtherApps: true)
        panel.begin { [weak self, panel] response in
            guard response == .OK, !panel.urls.isEmpty else { return }
            self?.coordinator?.sendFiles(panel.urls, to: ids)
        }
    }

    /// Files dropped on the menu bar icon: offered to every connected device that takes files.
    func send(_ urls: [URL]) {
        coordinator?.sendFiles(urls)
    }

    /// A device's Get Files: the panel on this Mac (and in the stream while the Desktop streams); its files go to that
    /// device without its asking again, nothing chosen tells it so.
    private func showPick(_ pick: StreamCoordinator.FilesPick) {
        closePick(pick)
        let panel = Self.panel(prompt: "Send", message: "\(pick.deviceName) asked for files. Choose files to send to it.")
        pickPanels[pick] = panel
        NSApp.activate(ignoringOtherApps: true)
        panel.begin { [weak self, panel] response in
            guard let self, self.pickPanels[pick] === panel else { return }
            self.pickPanels[pick] = nil
            self.coordinator?.filesPickAnswered(pick, urls: response == .OK ? panel.urls : nil)
        }
    }

    /// The pick ended without the panel (its time ran out, the device left, the Mac locked): the panel goes.
    private func closePick(_ pick: StreamCoordinator.FilesPick) {
        guard let panel = pickPanels.removeValue(forKey: pick) else { return }
        panel.cancel(nil)
    }

    private static func panel(prompt: String, message: String) -> NSOpenPanel {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = true
        panel.resolvesAliases = true
        panel.prompt = prompt
        panel.message = message
        return panel
    }
}

import AppKit
import SwiftUI
import SillHostCore
import SillViewerKit

/// Palmdesk.app: the Mac host as a menu bar app. The same StreamCoordinator as the CLI, under the
/// AppKit loop the virtual display needs, with a status item for what it is doing, one main window
/// (Devices, This Mac, and Activity for what the CLI would have printed) and Settings for the knobs.
///
/// THE MODAL-LOOP RULE. Never start a nested modal loop from `Task { @MainActor }`, an async
/// continuation or a `DispatchQueue.main` block: NSMenu.popUp, NSAlert.runModal, NSApp.runModal,
/// NSSavePanel.runModal, and NSApp.terminate whenever it can answer .terminateLater. The main
/// queue is serial, so while that loop runs every host hop waits behind it (input, client
/// messages, source switches, the stats line), and a terminate issued from a Task never gets its
/// reply. Both were measured (design workflow, 2026-09-23). Start them only from AppKit
/// target/action, SwiftUI Button actions or a run-loop Timer, and show errors inline, never in an
/// alert.
///
/// App code may call `MainActor.assumeIsolated` in main-queue callbacks, because the app always
/// runs NSApplication and its main queue is the main thread. The host core may not: the CLI's
/// dispatchMain drains the main queue on a worker thread, where that call traps.
@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuItemValidation, NSMenuDelegate {
    let model = AppModel()
    /// Made at first use, once the host has its identity (AppModel.start's first main-actor turn).
    private lazy var viewer: ViewerWindows = {
        let viewer = ViewerWindows(localHostID: model.remote?.identity?.macID,
                                   recognitionKey: model.remote?.identity?.recognitionKey)
        viewer.keepsDockIcon = model.settings.showInDock
        // Devices is the main window's section: the viewer's showDevices() opens it there.
        viewer.presentsDevices = { [weak self] in self?.showMainWindow(section: .devices) }
        viewer.mainWindowOpen = mainWindow?.isShowing ?? false
        viewer.onHostMenusChange = { [weak self] in self?.refreshHostMenu() }
        viewerMade = true
        return viewer
    }()
    private var viewerMade = false
    private var statusItem: StatusItemController?
    private var settingsWindow: SettingsWindowController?
    private var mainWindow: MainWindowController?
    private var pairingWindow: PairDeviceWindowController?
    private var cableNotice: CableNoticeWindowController?
    private var terminating = false
    /// How this launch began, read in applicationWillFinishLaunching while its Apple event is current.
    private var loginLaunch = false

    func applicationWillFinishLaunching(_ notification: Notification) {
        let event = NSAppleEventManager.shared().currentAppleEvent
        loginLaunch = AppPresence.isLoginLaunch(eventID: event?.eventID,
                                                launchedAs: event?.paramDescriptor(forKeyword: keyAEPropData)?.enumCodeValue,
                                                environment: ProcessInfo.processInfo.environment)
        if loginLaunch { print("Launched at login: hosting, no window.") }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        DebugHooks.renderPreviewsIfAsked(model: model)      // exits when asked
        // A menu bar app with no windows open is exactly what automatic termination would end.
        ProcessInfo.processInfo.disableAutomaticTermination("Palmdesk serves devices from the menu bar")
        ProcessInfo.processInfo.disableSuddenTermination()
        // Another Sill of this account is running: after Update Now, the copy that launched this one,
        // which quits once this one has finished launching (docs/one-click-update-plan.md T20). Nothing
        // starts until it has (no status item, no host, no keychain), and this one quits if it hasn't
        // within 30 s. Every later Sill keeps this wait: the version updating to it counts on it.
        if AppUpdater.waitForOtherSill(then: { [weak self] in self?.finishLaunching(followsAnotherSill: true) }) { return }
        finishLaunching(followsAnotherSill: false)
    }

    /// Everything a launch starts, once no other Sill of this account is running.
    private func finishLaunching(followsAnotherSill: Bool) {
        // A full app (Dock icon, ⌘-Tab) unless Settings › General's Show in Dock is off; the bundle's
        // LSUIElement keeps the Dock empty until here, so the copy an update starts never shows a second icon.
        // Not through `viewer`, which must wait for the host's identity.
        if model.settings.showInDock { NSApp.setActivationPolicy(.regular) }
        // Through the viewer once it exists (it counts its own windows); before that, straight to NSApp.
        model.settings.onShowInDockChange = { [weak self] on in
            guard let self else { return }
            // The main window open keeps the icon too, as the viewer's own windows do.
            if viewerMade { viewer.keepsDockIcon = on }
            else { NSApp.setActivationPolicy(on || mainWindow?.isShowing == true ? .regular : .accessory) }
        }
        let item = StatusItemController(model: model)        // "Starting…" until the host is up
        statusItem = item
        model.onPresentation = { [weak item] p in item?.show(p) }
        model.showSettings = { [weak self] tab in self?.showSettings(tab: tab) }
        model.settingsWindowForTests = { [weak self] in self?.settingsWindow }
        model.showDevices = { [weak self] in self?.showMainWindow(section: .devices) }
        model.showSection = { [weak self] section in self?.showMainWindow(section: section) }
        model.connectTargets = { [weak self] in
            guard let self, self.viewerMade else { return [] }
            return self.viewer.knownDevices.map { ConnectTarget(id: $0.id, name: $0.name) }
        }
        model.connectTo = { [weak self] id in self?.viewerNow.connect(id: id) }
        model.showLog = { [weak self] in self?.showLog() }
        // An offer can come from a device's request (its ask at the home door, or kind 21), and the
        // cable notice from a device pairing over the cable, each on a main-actor hop: showing a
        // window there is fine, it runs no modal loop.
        model.showPairing = { [weak self] offer in self?.showPairing(offer) }
        model.bringPairingForward = { [weak self] in
            guard let window = self?.pairingWindow, window.isShowing else { return false }
            window.bringForward()
            return true
        }
        model.closePairingWindow = { [weak self] in
            guard let window = self?.pairingWindow, window.isShowing else { return false }
            window.close()          // windowWillClose cancels the pairing, as Cancel does
            return true
        }
        model.showCableNotice = { [weak self] notice in self?.showCableNotice(notice) }
        // Settings › Devices' "Show the pairing window to screen sharing": a pairing window already
        // made follows a change at once, on screen or not (one made later reads it as it is made).
        model.settings.onPairingWindowSharingChange = { [weak self] in self?.pairingWindow?.applySharing() }
        // Always, not only with the virtual display on: Settings can turn it on at any time, and a
        // kill must then still put the streamed window back.
        HostShutdown.install { [model] in model.coordinator }
        // Launching Sill shows Connect, as Chrome Remote Desktop does; a login launch, an update's new copy and the
        // menu bar app (Show in Dock off) only host. `--show-devices` always does, for UI tests and screenshots.
        // Once the identity is loaded, never before: the window makes the viewer, which leaves this Mac out of its
        // own Nearby list by that identity.
        let showsConnect = AppPresence.launchShowsConnect(showInDock: model.settings.showInDock, loginLaunch: loginLaunch,
                                                          followsAnotherSill: followsAnotherSill, arguments: CommandLine.arguments)
        model.start { [weak self] in
            if showsConnect { self?.showMainWindow(section: .devices) }
        }
        DebugHooks.schedule(model: model, viewer: { [weak self] in self?.viewerNow })
    }

    /// Opening Palmdesk.app again (its Dock icon, Finder, Spotlight, `open`) shows Connect; with Show in
    /// Dock off, Settings: the way back when the menu bar has no room for the status item.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        switch AppPresence.reopen(showInDock: model.settings.showInDock) {
        case .connect: showMainWindow(section: nil)
        case .settings: showSettings(tab: nil)
        }
        return false
    }

    /// Closing the last window never quits: Sill keeps hosting from the menu bar.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    func applicationSupportsSecureRestorableState(_ app: NSApplication) -> Bool { true }

    /// Quit ⌘Q, logout and Screen Recording's "Quit & Reopen" all arrive here from the event loop.
    /// The streamed window goes home and the virtual display goes away before AppKit exits. A
    /// window in a full-screen Space on the virtual display cannot be moved, so it is taken out of
    /// full screen first, waiting up to 2 s on a run-loop timer; a 4 s watchdog exits regardless,
    /// and the atexit restore still runs then. No confirmation. Signals do not come through here:
    /// HostShutdown handles them synchronously, with exit code 128 + the signal.
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        if terminating { return .terminateNow }
        terminating = true
        // Lock this Mac when the last device leaves: nothing locks it from here on, though an update's install step
        // or a full-screen window below makes the quit wait (a quit is this Mac's own user).
        model.coordinator?.quitBegins()
        // An update's install step under way (under a second): the quit waits for it, so it never leaves a
        // half-done step behind (review 3, F5), at most 10 s, on a run-loop Timer.
        if model.updater.installing {
            print("Quit: waiting for the update’s install step to finish.")
            // The new copy is then left in place, unstarted: a quit is no restart (the second security pass's N9).
            model.updater.quitRequested()
            let deadline = Date().addingTimeInterval(10)
            let poll = Timer(timeInterval: 0.1, repeats: true) { [weak self] timer in
                MainActor.assumeIsolated {
                    guard let self, !self.model.updater.installing || Date() >= deadline else { return }
                    timer.invalidate()
                    if self.quit() == .terminateNow { NSApp.reply(toApplicationShouldTerminate: true) }
                }
            }
            RunLoop.main.add(poll, forMode: .common)
            return .terminateLater
        }
        return quit()
    }

    /// The quit itself, once no install step runs: the update's word to its watcher (a quit asked for is no
    /// failure of the new version), then the streamed window home and the virtual display gone.
    private func quit() -> NSApplication.TerminateReply {
        model.updater.willQuit()
        let coordinator = model.coordinator
        guard let c = coordinator, c.stagedWindowIsFullScreen else {
            HostShutdown.releaseForQuit(coordinator: coordinator)
            return .terminateNow
        }
        print("Quit: taking the streamed window out of full screen first.")
        c.beginLeavingFullScreenForQuit()
        let deadline = Date().addingTimeInterval(2)
        let poll = Timer(timeInterval: 0.1, repeats: true) { timer in
            MainActor.assumeIsolated {
                guard c.stagedWindowSettled || Date() >= deadline else { return }
                timer.invalidate()
                HostShutdown.releaseForQuit(coordinator: c)
                NSApp.reply(toApplicationShouldTerminate: true)
            }
        }
        RunLoop.main.add(poll, forMode: .common)
        DispatchQueue.global().asyncAfter(deadline: .now() + 4) {
            print("Quit timed out; exiting anyway.")
            exit(0)
        }
        return .terminateLater
    }

    /// The viewer, made now if it wasn't (it asks the keychain for its identity: never before the host has one).
    private var viewerNow: ViewerWindows { viewer }

    // MARK: Main menu actions (MainMenu)

    @objc func showMainWindow(_ sender: Any?) { showMainWindow(section: nil) }
    @objc func showSection(_ sender: NSMenuItem) { showMainWindow(section: MainSection(rawValue: sender.tag)) }
    @objc func showDevicesAsIcons(_ sender: Any?) { viewerNow.devicesState.asList = false }
    @objc func showDevicesAsList(_ sender: Any?) { viewerNow.devicesState.asList = true }
    @objc func toggleInspector(_ sender: Any?) { viewerNow.devicesState.inspector.toggle() }
    @objc func newConnection(_ sender: Any?) {
        showMainWindow(section: .devices)
        viewerNow.newConnection()
    }
    @objc func connectSelected(_ sender: Any?) { viewerNow.connectSelected() }
    @objc func forgetSelected(_ sender: Any?) { viewerNow.forgetSelected() }
    @objc func pairDevice(_ sender: Any?) { model.pairDevice() }
    @objc func checkForUpdates(_ sender: Any?) {
        model.updates.checkNow()
        showSettings(tab: .general)
    }
    @objc func toggleRemoteAccess(_ sender: Any?) { model.settings.config.remoteAccess.toggle() }
    @objc func toggleSendAudio(_ sender: Any?) { model.settings.config.sendAudio.toggle() }
    @objc func toggleDirectWireless(_ sender: Any?) { model.settings.config.directWireless.toggle() }
    @objc func showPrivacySettings(_ sender: Any?) { showSettings(tab: .privacy) }
    @objc func openHelp(_ sender: Any?) {
        if let url = URL(string: "https://github.com/jeremiahAI/palmdesk#readme") { NSWorkspace.shared.open(url) }
    }
    @objc func toggleExactKeys(_ sender: Any?) { viewer.toggleExactKeys() }
    @objc func toggleCaptureKeyboard(_ sender: Any?) { viewer.toggleCaptureKeyboard() }
    @objc func toggleSourcePicker(_ sender: Any?) { viewer.toggleSourcePicker() }
    @objc func disconnectViewer(_ sender: Any?) { viewer.disconnect() }
    @objc func toggleMute(_ sender: Any?) { viewer.toggleMute() }
    @objc func toggleHostSendsAudio(_ sender: Any?) { viewer.toggleHostSendsAudio() }
    @objc func toggleStreamSettings(_ sender: Any?) { viewer.toggleStreamSettings() }
    @objc func toggleShareClipboard(_ sender: Any?) { viewerNow.toggleShareClipboard() }
    @objc func toggleIncludeImages(_ sender: Any?) { viewerNow.toggleIncludeImages() }
    @objc func togglePenPressure(_ sender: Any?) { viewerNow.togglePenPressure() }
    @objc func viewerSendFiles(_ sender: Any?) { viewer.sendFiles() }
    @objc func viewerGetFiles(_ sender: Any?) { viewer.getFiles() }
    @objc func viewerZoomIn(_ sender: Any?) { viewer.zoomIn() }
    @objc func viewerZoomOut(_ sender: Any?) { viewer.zoomOut() }
    @objc func viewerZoomToFit(_ sender: Any?) { viewer.zoomToFit() }
    @objc func selectSource(_ sender: NSMenuItem) { viewer.selectSource(sender.tag) }
    @objc func copyAddress(_ sender: NSMenuItem) {
        guard let address = sender.representedObject as? String else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(address, forType: .string)
    }
    @objc func connectTo(_ sender: NSMenuItem) {
        guard let id = sender.representedObject as? String else { return }
        viewerNow.connect(id: id)
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        // Stream items only with a stream window key; nothing here makes the viewer.
        let stream = viewerMade && viewer.hasActiveStream
        let onDevices = mainWindow?.isShowing == true && mainWindow?.nav.section == .devices
        switch item.action {
        case #selector(toggleExactKeys(_:)): item.state = stream && viewer.exactKeys ? .on : .off; return stream
        case #selector(toggleCaptureKeyboard(_:)): item.state = stream && viewer.capturesKeyboard ? .on : .off; return stream
        case #selector(disconnectViewer(_:)), #selector(viewerZoomIn(_:)), #selector(toggleSourcePicker(_:)): return stream
        case #selector(toggleStreamSettings(_:)): item.state = stream && viewer.streamSettingsShown ? .on : .off; return stream
        case #selector(toggleMute(_:)):
            item.state = stream && viewer.hostSound == .sending && viewer.muted ? .on : .off
            return stream && viewer.hostSound == .sending
        case #selector(toggleHostSendsAudio(_:)):
            item.state = stream && viewer.hostSound == .sending ? .on : .off
            return stream && viewer.hostSound != .none
        // Preferences for every host: they move with or without a stream window.
        case #selector(toggleShareClipboard(_:)): item.state = ViewerWindows.shareClipboard ? .on : .off; return true
        case #selector(toggleIncludeImages(_:)):
            item.state = ViewerWindows.includeImages ? .on : .off; return ViewerWindows.shareClipboard
        case #selector(togglePenPressure(_:)):
            item.state = ViewerWindows.penPressure ? .on : .off
            item.toolTip = viewerMade ? viewer.penFootnote : nil
            return true
        case #selector(viewerZoomOut(_:)), #selector(viewerZoomToFit(_:)): return stream && viewer.zoomed
        case #selector(viewerSendFiles(_:)): return stream && viewer.canSendFiles
        case #selector(viewerGetFiles(_:)): return stream && viewer.canGetFiles
        case #selector(showSection(_:)):
            item.state = mainWindow?.isShowing == true && mainWindow?.nav.section.rawValue == item.tag ? .on : .off
            return true
        case #selector(showDevicesAsIcons(_:)):
            item.state = viewerMade && !viewer.devicesState.asList ? .on : .off; return onDevices
        case #selector(showDevicesAsList(_:)):
            item.state = viewerMade && viewer.devicesState.asList ? .on : .off; return onDevices
        case #selector(toggleInspector(_:)):
            item.title = viewerMade && viewer.devicesState.inspector ? "Hide Inspector" : "Show Inspector"; return onDevices
        case #selector(connectSelected(_:)): return onDevices && viewerMade && viewer.hasSelection
        case #selector(forgetSelected(_:)):
            let name = onDevices && viewerMade ? viewer.forgettableSelection : nil
            item.title = name.map { "Forget “\($0)”…" } ?? "Forget Device…"
            // Only in the main window, and not while a text field types: a stream window gets its own ⌫.
            return name != nil && NSApp.keyWindow != nil && NSApp.keyWindow === mainWindow?.window
                && !(NSApp.keyWindow?.firstResponder is NSText)
        case #selector(pairDevice(_:)): return model.presentation.canPair
        case #selector(toggleRemoteAccess(_:)): item.state = model.settings.config.remoteAccess ? .on : .off; return true
        case #selector(toggleSendAudio(_:)): item.state = model.settings.config.sendAudio ? .on : .off; return true
        case #selector(toggleDirectWireless(_:)): item.state = model.settings.config.directWireless ? .on : .off; return true
        default: return true
        }
    }

    // MARK: NSMenuDelegate: the main menu's dynamic submenus (MainMenu.Dynamic)

    /// The menu bar's host menu, after Stream: the key stream's host app's name, or hidden.
    private func refreshHostMenu() {
        guard let item = NSApp.mainMenu?.items.first(where: { $0.identifier == MainMenu.hostMenusItem }) else { return }
        // A long app name is shortened, as the toolbar's button truncates it, so the bar's other menus keep their place.
        let title = (viewerMade ? viewer.hostMenusTitle : nil).map { $0.count > 24 ? String($0.prefix(23)) + "\u{2026}" : $0 }
        item.isHidden = title == nil
        if let title, item.title != title { item.title = title; item.submenu?.title = title }
    }

    /// No dynamic submenu has a key equivalent: AppKit must not fill them (or ask the host for its menus) at each
    /// keystroke it looks for one.
    func menuHasKeyEquivalent(_ menu: NSMenu, for event: NSEvent, target: AutoreleasingUnsafeMutablePointer<AnyObject?>,
                              action: UnsafeMutablePointer<Selector?>) -> Bool { false }

    func menuNeedsUpdate(_ menu: NSMenu) {
        guard let id = menu.identifier?.rawValue, id.hasPrefix("dev.palmdesk.dynamic."),
              let raw = Int(id.dropFirst("dev.palmdesk.dynamic.".count)), let kind = MainMenu.Dynamic(rawValue: raw) else { return }
        menu.removeAllItems()
        switch kind {
        case .source:
            let sources = viewerMade && viewer.hasActiveStream ? viewer.sources : []
            for (index, title) in sources.enumerated() {
                let item = NSMenuItem(title: title, action: #selector(selectSource(_:)), keyEquivalent: "")
                item.tag = index
                item.target = self
                menu.addItem(item)
            }
            if sources.isEmpty { menu.addItem(Self.placeholder("No Stream")) }
        case .copyAddress:
            let remote = model.coordinator?.status.snapshot.remote ?? RemoteStatus()
            let rows = model.settings.config.remoteAccess ? RemoteAccessPane.addressRows(remote.addresses) : []
            for row in rows {
                let item = NSMenuItem(title: "\(row.label): \(row.primary)", action: #selector(copyAddress(_:)), keyEquivalent: "")
                item.representedObject = row.primary
                item.target = self
                menu.addItem(item)
            }
            if rows.isEmpty { menu.addItem(Self.placeholder(model.settings.config.remoteAccess ? "No Addresses" : "Remote Access Is Off")) }
        case .hostMenus:
            if viewerMade { viewer.fillHostMenus(menu) } else { menu.addItem(Self.placeholder("No Stream")) }
        case .gestures:
            if viewerMade { viewer.fillGestures(menu) } else { menu.addItem(Self.placeholder("No Stream")) }
        case .connectTo:
            let devices = viewerMade ? viewer.knownDevices : []
            for device in devices {
                let item = NSMenuItem(title: device.name, action: #selector(connectTo(_:)), keyEquivalent: "")
                item.representedObject = device.id
                item.target = self
                menu.addItem(item)
            }
            if !devices.isEmpty { menu.addItem(.separator()) }
            let show = NSMenuItem(title: "Show Devices", action: #selector(showSection(_:)), keyEquivalent: "")
            show.tag = MainSection.devices.rawValue
            show.target = self
            menu.addItem(show)
        }
    }

    private static func placeholder(_ title: String) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
        item.isEnabled = false
        return item
    }

    // MARK: Windows

    /// Settings… (⌘,) from the main menu, which only exists for key equivalents (MainMenu).
    @objc func showSettings(_ sender: Any?) {
        showSettings(tab: nil)
    }

    func showSettings(tab: SettingsTab?) {
        let controller = settingsWindow ?? SettingsWindowController(model: model)
        settingsWindow = controller
        controller.show(tab: tab)
    }

    func showLog() { showMainWindow(section: .activity) }

    /// The one main window: made once, on `section` (nil: the one it was on). Devices makes the viewer, and with it
    /// its identity, only once it shows (MainWindowController).
    func showMainWindow(section: MainSection?) {
        let controller = mainWindow ?? makeMainWindow()
        controller.show(section)
    }

    private func makeMainWindow() -> MainWindowController {
        let controller = MainWindowController(model: model) { [weak self] in
            guard let self else { return AnyView(EmptyView()) }
            let model = self.model
            return self.viewerNow.devicesView(below: AnyView(LivePairedDevices(model: model)))
        }
        controller.onVisibilityChange = { [weak self] showing in
            guard let self else { return }
            if self.viewerMade { self.viewer.mainWindowOpen = showing }
            // Closed by the user while a permission is still missing: later launches (a login item) stop opening
            // it and only mark the status item.
            if !showing {
                self.model.permissions.refresh()
                if !self.model.permissions.allGranted { self.model.settings.permissionsOnboardingDismissed = true }
            }
            // With no viewer, the Dock icon follows the main window by itself (Show in Dock off: an accessory app).
            if !self.viewerMade, !self.model.settings.showInDock {
                NSApp.setActivationPolicy(showing ? .regular : .accessory)
            }
        }
        mainWindow = controller
        return controller
    }

    /// The one pairing window: made once, shown with each offer (the same code while it is open).
    func showPairing(_ offer: RemoteAccess.PairingOffer) {
        let controller = pairingWindow ?? PairDeviceWindowController(model: model)
        pairingWindow = controller
        controller.show(offer)
    }

    /// The one cable notice window, beside the pairing window: made once, shown for each pairing.
    func showCableNotice(_ notice: CableNotice) {
        let controller = cableNotice ?? CableNoticeWindowController(model: model)
        cableNotice = controller
        controller.show(notice)
    }
}

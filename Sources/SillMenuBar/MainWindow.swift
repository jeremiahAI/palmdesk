import AppKit
import SwiftUI
import SillHostCore
import SillViewerKit

/// The main window's sections, in the sidebar's order (View › ⌘1–3).
enum MainSection: Int, CaseIterable, Identifiable {
    case devices = 1, thisMac, activity

    var id: Int { rawValue }
    var title: String {
        switch self {
        case .devices: "Devices"
        case .thisMac: "This Mac"
        case .activity: "Activity"
        }
    }
    var symbol: String {
        switch self {
        case .devices: "ipad.and.iphone"
        case .thisMac: "desktopcomputer"
        case .activity: "list.bullet.rectangle"
        }
    }
    /// Each section's colour: its sidebar tile and its header's.
    var tint: Color {
        switch self {
        case .devices: .blue
        case .thisMac: .indigo
        case .activity: .orange
        }
    }
    var key: String { String(rawValue) }

    /// The section remembered from the last time, or named for one run (`-SillMainSection thisMac`, for screenshots).
    static var saved: MainSection {
        let raw = UserDefaults.standard.string(forKey: "SillMainSection") ?? ""
        return allCases.first { "\($0)" == raw } ?? .devices
    }
}

/// Which section shows: the sidebar and the menus set it, the content follows.
@MainActor @Observable
final class MainNav {
    var section: MainSection = .saved {
        didSet { UserDefaults.standard.set("\(section)", forKey: "SillMainSection") }
    }
}

/// Sill's one window (the one-window design, 2026-12-13): a sidebar of Devices, This Mac and Activity over an
/// NSSplitViewController, its footer the hosting status; each section a SwiftUI pane. It replaces the Connect and Log
/// windows; Settings keeps the preferences. Made once and hidden on close, like Settings. The Devices pane (and with it
/// the viewer's identity, which a fresh build's keychain asks about) is made only when Devices first shows.
@MainActor
final class MainWindowController: NSWindowController, NSWindowDelegate, NSToolbarDelegate {
    private let model: AppModel
    let nav = MainNav()
    private let split = NSSplitViewController()
    /// Told when the window comes and goes (the Dock icon follows it, as with viewer windows).
    var onVisibilityChange: ((Bool) -> Void)?

    init(model: AppModel, devices: @escaping @MainActor () -> AnyView) {
        self.model = model
        let sidebar = NSHostingController(rootView: SidebarView(nav: nav, model: model))
        let content = NSHostingController(rootView: MainContent(nav: nav, model: model, devices: devices))
        content.sizingOptions = []
        sidebar.sizingOptions = []
        let sidebarItem = NSSplitViewItem(sidebarWithViewController: sidebar)
        sidebarItem.minimumThickness = 190
        sidebarItem.maximumThickness = 280
        sidebarItem.canCollapse = true
        let contentItem = NSSplitViewItem(viewController: content)
        contentItem.minimumThickness = 520
        split.addSplitViewItem(sidebarItem)
        split.addSplitViewItem(contentItem)
        split.splitView.autosaveName = "SillMainSplit"

        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 980, height: 640),
                              styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                              backing: .buffered, defer: true)
        window.contentViewController = split
        window.title = "Palmstation"
        window.titleVisibility = .hidden
        window.isReleasedWhenClosed = false
        window.minSize = NSSize(width: 760, height: 480)
        window.collectionBehavior.insert(.moveToActiveSpace)
        window.setContentSize(NSSize(width: 980, height: 640))
        super.init(window: window)
        let toolbar = NSToolbar(identifier: "SillMain")
        toolbar.delegate = self
        toolbar.displayMode = .iconOnly
        window.toolbar = toolbar
        window.toolbarStyle = .unified
        window.delegate = self
        // Centred the first time; after that where the user left it.
        if !window.setFrameUsingName("SillMainWindow") { window.center() }
        window.setFrameAutosaveName("SillMainWindow")
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not from a nib") }

    func show(_ section: MainSection? = nil) {
        if let section { nav.section = section }
        guard let window else { return }
        WindowPlacement.bringForward(window)
        onVisibilityChange?(true)
    }

    var isShowing: Bool { window?.isVisible == true }

    func windowWillClose(_ notification: Notification) { onVisibilityChange?(false) }

    // MARK: NSToolbarDelegate: the sidebar's toggle, over the sidebar

    func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        [.toggleSidebar, .sidebarTrackingSeparator]
    }
    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        [.toggleSidebar, .sidebarTrackingSeparator]
    }
    func toolbar(_ toolbar: NSToolbar, itemForItemIdentifier id: NSToolbarItem.Identifier, willBeInsertedIntoToolbar flag: Bool) -> NSToolbarItem? {
        NSToolbarItem(itemIdentifier: id)
    }
}

// MARK: Sidebar

private struct SidebarView: View {
    @Bindable var nav: MainNav
    let model: AppModel

    var body: some View {
        VStack(spacing: 0) {
            List(selection: Binding(get: { nav.section }, set: { if let s = $0 { nav.section = s } })) {
                ForEach(MainSection.allCases) { section in
                    Label {
                        Text(section.title)
                    } icon: {
                        TintedSymbol(section.symbol, tint: section.tint, size: 22)
                    }
                    .padding(.vertical, 2)
                    .tag(section)
                }
            }
            .listStyle(.sidebar)
            HostingPill(presentation: model.presentation) { nav.section = .thisMac }
                .padding(10)
        }
    }
}

/// The sidebar's footer: the hosting status as a dot and a few words; a click shows This Mac.
struct HostingPill: View {
    let presentation: StatusPresentation
    let open: () -> Void
    @State private var hovered = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    private var color: Color { HostingLook.color(presentation.glyph) }

    var body: some View {
        Button(action: open) {
            HStack(spacing: 8) {
                LiveDot(color: color, live: presentation.glyph != .attention && !reduceMotion)
                Text(HostingLook.short(presentation)).font(.callout).lineLimit(1).truncationMode(.tail)
                Spacer(minLength: 4)
                Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(.tertiary)
            }
            .padding(.horizontal, 10).frame(height: 32)
            .background(color.opacity(hovered ? 0.24 : 0.14), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
            .overlay { RoundedRectangle(cornerRadius: 9, style: .continuous).strokeBorder(color.opacity(0.25), lineWidth: 0.5) }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .animation(.easeOut(duration: 0.15), value: hovered)
        .help(presentation.header)
        .accessibilityLabel("Hosting: \(presentation.header)")
        .animation(reduceMotion ? nil : .easeOut(duration: 0.2), value: presentation.glyph)
    }
}

/// The hosting dot: a soft ring breathes out of it while this Mac is live, so the status reads as current;
/// still when Reduce Motion is on or something needs attention.
struct LiveDot: View {
    let color: Color
    let live: Bool
    @State private var out = false

    var body: some View {
        Circle().fill(color).frame(width: 8, height: 8)
            .background {
                if live {
                    Circle().stroke(color, lineWidth: 1.5)
                        .scaleEffect(out ? 2.4 : 1).opacity(out ? 0 : 0.6)
                        .animation(.easeOut(duration: 1.8).repeatForever(autoreverses: false), value: out)
                        .onAppear { out = true }
                        .onDisappear { out = false }
                }
            }
            .frame(width: 12, height: 12)
    }
}

/// The hosting status's colour and short words, shared by the sidebar's pill and This Mac's hero.
enum HostingLook {
    static func color(_ glyph: StatusGlyph.State) -> Color {
        switch glyph {
        case .idle: .green
        case .connected, .streaming: .accentColor
        case .attention: .orange
        }
    }
    static func symbol(_ glyph: StatusGlyph.State) -> String {
        switch glyph {
        case .idle: "dot.radiowaves.left.and.right"
        case .connected: "link"
        case .streaming: "play.rectangle.fill"
        case .attention: "exclamationmark.triangle.fill"
        }
    }
    /// "Hosting", "Hosting · 1 connected", "Streaming · 2 connected", "Needs attention".
    static func short(_ p: StatusPresentation) -> String {
        let n = p.devices.count
        switch p.glyph {
        case .attention: return p.header
        case .streaming: return "Streaming · \(n) connected"
        case .connected: return "Hosting · \(n) connected"
        case .idle: return p.header.hasPrefix("Starting") ? "Starting…" : "Hosting"
        }
    }
}

// MARK: Content

private struct MainContent: View {
    let nav: MainNav
    let model: AppModel
    let devices: @MainActor () -> AnyView
    /// Made at first use only (see MainWindowController).
    @State private var devicesPane: AnyView?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack {
            switch nav.section {
            case .devices: (devicesPane ?? AnyView(Color.clear)).transition(enter)
            case .thisMac: ThisMacView(model: model, settings: model.settings).transition(enter)
            case .activity:
                VStack(alignment: .leading, spacing: 0) {
                    PaneHeader(section: .activity)
                    Divider()
                    ActivityPane(settings: model.settings)
                }
                .transition(enter)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .animation(reduceMotion ? .easeOut(duration: 0.12) : .easeOut(duration: 0.2), value: nav.section)
        .onChange(of: nav.section, initial: true) { _, section in
            if section == .devices, devicesPane == nil { devicesPane = devices() }
        }
    }
}

extension MainContent {
    /// A section comes in with a short rise and fade; Reduce Motion, a fade only.
    private var enter: AnyTransition {
        reduceMotion ? .opacity : .asymmetric(insertion: .opacity.combined(with: .offset(y: 8)), removal: .opacity)
    }
}

/// Activity: the log, which follows HostLog only while it shows.
private struct ActivityPane: NSViewRepresentable {
    let settings: HostSettings

    func makeNSView(context: Context) -> LogPaneView { LogPaneView(settings: settings) }
    func updateNSView(_ view: LogPaneView, context: Context) {}
    static func dismantleNSView(_ view: LogPaneView, coordinator: ()) { view.stopFollowing() }
}

/// A section's title, as Devices draws its own.
struct PaneHeader<Trailing: View>: View {
    let section: MainSection
    var subtitle: String?
    @ViewBuilder var trailing: Trailing

    var body: some View {
        HStack(alignment: .center, spacing: 10) {
            TintedSymbol(section.symbol, tint: section.tint, size: 28)
            Text(section.title).font(.title2.weight(.semibold))
            if let subtitle { Text(subtitle).foregroundStyle(.secondary) }
            Spacer(minLength: 12)
            trailing
        }
        .padding(.horizontal, 28).padding(.top, 18).padding(.bottom, 16)
    }
}

extension PaneHeader where Trailing == EmptyView {
    init(section: MainSection, subtitle: String? = nil) { self.init(section: section, subtitle: subtitle) { EmptyView() } }
}

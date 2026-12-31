import AppKit
import SwiftUI
import SillClientCore
import StreamProtocol

/// The stream window's source picker, under the toolbar: the Desktop, each open window's picture grouped by app,
/// and the installed apps to open, with a filter. What it shows and how its keys move is `SourcePickerModel`'s.
/// The shown source has the accent ring; the tile the keys are on has the system's focus ring.
struct SourcePicker: View {
    struct Content {
        var hostName: String
        var windows: [WindowInfo]
        var apps: [AppInfo]
        var thumbnails: [UInt32: NSImage]
        var icons: [String: NSImage]
        var active: StreamSource
        var displays: Int?
        var display: Int?
        var locked: LockedMac.Why?
    }
    struct Actions {
        var select: (StreamSource) -> Void = { _ in }
        var launch: (String) -> Void = { _ in }
        var nextDisplay: () -> Void = {}
        var close: () -> Void = {}
    }
    let content: Content
    var actions = Actions()
    /// The panel's width; the grid's columns follow it.
    let width: CGFloat
    /// The most the panel may be tall; past it the sections scroll.
    let maxHeight: CGFloat

    @State var filter = ""
    @State var showAllApps = false
    @State private var focused: SourcePickerModel.Item?
    @State private var hovered: SourcePickerModel.Item?
    @FocusState private var searchFocused: Bool
    @State private var contentHeight: CGFloat = 200
    @State private var scrollsToFocus = true

    static let tileMinimum: CGFloat = 168
    static let spacing: CGFloat = 14
    static let padding: CGFloat = 16

    private var model: SourcePickerModel {
        SourcePickerModel(windows: content.windows, apps: content.apps, active: content.active, filter: filter,
                          showAllApps: showAllApps, locked: content.locked != nil)
    }
    private var columns: Int {
        SourcePickerModel.columns(width: width - 2 * Self.padding, minimum: Self.tileMinimum, spacing: Self.spacing)
    }

    var body: some View {
        let model = self.model
        VStack(alignment: .leading, spacing: 0) {
            if content.locked == nil { search.padding(.top, Self.padding) }
            ScrollViewReader { scroller in
                ScrollView {
                    VStack(alignment: .leading, spacing: 18) {
                        ForEach(model.sections) { section in
                            sectionView(section)
                        }
                        if let locked = content.locked {
                            line(LockedMac.line(mac: content.hostName, why: locked),
                                 symbol: locked == .otherUser ? "person.2.fill" : "lock.fill")
                        } else if !filter.trimmingCharacters(in: .whitespaces).isEmpty && model.items.isEmpty {
                            line("No match for \u{201C}\(filter)\u{201D}", symbol: "magnifyingglass")
                        } else if filter.isEmpty && content.windows.isEmpty {
                            line("No open windows", symbol: "macwindow")
                        }
                        if content.locked == nil && filter.isEmpty && !content.apps.isEmpty {
                            Button(showAllApps ? "Hide Apps" : "All Apps") { showAllApps.toggle() }
                                .buttonStyle(.link).font(.system(size: 12, weight: .medium))
                        }
                    }
                    .padding(Self.padding)
                    .background { GeometryReader { Color.clear.preference(key: ContentHeight.self, value: $0.size.height) } }
                }
                .frame(height: min(contentHeight, max(120, maxHeight - (content.locked == nil ? 46 : 0))))
                .scrollBounceBehavior(.basedOnSize)
                .onPreferenceChange(ContentHeight.self) { contentHeight = $0 }
                .onChange(of: focused) { _, item in
                    guard let item, scrollsToFocus else { scrollsToFocus = true; return }
                    withAnimation(.easeOut(duration: 0.15)) { scroller.scrollTo(item) }
                }
            }
        }
        .frame(width: width)
        .background(ViewerStyle.card, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay { RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(ViewerStyle.stroke, lineWidth: 1) }
        .environment(\.colorScheme, .dark)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Source")
        .onAppear {
            // The shown app's section comes first, so the start tile is in view without a scroll.
            focused = model.start(active: content.active)
            scrollsToFocus = false
            searchFocused = true
        }
        // The filter, All Apps or the host's list can take the focused tile away; Return never picks a hidden one.
        .onChange(of: model.items) { _, items in
            if focused.map({ !items.contains($0) }) ?? true { focused = model.start(active: content.active) }
        }
        .onKeyPress(.escape) { escape(); return .handled }
    }

    // MARK: Pieces

    private var search: some View {
        HStack(spacing: 7) {
            Image(systemName: "magnifyingglass").foregroundStyle(ViewerStyle.muted).accessibilityHidden(true)
            TextField("Filter windows and apps", text: $filter)
                .textFieldStyle(.plain).font(.system(size: 13))
                .focused($searchFocused)
                .onKeyPress(keys: [.upArrow, .downArrow, .leftArrow, .rightArrow, .home, .end, .return, .escape]) { press in
                    key(press.key)
                }
        }
        .padding(.horizontal, 10).frame(height: 30)
        .background(ViewerStyle.quietButton, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
        .overlay { RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(ViewerStyle.stroke, lineWidth: 1) }
        .padding(.horizontal, Self.padding)
    }

    @ViewBuilder private func sectionView(_ section: SourcePickerModel.Section) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            header(section)
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: Self.spacing, alignment: .top), count: columns),
                      alignment: .leading, spacing: Self.spacing) {
                ForEach(section.items, id: \.self) { item in tile(item).id(item) }
            }
        }
    }

    private func header(_ section: SourcePickerModel.Section) -> some View {
        HStack(spacing: 7) {
            switch section.id {
            case SourcePickerModel.desktopID:
                Text("Desktop")
            case SourcePickerModel.appsID:
                Text(section.title)
            default:
                appIcon(section.id, name: section.title, size: 18)
                Text(section.title)
                if section.items.count > 1 {
                    Text("\(section.items.count)").foregroundStyle(ViewerStyle.muted).monospacedDigit()
                }
            }
            Spacer(minLength: 0)
            if section.id == SourcePickerModel.desktopID, let displays = content.displays, displays > 1 {
                Button { actions.nextDisplay() } label: { Label("Next Display", systemImage: "rectangle.2.swap") }
                    .buttonStyle(.borderless).font(.system(size: 12)).foregroundStyle(ViewerStyle.muted)
                    .help("Show the next of \(displays) displays")
            }
        }
        .font(.system(size: 13, weight: .semibold))
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }

    @ViewBuilder private func tile(_ item: SourcePickerModel.Item) -> some View {
        let showing = isShowing(item)
        let isFocused = focused == item
        Button { pick(item) } label: {
            VStack(alignment: .leading, spacing: 6) {
                picture(item)
                    .frame(maxWidth: .infinity)
                    .aspectRatio(isApp(item) || item == .desktop ? 2.4 : 1.6, contentMode: .fit)
                    .background(ViewerStyle.iconBand, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                    .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                    .overlay {
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .strokeBorder(ViewerStyle.accent, lineWidth: 2)
                            .opacity(showing ? 1 : 0)
                            .allowsHitTesting(false)
                    }
                    .overlay(alignment: .bottom) {
                        if showing, case .window = item {
                            Circle().fill(ViewerStyle.accent).frame(width: 5, height: 5)
                                .offset(y: 5).allowsHitTesting(false).accessibilityHidden(true)
                        }
                    }
                    .overlay {
                        RoundedRectangle(cornerRadius: 12, style: .continuous)
                            .strokeBorder(Color(nsColor: .keyboardFocusIndicatorColor), lineWidth: 3).padding(showing ? -6 : -3)
                            .opacity(isFocused ? 1 : 0)
                    }
                HStack(spacing: 5) {
                    if showing {
                        Image(systemName: "checkmark.circle.fill").foregroundStyle(ViewerStyle.accent).accessibilityHidden(true)
                    }
                    Text(title(item)).lineLimit(1).truncationMode(.middle)
                        .foregroundStyle(showing ? ViewerStyle.accent : ViewerStyle.text)
                }
                .font(.system(size: 12, weight: showing ? .semibold : .regular))
                .padding(.horizontal, 2)
            }
            .padding(4)
            .background(hovered == item ? ViewerStyle.quietButton : .clear,
                        in: RoundedRectangle(cornerRadius: 11, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusable(false)
        .onHover { hovered = $0 ? item : (hovered == item ? nil : hovered) }
        .help(title(item))
        .accessibilityLabel(spoken(item))
        .accessibilityAddTraits(showing ? .isSelected : [])
        .animation(.easeOut(duration: 0.2), value: showing)
        .animation(.easeOut(duration: 0.12), value: isFocused)
    }

    @ViewBuilder private func picture(_ item: SourcePickerModel.Item) -> some View {
        switch item {
        case .desktop:
            Image(systemName: "menubar.dock.rectangle").font(.system(size: 26, weight: .light))
                .foregroundStyle(ViewerStyle.muted).frame(maxWidth: .infinity, maxHeight: .infinity)
        case .window(let id):
            ZStack {
                if let image = content.thumbnails[id] {
                    Image(nsImage: image).resizable().interpolation(.high).aspectRatio(contentMode: .fit)
                        .transition(.opacity)
                } else {
                    appIcon(window(id)?.bundleID ?? "", name: window(id)?.appName ?? "", size: 40)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .animation(.easeOut(duration: 0.15), value: content.thumbnails[id] != nil)
        case .app(let bundleID):
            appIcon(bundleID, name: content.apps.first { $0.bundleID == bundleID }?.name ?? "", size: 36)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private func appIcon(_ bundleID: String, name: String, size: CGFloat) -> some View {
        Group {
            if let icon = content.icons[bundleID] {
                Image(nsImage: icon).resizable().interpolation(.high).aspectRatio(contentMode: .fit)
            } else {
                RoundedRectangle(cornerRadius: size * 0.22, style: .continuous).fill(ViewerStyle.card)
                    .overlay { Text(String(name.prefix(2))).font(.system(size: size * 0.38, weight: .semibold)).foregroundStyle(ViewerStyle.muted) }
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }

    private func line(_ text: String, symbol: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: symbol).foregroundStyle(ViewerStyle.muted).accessibilityHidden(true)
            Text(text).foregroundStyle(ViewerStyle.muted).fixedSize(horizontal: false, vertical: true)
        }.font(.system(size: 13))
    }

    // MARK: Words

    private func window(_ id: UInt32) -> WindowInfo? { content.windows.first { $0.id == id } }
    private func isApp(_ item: SourcePickerModel.Item) -> Bool { if case .app = item { return true }; return false }
    private func isShowing(_ item: SourcePickerModel.Item) -> Bool {
        switch (item, content.active) {
        case (.desktop, .desktop): return true
        case (.window(let a), .window(let b)): return a == b
        default: return false
        }
    }
    private func title(_ item: SourcePickerModel.Item) -> String {
        switch item {
        case .desktop:
            if let displays = content.displays, displays > 1, let display = content.display { return "Display \(display) of \(displays)" }
            return "Desktop"
        case .window(let id):
            guard let window = window(id) else { return "" }
            return window.title.isEmpty ? "Untitled" : window.title
        case .app(let bundleID): return content.apps.first { $0.bundleID == bundleID }?.name ?? bundleID
        }
    }
    private func spoken(_ item: SourcePickerModel.Item) -> String {
        switch item {
        case .window(let id): return window(id).map { SourcePickerModel.spoken($0, showing: isShowing(item)) } ?? ""
        case .desktop: return title(item) + (isShowing(item) ? ", showing now" : "")
        case .app: return "Open \(title(item))"
        }
    }

    // MARK: Keys and picks

    private func key(_ key: KeyEquivalent) -> KeyPress.Result {
        let model = self.model
        switch key {
        case .upArrow: focused = model.move(focused, .up, columns: columns)
        case .downArrow: focused = model.move(focused, .down, columns: columns)
        // Left and right edit the filter while there is one; otherwise they move.
        case .leftArrow: guard filter.isEmpty else { return .ignored }; focused = model.move(focused, .left, columns: columns)
        case .rightArrow: guard filter.isEmpty else { return .ignored }; focused = model.move(focused, .right, columns: columns)
        case .home: focused = model.move(focused, .first, columns: columns)
        case .end: focused = model.move(focused, .last, columns: columns)
        case .return: if let focused { pick(focused) }
        case .escape: escape()
        default: return .ignored
        }
        return .handled
    }
    private func escape() {
        if filter.isEmpty { actions.close() } else { filter = "" }
    }
    private func pick(_ item: SourcePickerModel.Item) {
        switch item {
        case .desktop: actions.select(.desktop)
        case .window(let id): actions.select(.window(id))
        case .app(let bundleID): actions.launch(bundleID)
        }
        AccessibilityNotification.Announcement("Showing \(title(item))").post()
        actions.close()
    }
}

private struct ContentHeight: PreferenceKey {
    static let defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) { value = max(value, nextValue()) }
}

/// TEST ONLY: the picker's states drawn offscreen with made-up windows (no real screen), for the step's shots
/// (the bare SillMenuBar's -SillRenderPreviews).
public enum SourcePickerPreviews {
    @MainActor public static func write(to dir: URL) {
        func shot(_ hue: Double, _ dark: Bool, wide: Bool = true) -> NSImage {
            let size = NSSize(width: 416, height: wide ? 264 : 300)
            return NSImage(size: size, flipped: true) { rect in
                NSColor(calibratedHue: hue, saturation: 0.35, brightness: dark ? 0.22 : 0.93, alpha: 1).setFill(); rect.fill()
                NSColor(white: dark ? 0.16 : 0.86, alpha: 1).setFill(); NSRect(x: 0, y: 0, width: rect.width, height: 26).fill()
                for (i, c) in [NSColor.systemRed, .systemYellow, .systemGreen].enumerated() {
                    c.setFill(); NSBezierPath(ovalIn: NSRect(x: 10 + i * 16, y: 8, width: 10, height: 10)).fill()
                }
                NSColor(calibratedHue: hue, saturation: 0.6, brightness: dark ? 0.6 : 0.55, alpha: 1).setFill()
                NSBezierPath(roundedRect: NSRect(x: 24, y: 44, width: 180, height: 16), xRadius: 4, yRadius: 4).fill()
                NSColor(white: dark ? 1 : 0, alpha: 0.18).setFill()
                for row in 0..<6 {
                    NSBezierPath(roundedRect: NSRect(x: 24, y: 76 + row * 24, width: [340, 300, 360, 220, 330, 260][row], height: 9),
                                 xRadius: 3, yRadius: 3).fill()
                }
                return true
            }
        }
        func icon(_ path: String) -> NSImage? {
            FileManager.default.fileExists(atPath: path) ? NSWorkspace.shared.icon(forFile: path) : nil
        }
        let windows = [
            WindowInfo(id: 1, title: "Palmstation \u{2014} Pull request: Source picker with thumbnails", appName: "Safari", bundleID: "com.apple.Safari", width: 1400, height: 900),
            WindowInfo(id: 2, title: "Release notes", appName: "Safari", bundleID: "com.apple.Safari", width: 1400, height: 900),
            WindowInfo(id: 3, title: "Weekend plan", appName: "Safari", bundleID: "com.apple.Safari", width: 1400, height: 900),
            WindowInfo(id: 4, title: "Inbox \u{2014} 3 unread", appName: "Mail", bundleID: "com.apple.mail", width: 1200, height: 800),
            WindowInfo(id: 5, title: "Groceries", appName: "Notes", bundleID: "com.apple.Notes", width: 800, height: 600),
            WindowInfo(id: 6, title: "Untitled 2", appName: "TextEdit", bundleID: "com.apple.TextEdit", width: 700, height: 500),
        ]
        var thumbs: [UInt32: NSImage] = [1: shot(0.6, true), 2: shot(0.55, false), 3: shot(0.1, false), 4: shot(0.58, true), 5: shot(0.14, false, wide: false)]
        let icons = ["com.apple.Safari": icon("/Applications/Safari.app"), "com.apple.mail": icon("/System/Applications/Mail.app"),
                     "com.apple.Notes": icon("/System/Applications/Notes.app"), "com.apple.TextEdit": icon("/System/Applications/TextEdit.app"),
                     "com.apple.iCal": icon("/System/Applications/Calendar.app"), "com.apple.Maps": icon("/System/Applications/Maps.app"),
                     "com.apple.Photos": icon("/System/Applications/Photos.app")].compactMapValues { $0 }
        let apps = [AppInfo(name: "Calendar", bundleID: "com.apple.iCal"), AppInfo(name: "Maps", bundleID: "com.apple.Maps"),
                    AppInfo(name: "Photos", bundleID: "com.apple.Photos"), AppInfo(name: "Mail", bundleID: "com.apple.mail")]
        func content(_ w: [WindowInfo] = windows, active: StreamSource = .window(1), displays: Int? = 2, locked: LockedMac.Why? = nil) -> SourcePicker.Content {
            .init(hostName: "Studio", windows: w, apps: apps, thumbnails: thumbs, icons: icons, active: active,
                  displays: displays, display: 1, locked: locked)
        }
        let many = (0..<12).map { WindowInfo(id: 100 + UInt32($0), title: "Tab group \($0 + 1)", appName: "Safari", bundleID: "com.apple.Safari", width: 1400, height: 900) }
        for (i, w) in many.enumerated() { thumbs[w.id] = shot(Double(i) / 12, i % 2 == 0) }
        let shots: [(String, CGFloat, CGFloat, SourcePicker)] = [
            ("picker-wide", 920, 900, SourcePicker(content: content(), width: 920, maxHeight: 900)),
            ("picker-small-window", 652, 330, SourcePicker(content: content(), width: 652, maxHeight: 330)),
            ("picker-many-windows", 760, 560, SourcePicker(content: content(many + windows, active: .window(105)), width: 760, maxHeight: 560)),
            ("picker-filter", 760, 600, SourcePicker(content: content(), width: 760, maxHeight: 600, filter: "pla")),
            ("picker-no-match", 640, 400, SourcePicker(content: content(), width: 640, maxHeight: 400, filter: "zzz")),
            ("picker-all-apps", 760, 900, SourcePicker(content: content(active: .desktop, displays: nil), width: 760, maxHeight: 900, showAllApps: true)),
            ("picker-no-windows", 640, 400, SourcePicker(content: content([], active: .desktop, displays: nil), width: 640, maxHeight: 400)),
            ("picker-locked", 640, 400, SourcePicker(content: content([], active: .desktop, displays: nil, locked: .screenLocked), width: 640, maxHeight: 400)),
        ]
        for (name, width, _, picker) in shots {
            let framed = picker.padding(28).frame(width: width + 56)
                .background(LinearGradient(colors: [Color(white: 0.30), Color(white: 0.16)], startPoint: .top, endPoint: .bottom))
                .tint(ViewerStyle.accent).preferredColorScheme(.dark)
            let hosting = NSHostingView(rootView: framed)
            hosting.appearance = NSAppearance(named: .darkAqua)
            hosting.frame.size = hosting.fittingSize
            let window = NSWindow(contentRect: hosting.frame, styleMask: [.borderless], backing: .buffered, defer: false)
            window.contentView = hosting
            hosting.layoutSubtreeIfNeeded()
            // The grid measures its height on the first pass; lay out again once it has.
            RunLoop.main.run(until: Date().addingTimeInterval(0.2))
            hosting.frame.size = hosting.fittingSize
            window.setContentSize(hosting.frame.size)
            hosting.layoutSubtreeIfNeeded()
            guard let rep = hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds) else { continue }
            hosting.cacheDisplay(in: hosting.bounds, to: rep)
            try? rep.representation(using: .png, properties: [:])?.write(to: dir.appendingPathComponent("\(name).png"))
        }
    }
}

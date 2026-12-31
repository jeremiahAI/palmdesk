import AppKit
import Observation
import QuickLookThumbnailing
import SillHostCore
import StreamProtocol
import SwiftUI

private enum TransferStyle {
    private static func adaptive(_ dark: NSColor, _ light: NSColor) -> Color {
        Color(nsColor: NSColor(name: nil) { appearance in
            appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? dark : light
        })
    }

    private static func rgb(_ hex: UInt32) -> NSColor {
        NSColor(srgbRed: CGFloat((hex >> 16) & 255) / 255,
                green: CGFloat((hex >> 8) & 255) / 255, blue: CGFloat(hex & 255) / 255, alpha: 1)
    }

    static let accent = adaptive(rgb(0xA9F0C8), rgb(0x0B7A52))
    static let onAccent = adaptive(rgb(0x0C3B2B), .white)
}

/// Files on their way between this Mac and a device, as cards under the menu bar at the top right: how far each is,
/// how it ended, and what to do next. The panel never takes the keyboard or activates Palmdesk, and it is one of
/// Palmdesk's own windows, so no stream shows it. It opens and reveals nothing by itself: Show in Finder is a click.
@MainActor
final class TransferCards {
    @MainActor @Observable
    final class Model {
        struct Item: Identifiable, Equatable {
            var activity: FileActivity
            var card: FileActivityCopy.Card
            var thumbnails: [NSImage] = []
            var id: FileActivity.ID { activity.id }
        }
        var items: [Item] = []
        @ObservationIgnored var hovered: FileActivity.ID?
        @ObservationIgnored var close: (FileActivity.ID) -> Void = { _ in }
        @ObservationIgnored var press: (Item) -> Void = { _ in }
        @ObservationIgnored var resized: (CGSize) -> Void = { _ in }
    }

    /// The most cards at once: the oldest finished one makes room.
    private static let limit = 4
    static let thumbnailLimit = 4

    private let model = Model()
    private let cancel: (FileActivity.ID) -> Void
    private let chooseFolder: (@escaping (_ refusal: String?) -> Void) -> Void
    private var panel: NSPanel?
    private var expiry: [FileActivity.ID: Task<Void, Never>] = [:]

    init(cancel: @escaping (FileActivity.ID) -> Void, chooseFolder: @escaping (@escaping (_ refusal: String?) -> Void) -> Void) {
        self.cancel = cancel
        self.chooseFolder = chooseFolder
        model.close = { [weak self] in self?.close($0) }
        model.press = { [weak self] in self?.press($0) }
        model.resized = { [weak self] in self?.fit($0) }
    }

    func show(_ activity: FileActivity) {
        let id = activity.id
        guard let card = FileActivityCopy.card(activity) else { remove(id); return }
        var spoken = true
        if let k = model.items.firstIndex(where: { $0.id == id }) {
            spoken = model.items[k].activity.phase != activity.phase
            withAnimation(spoken ? .spring(duration: 0.35, bounce: 0.1) : .linear(duration: 0.12)) {
                model.items[k].activity = activity
                model.items[k].card = card
            }
        } else {
            if model.items.count >= Self.limit, let old = model.items.last(where: { $0.activity.isOver }) { remove(old.id) }
            present()
            withAnimation(.spring(duration: 0.4, bounce: 0.15)) { model.items.insert(.init(activity: activity, card: card), at: 0) }
        }
        if spoken { announce(card) }
        guard activity.isOver else { return }
        if !activity.previews.isEmpty { loadThumbnails(activity) }
        expire(id, after: card.tone == .good ? 9 : card.tone == .quiet ? 6 : 15)
    }

    // MARK: What a click does

    private func close(_ id: FileActivity.ID) {
        guard let item = model.items.first(where: { $0.id == id }) else { return }
        // One still going stops; its end comes back as the card's last word.
        if item.activity.isOver { remove(id) } else { cancel(id) }
    }

    private func press(_ item: Model.Item) {
        switch item.card.button {
        case .showInFinder:
            let here = item.activity.saved.filter { FileManager.default.fileExists(atPath: $0.path) }
            if here.isEmpty, let folder = item.activity.saved.first?.deletingLastPathComponent() { NSWorkspace.shared.open(folder) }
            else { NSWorkspace.shared.activateFileViewerSelecting(here) }
        case .chooseFolder:
            // The card stays until a folder is taken, and says why one was not.
            expiry.removeValue(forKey: item.id)?.cancel()
            chooseFolder { [weak self] refusal in
                guard let self else { return }
                if let refusal, let k = self.model.items.firstIndex(where: { $0.id == item.id }) { self.model.items[k].card.detail = refusal }
                else { self.remove(item.id) }
            }
            return
        case nil: break
        }
        remove(item.id)
    }

    // MARK: Leaving

    /// Gone after `seconds`, but never from under the pointer.
    private func expire(_ id: FileActivity.ID, after seconds: Double) {
        expiry[id]?.cancel()
        expiry[id] = Task { [weak self] in
            try? await Task.sleep(for: .seconds(seconds))
            while !Task.isCancelled, self?.model.hovered == id { try? await Task.sleep(for: .seconds(2)) }
            guard !Task.isCancelled else { return }
            self?.remove(id)
        }
    }

    private func remove(_ id: FileActivity.ID) {
        expiry.removeValue(forKey: id)?.cancel()
        if model.hovered == id { model.hovered = nil }
        withAnimation(.easeIn(duration: 0.18)) { model.items.removeAll { $0.id == id } }
        guard model.items.isEmpty else { return }
        Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(250))
            guard let self, self.model.items.isEmpty else { return }
            self.panel?.orderOut(nil)
        }
    }

    // MARK: Thumbnails

    private func loadThumbnails(_ activity: FileActivity) {
        let scale = panel?.screen?.backingScaleFactor ?? 2
        Task { [weak self] in
            var images: [NSImage] = []
            for url in activity.previews {
                let request = QLThumbnailGenerator.Request(fileAt: url, size: CGSize(width: 160, height: 110), scale: scale, representationTypes: .thumbnail)
                if let made = try? await QLThumbnailGenerator.shared.generateBestRepresentation(for: request) { images.append(made.nsImage) }
                try? FileManager.default.removeItem(at: url)
            }
            // All or none: a row with holes says less than the title alone.
            guard let self, images.count == min(activity.saved.count, Self.thumbnailLimit),
                  let k = self.model.items.firstIndex(where: { $0.id == activity.id }) else { return }
            withAnimation(.spring(duration: 0.35, bounce: 0.1)) { self.model.items[k].thumbnails = images }
        }
    }

    // MARK: The panel

    private final class CardPanel: NSPanel {
        override var canBecomeKey: Bool { false }
        override var canBecomeMain: Bool { false }
    }

    /// The first click on a card counts, though its panel is never key.
    private final class CardHost: NSHostingView<TransferCardStack> {
        override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    }

    private func present() {
        let p = panel ?? {
            let p = CardPanel(contentRect: NSRect(x: 0, y: 0, width: TransferCardStack.width, height: 120),
                              styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: true)
            p.level = .statusBar
            p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
            p.isOpaque = false
            p.backgroundColor = .clear
            p.hasShadow = false
            p.hidesOnDeactivate = false
            p.isReleasedWhenClosed = false
            p.animationBehavior = .none
            let host = CardHost(rootView: TransferCardStack(model: model))
            host.sizingOptions = []
            p.contentView = host
            panel = p
            return p
        }()
        if !p.isVisible {
            place(p, height: 120)
            p.orderFrontRegardless()
        }
    }

    private func fit(_ size: CGSize) {
        guard let panel, size.height > 0 else { return }
        place(panel, height: size.height.rounded(.up))
    }

    /// Under the menu bar at the right of the screen in use.
    private func place(_ p: NSPanel, height: CGFloat) {
        guard let screen = (p.isVisible ? p.screen : nil) ?? NSScreen.main ?? NSScreen.screens.first else { return }
        let area = screen.visibleFrame
        p.setFrame(NSRect(x: area.maxX - TransferCardStack.width, y: area.maxY - height, width: TransferCardStack.width, height: height), display: true)
    }

    private func announce(_ card: FileActivityCopy.Card) {
        NSAccessibility.post(element: NSApp as Any, notification: .announcementRequested,
                             userInfo: [.announcement: "\(card.title). \(card.detail.replacingOccurrences(of: "\n", with: ". "))", .priority: NSAccessibilityPriorityLevel.medium.rawValue])
    }
}

/// The cards, newest first, with room around them for their shadows.
struct TransferCardStack: View {
    static let width: CGFloat = 392
    let model: TransferCards.Model

    var body: some View {
        VStack(spacing: 10) {
            ForEach(model.items) { item in
                TransferCard(activity: item.activity, card: item.card, thumbnails: item.thumbnails,
                             close: { model.close(item.id) }, press: { model.press(item) })
                    .onHover { inside in
                        if inside { model.hovered = item.id } else if model.hovered == item.id { model.hovered = nil }
                    }
                    .transition(.asymmetric(insertion: .opacity.combined(with: .offset(y: -14)).combined(with: .scale(scale: 0.97, anchor: .top)),
                                            removal: .opacity.combined(with: .scale(scale: 0.97, anchor: .top))))
            }
        }
        .padding(EdgeInsets(top: 10, leading: 20, bottom: 30, trailing: 12))
        .fixedSize(horizontal: false, vertical: true)
        .onGeometryChange(for: CGSize.self) { $0.size } action: { model.resized($0) }
        .frame(width: Self.width)
        .frame(maxHeight: .infinity, alignment: .top)
    }
}

struct TransferCard: View {
    let activity: FileActivity
    let card: FileActivityCopy.Card
    var thumbnails: [NSImage] = []
    var close: () -> Void = {}
    var press: () -> Void = {}
    @Environment(\.colorScheme) private var scheme

    private var dark: Bool { scheme == .dark }

    var body: some View {
        VStack(alignment: .leading, spacing: 11) {
            HStack(spacing: 12) {
                TransferBadge(fraction: activity.fraction, tone: card.tone, outgoing: activity.id.toDevice)
                VStack(alignment: .leading, spacing: 2) {
                    Text(card.title)
                        .font(.system(size: 13, weight: .semibold))
                        .lineLimit(activity.names.count == 1 ? 1 : 2)
                        .truncationMode(.middle)
                        .fixedSize(horizontal: false, vertical: true)
                    let lines = card.detail.split(separator: "\n").map(String.init)
                    ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
                        Text(line)
                            .font(.system(size: 12).monospacedDigit())
                            .foregroundStyle(.secondary)
                            .lineLimit(lines.count == 1 ? 2 : 1)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .accessibilityElement(children: .combine)
                Spacer(minLength: 4)
                Button(action: close) { Image(systemName: "xmark").font(.system(size: 11, weight: .semibold)) }
                    .buttonStyle(CloseStyle())
                    .help(activity.isOver ? "Dismiss" : "Cancel")
                    .accessibilityLabel(activity.isOver ? "Dismiss" : "Cancel")
            }
            if thumbnails.count > 1 { strip }
            if let button = card.button {
                HStack {
                    if thumbnails.count == 1 { tile(thumbnails[0], width: 80) }
                    Spacer()
                    Button(button == .showInFinder ? "Show in Finder" : "Choose Folder…", action: press).buttonStyle(ActionStyle())
                }
            }
        }
        .padding(13)
        .background(dark ? Color(red: 0.165, green: 0.17, blue: 0.19) : Color(red: 0.985, green: 0.985, blue: 0.99),
                    in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(dark ? Color.white.opacity(0.12) : Color.black.opacity(0.06)))
        .shadow(color: .black.opacity(dark ? 0.4 : 0.2), radius: 14, y: 7)
    }

    private var strip: some View {
        HStack(spacing: 6) {
            ForEach(thumbnails.indices, id: \.self) { k in
                tile(thumbnails[k], width: nil).overlay {
                    let more = activity.saved.count - thumbnails.count
                    if k == thumbnails.count - 1, more > 0 {
                        // The last tile stands for itself and the rest.
                        Color.black.opacity(0.5)
                        Text("+\(more + 1)").font(.system(size: 14, weight: .semibold)).foregroundStyle(.white)
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
        }
        .accessibilityHidden(true)
    }

    private func tile(_ image: NSImage, width: CGFloat?) -> some View {
        Color.clear
            .frame(width: width, height: 52)
            .frame(maxWidth: width == nil ? .infinity : nil)
            .overlay { Image(nsImage: image).resizable().scaledToFill() }
            .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
    }

    private struct CloseStyle: ButtonStyle {
        @State private var over = false
        func makeBody(configuration: Configuration) -> some View {
            configuration.label
                .foregroundStyle(.secondary)
                .frame(width: 28, height: 28)
                .background(Color.primary.opacity(configuration.isPressed ? 0.14 : over ? 0.07 : 0), in: Circle())
                .contentShape(Circle())
                .onHover { over = $0 }
        }
    }

    private struct ActionStyle: ButtonStyle {
        func makeBody(configuration: Configuration) -> some View {
            configuration.label
                .font(.system(size: 12.5, weight: .semibold))
                .foregroundStyle(TransferStyle.onAccent)
                .padding(.horizontal, 14)
                .frame(height: 32)
                .background(TransferStyle.accent.opacity(configuration.isPressed ? 0.8 : 1), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                .contentShape(Rectangle())
        }
    }
}

/// The card's mark: a ring that fills as the files go, then a check, a warning or a cross.
struct TransferBadge: View {
    let fraction: Double?
    let tone: FileActivityCopy.Tone
    let outgoing: Bool
    @State private var turn = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack {
            switch tone {
            case .progress:
                Circle().stroke(Color.primary.opacity(0.12), lineWidth: 3).padding(1.5)
                if let fraction {
                    Circle().trim(from: 0, to: max(0.02, fraction)).stroke(TransferStyle.accent, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                        .rotationEffect(.degrees(-90)).padding(1.5)
                } else {
                    Circle().trim(from: 0, to: 0.28).stroke(TransferStyle.accent, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                        .rotationEffect(.degrees(turn ? 270 : -90)).padding(1.5)
                        .animation(reduceMotion ? nil : .linear(duration: 1.1).repeatForever(autoreverses: false), value: turn)
                        .onAppear { turn = true }
                }
                mark(outgoing ? "arrow.up" : "arrow.down", TransferStyle.accent)
            case .good: disc(Color(red: 0.12, green: 0.56, blue: 0.36), "checkmark", .white)
            case .warning: disc(Color(red: 0.72, green: 0.38, blue: 0), "exclamationmark", .white)
            case .quiet: disc(Color.primary.opacity(0.09), "xmark", .primary)
            }
        }
        .frame(width: 38, height: 38)
        .accessibilityHidden(true)
    }

    private func mark(_ name: String, _ color: Color) -> some View {
        Image(systemName: name).font(.system(size: 14, weight: .semibold)).foregroundStyle(color)
    }

    private func disc(_ fill: Color, _ name: String, _ color: Color) -> some View {
        ZStack { Circle().fill(fill); mark(name, color) }.transition(.scale(scale: 0.6).combined(with: .opacity))
    }
}

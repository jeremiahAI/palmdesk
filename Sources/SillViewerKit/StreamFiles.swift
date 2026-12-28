import AppKit
import SwiftUI
import UniformTypeIdentifiers
@_spi(iOSApp) import SillClientCore
import StreamProtocol

/// Files in the stream toolbar, next to the host's sound: Send Files to ‹host›… (this Mac's Open panel) and Get
/// Files from ‹host›… (the host's own Open panel), each disabled with its reason while the host does not offer it.
/// Nothing while the host has no files at all (an older host, a locked one): the phones hide their rows then too.
struct FilesControl: View {
    let hostName: String
    let send: FilePolicy.Offering
    let get: FilePolicy.Offering
    let actions: StreamToolbar.Actions

    var body: some View {
        if send != .hidden || get != .hidden {
            Menu {
                if send != .hidden {
                    Button(DeviceFilesCopy.sendFiles(mac: hostName)) { actions.sendFiles() }.disabled(send != .yes)
                }
                if get != .hidden {
                    Button(DeviceFilesCopy.getFiles(mac: hostName)) { actions.getFiles() }.disabled(get != .yes)
                }
                if let why = reason {
                    Divider()
                    Text(why)
                }
            } label: {
                Image(systemName: "arrow.up.arrow.down.circle")
                    .foregroundStyle(send == .yes || get == .yes ? ViewerStyle.text : ViewerStyle.muted)
                    .frame(width: 28, height: 28).contentShape(Rectangle())
            }
            .menuIndicator(.hidden).fixedSize()
            .help("Files · drop files on the stream to send them to \(hostName)")
            .accessibilityLabel("Files")
        }
    }

    /// Why Send Files is disabled, in the phones' words ("Turn on Share files with devices…"); a transfer under way
    /// says nothing here, the chip does.
    private var reason: String? {
        switch send {
        case .off, .notPaired, .older: return DeviceFilesCopy.footnote(send, mac: hostName, device: "Mac")
        default: return nil
        }
    }
}

/// The transfer of the moment, under the toolbar as the clipboard's note is: what it does, a bar while bytes move,
/// and its buttons (Cancel; Decline and Accept for an offer from the host; Show in Finder once kept in Downloads).
struct FilesChipView: View {
    let chip: ViewerFiles.Chip
    var cancel: () -> Void = {}
    var accept: () -> Void = {}
    var decline: () -> Void = {}
    var show: () -> Void = {}

    var body: some View {
        HStack(spacing: 10) {
            icon.frame(width: 18)
            VStack(alignment: .leading, spacing: 4) {
                Text(chip.title).font(.system(size: 12, weight: .medium)).foregroundStyle(ViewerStyle.text)
                    .lineLimit(2).fixedSize(horizontal: false, vertical: true)
                if let fraction = chip.fraction {
                    HStack(spacing: 8) {
                        ProgressView(value: fraction).progressViewStyle(.linear).tint(ViewerStyle.accent).frame(width: 160)
                        if let detail = chip.detail {
                            Text(detail).font(.system(size: 11).monospacedDigit()).foregroundStyle(ViewerStyle.muted)
                        }
                    }
                } else if let detail = chip.detail {
                    Text(detail).font(.system(size: 11)).foregroundStyle(ViewerStyle.muted)
                }
            }
            if !chip.buttons.isEmpty {
                HStack(spacing: 6) {
                    ForEach(chip.buttons, id: \.self) { button($0) }
                }.controlSize(.small)
            }
        }
        .padding(.horizontal, 14).padding(.vertical, 9)
        .background(ViewerStyle.card, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .environment(\.colorScheme, .dark)
        .frame(maxWidth: 520)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(chip.detail.map { "\(chip.title), \($0)" } ?? chip.title)
    }

    @ViewBuilder private var icon: some View {
        if chip.warns {
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Color.orange)
        } else if chip.done {
            Image(systemName: "checkmark.circle.fill").foregroundStyle(ViewerStyle.text)
        } else if chip.waiting {
            ProgressView().controlSize(.small).tint(ViewerStyle.accent).scaleEffect(0.8)
        } else {
            Image(systemName: "arrow.up.arrow.down.circle").foregroundStyle(ViewerStyle.text)
        }
    }

    @ViewBuilder private func button(_ b: ViewerFiles.Button) -> some View {
        switch b {
        case .cancel: Button(DeviceFilesCopy.cancel, action: cancel).accessibilityLabel(DeviceFilesCopy.cancelSpoken)
        case .decline: Button(DeviceFilesCopy.decline, action: decline)
        case .accept: Button(DeviceFilesCopy.accept, action: accept).buttonStyle(.borderedProminent).foregroundStyle(ViewerStyle.onAccent)
        case .showInFinder: Button("Show in Finder", action: show)
        }
    }
}

/// Over the stream while files are dragged onto it: where they go, or why they can't.
struct FilesDropOverlay: View {
    let hostName: String
    let offering: FilePolicy.Offering

    var body: some View {
        ZStack {
            Color.black.opacity(0.45)
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .strokeBorder(offering == .yes ? ViewerStyle.accent : Color.orange, style: StrokeStyle(lineWidth: 2, dash: [8, 6]))
                .padding(24)
            VStack(spacing: 10) {
                Image(systemName: offering == .yes ? "arrow.down.doc" : "exclamationmark.triangle")
                    .font(.system(size: 34, weight: .light))
                    .foregroundStyle(offering == .yes ? ViewerStyle.accent : Color.orange)
                Text(offering == .yes ? ViewerFiles.dropLine(host: hostName) : "Can\u{2019}t send files to \(hostName) now")
                    .font(.system(size: 17, weight: .semibold))
                if offering != .yes, let why = DeviceFilesCopy.footnote(offering, mac: hostName, device: "Mac"), offering != .busy {
                    Text(why).font(.system(size: 12)).foregroundStyle(ViewerStyle.muted)
                        .multilineTextAlignment(.center).frame(maxWidth: 380)
                } else if offering == .busy {
                    Text("Wait for the transfer under way to finish.").font(.system(size: 12)).foregroundStyle(ViewerStyle.muted)
                }
            }.foregroundStyle(ViewerStyle.text)
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

enum StreamFiles {
    /// Send Files to ‹host›…: this Mac's Open panel, as a sheet on the stream window.
    @MainActor static func pickAndSend(in window: NSWindow?, hostName: String, send: @escaping ([URL]) -> Void) {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        panel.canChooseFiles = true
        panel.prompt = "Send"
        panel.message = "Choose files to send to \(hostName)."
        let done: (NSApplication.ModalResponse) -> Void = { response in
            if response == .OK, !panel.urls.isEmpty { send(panel.urls) }
        }
        if let window { panel.beginSheetModal(for: window, completionHandler: done) } else { done(panel.runModal()) }
    }

    /// Show in Finder: the kept files selected in Downloads.
    @MainActor static func show(_ urls: [URL]) {
        let present = urls.filter { FileManager.default.fileExists(atPath: $0.path) }
        if present.isEmpty { NSWorkspace.shared.open(ViewerFiles.downloads) } else { NSWorkspace.shared.activateFileViewerSelecting(present) }
    }

    /// The file URLs of a drop.
    static func load(_ providers: [NSItemProvider], then: @escaping ([URL]) -> Void) {
        let group = DispatchGroup()
        let lock = NSLock()
        var urls: [(Int, URL)] = []
        for (index, provider) in providers.enumerated() where provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
            group.enter()
            _ = provider.loadObject(ofClass: URL.self) { url, _ in
                if let url, url.isFileURL { lock.lock(); urls.append((index, url)); lock.unlock() }
                group.leave()
            }
        }
        group.notify(queue: .main) { then(urls.sorted { $0.0 < $1.0 }.map(\.1)) }
    }
}

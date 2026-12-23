@_spi(iOSApp) import SillClientCore
import UIKit
import UniformTypeIdentifiers
import StreamProtocol

/// Files dragged onto the picture (iPad, and an iPhone's own drag between apps; docs/files-plan.md §8.4): they go to
/// the Mac as one transfer, as the Files rows' pickers send, saved into the Mac's files folder. Offered only while the
/// session takes files (`StreamClient.filesOffering`); anything else shows the drag as refused. Each item is loaded as
/// its first registered type that is a file's (never a folder), copied into a folder of Palmdesk's own under the
/// outbox inside its provider's handler, since iOS deletes its own copy when the handler returns, and deleted once its
/// transfer ends. No `drop` point is sent: the Mac saves, it never drops into the app under the finger. Main thread.
final class PictureDrop: NSObject, UIDropInteractionDelegate {
    private weak var client: StreamClient?

    init(client: StreamClient) { self.client = client }

    private var takes: Bool { client?.filesOffering == .yes }

    func dropInteraction(_ interaction: UIDropInteraction, canHandle session: UIDropSession) -> Bool {
        session.hasItemsConforming(toTypeIdentifiers: [UTType.item.identifier])
    }

    func dropInteraction(_ interaction: UIDropInteraction, sessionDidUpdate session: UIDropSession) -> UIDropProposal {
        guard takes, session.items.count <= FilePolicy.maxFiles else { return UIDropProposal(operation: .forbidden) }
        return UIDropProposal(operation: .copy)
    }

    func dropInteraction(_ interaction: UIDropInteraction, performDrop session: UIDropSession) {
        guard let client, takes else { return }
        let providers = session.items.map(\.itemProvider)
        let names = providers.map { $0.suggestedName ?? "File" }
        client.showFilesLocally(.preparing, names: names)
        let token = client.filesLocalToken
        Self.load(providers) { [weak client] sources, failed in
            guard let client, client.filesLocalToken == token else {
                for s in sources { DeviceFiles.deleteOwnCopy(s.url) }
                return
            }
            if let first = failed.first {
                for s in sources { DeviceFiles.deleteOwnCopy(s.url) }
                client.showFilesLocally(.stopped(reason: FileReason.cantRead.rawValue, message: nil, byPeer: false,
                                                 name: FileNames.clean(first)), names: names)
                return
            }
            client.sendFiles(sources)
        }
    }

    /// The type an item is loaded as: its first registered one that is a file's data, never a folder. Nil: none.
    static func fileType(_ registered: [String]) -> String? {
        registered.first { id in
            guard let t = UTType(id) else { return false }
            return t.conforms(to: .data) && !t.conforms(to: .directory)
        }
    }

    /// Each item as its file, copied, named by its suggested name (or the file's own) with its type's extension,
    /// unique in its folder. `done` on the main thread with the sources in the drag's order and the names of those
    /// that could not be had.
    static func load(_ providers: [NSItemProvider], done: @escaping ([DeviceFiles.Source], [String]) -> Void) {
        let fm = FileManager.default
        let folder = DeviceFiles.outbox.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try? fm.createDirectory(at: folder, withIntermediateDirectories: true)
        let group = DispatchGroup()
        let lock = NSLock()
        var slots = [DeviceFiles.Source?](repeating: nil, count: providers.count)
        var failed: [String] = []
        var taken = Set<String>()
        for (i, provider) in providers.enumerated() {
            let suggested = provider.suggestedName.flatMap { $0.isEmpty ? nil : $0 }
            guard let type = fileType(provider.registeredTypeIdentifiers) else {
                lock.lock(); failed.append(suggested ?? "File"); lock.unlock()
                continue
            }
            let ext = UTType(type)?.preferredFilenameExtension
            group.enter()
            _ = provider.loadFileRepresentation(forTypeIdentifier: type) { url, _ in
                defer { group.leave() }
                guard let url else { lock.lock(); failed.append(suggested ?? "File"); lock.unlock(); return }
                let base = suggested ?? url.deletingPathExtension().lastPathComponent
                let fileExt = url.pathExtension.isEmpty ? ext : url.pathExtension
                let hasExt = fileExt.map { base.lowercased().hasSuffix(".\($0.lowercased())") } ?? true
                lock.lock()
                let wanted = FileNames.clean(hasExt ? base : "\(base).\(fileExt!)")
                let name = FileNames.unique(wanted) { taken.contains($0.lowercased()) } ?? UUID().uuidString
                taken.insert(name.lowercased())
                lock.unlock()
                let copy = folder.appendingPathComponent(name)
                do {
                    try fm.copyItem(at: url, to: copy)
                } catch {
                    lock.lock(); failed.append(base); lock.unlock()
                    return
                }
                lock.lock(); slots[i] = DeviceFiles.Source(url: copy, name: name, ownCopy: true, type: type); lock.unlock()
            }
        }
        group.notify(queue: .main) {
            let sources = slots.compactMap { $0 }
            if sources.isEmpty { try? fm.removeItem(at: folder) }
            done(sources, failed)
        }
    }
}

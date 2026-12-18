import AppKit
import SillHostCore

/// The main window's Activity section: what the host printed, for an app whose stdout goes nowhere (the Log window
/// until the one-window design, 2026-12-13). The last 5,000 lines from HostLog's ring, then new ones as they come
/// (HostLog wakes it at most every 100 ms, and only while the section shows). Selectable, ⌘F finds, ⌘C copies. The
/// same lines are in ~/Library/Logs/Palmdesk/Palmdesk.log for `tail -F`.
@MainActor
final class LogPaneView: NSView {
    private static let keepLines = 5_000
    private let settings: HostSettings
    private let textView: NSTextView
    private let scrollView: NSScrollView
    private let statsBox: NSButton
    /// The newest line pulled from HostLog so far.
    private var lastSeq: UInt64 = 0
    /// Clear hides every line up to this one (the view only; the ring and the file keep them).
    private var clearedSeq: UInt64 = 0
    private var shownLines = 0
    private let stamp: DateFormatter = {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "HH:mm:ss.SSS"
        return f
    }()
    private let font = NSFont.monospacedSystemFont(ofSize: 11, weight: .regular)

    init(settings: HostSettings) {
        self.settings = settings
        scrollView = NSTextView.scrollableTextView()
        textView = scrollView.documentView as! NSTextView   // scrollableTextView() always makes one
        statsBox = NSButton(checkboxWithTitle: "Show per-second stats", target: nil, action: nil)
        super.init(frame: NSRect(x: 0, y: 0, width: 700, height: 480))

        textView.isEditable = false
        textView.isSelectable = true
        textView.isRichText = false
        textView.font = font
        textView.usesFindBar = true
        textView.isIncrementalSearchingEnabled = true
        textView.textContainerInset = NSSize(width: 14, height: 8)
        textView.drawsBackground = false
        scrollView.drawsBackground = false
        scrollView.hasVerticalScroller = true

        statsBox.target = self
        statsBox.action = #selector(toggleStats(_:))
        statsBox.state = settings.logShowsStats ? .on : .off
        let clear = NSButton(title: "Clear", target: self, action: #selector(clear(_:)))
        let reveal = NSButton(title: "Reveal Log File", target: self, action: #selector(revealFile(_:)))
        reveal.isEnabled = HostLog.shared.fileURL != nil
        let spacer = NSView()
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let bar = NSStackView(views: [statsBox, spacer, clear, reveal])
        bar.orientation = .horizontal
        bar.edgeInsets = NSEdgeInsets(top: 8, left: 16, bottom: 10, right: 16)
        let line = NSBox()
        line.boxType = .separator

        for v in [scrollView, line, bar] as [NSView] {
            v.translatesAutoresizingMaskIntoConstraints = false
            addSubview(v)
        }
        NSLayoutConstraint.activate([
            scrollView.topAnchor.constraint(equalTo: topAnchor),
            scrollView.leadingAnchor.constraint(equalTo: leadingAnchor),
            scrollView.trailingAnchor.constraint(equalTo: trailingAnchor),
            line.topAnchor.constraint(equalTo: scrollView.bottomAnchor),
            line.leadingAnchor.constraint(equalTo: leadingAnchor),
            line.trailingAnchor.constraint(equalTo: trailingAnchor),
            bar.topAnchor.constraint(equalTo: line.bottomAnchor),
            bar.leadingAnchor.constraint(equalTo: leadingAnchor),
            bar.trailingAnchor.constraint(equalTo: trailingAnchor),
            bar.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not from a nib") }

    /// Everything kept so far, then new lines as they come, while the section shows.
    func startFollowing() {
        reload()
        HostLog.shared.onAppend = { [weak self] in
            // HostLog calls this on the main queue, which in the app is the main thread.
            MainActor.assumeIsolated { self?.appendNew() }
        }
        window?.makeFirstResponder(textView)
    }

    /// Nobody reading: HostLog stops waking the main queue.
    func stopFollowing() {
        HostLog.shared.onAppend = nil
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { startFollowing() } else { stopFollowing() }
    }

    // MARK: Lines

    private static func isStats(_ text: String) -> Bool {
        text.hasPrefix("[1s]") || text.hasPrefix("[30s]") || text.hasPrefix("client ")
    }

    private func reload() {
        textView.string = ""
        shownLines = 0
        let lines = HostLog.shared.lines(after: clearedSeq)
        lastSeq = max(lines.last?.seq ?? 0, clearedSeq)
        append(lines, follow: true)
    }

    private func appendNew() {
        let lines = HostLog.shared.lines(after: lastSeq)
        guard let last = lines.last else { return }
        lastSeq = last.seq
        append(lines, follow: false)
    }

    /// Appends in one batch, keeps at most `keepLines`, and scrolls to the end only if the view
    /// was already there (or `follow`), so reading back through the log is never yanked away.
    private func append(_ lines: [HostLog.Line], follow: Bool) {
        let showStats = settings.logShowsStats
        let visible = lines.filter { $0.seq > clearedSeq && (showStats || !Self.isStats($0.text)) }
        guard !visible.isEmpty, let storage = textView.textStorage else { return }
        let atBottom = follow || scrollView.contentView.documentVisibleRect.maxY >= textView.frame.maxY - 4
        let dim: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: NSColor.secondaryLabelColor]
        let body: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: NSColor.labelColor]
        let chunk = NSMutableAttributedString()
        for line in visible {
            chunk.append(NSAttributedString(string: stamp.string(from: line.date) + "  ", attributes: dim))
            chunk.append(NSAttributedString(string: line.text + "\n", attributes: body))
        }
        storage.beginEditing()
        storage.append(chunk)
        shownLines += visible.count
        if shownLines > Self.keepLines {
            // Drop the oldest lines: up to the end of the (shownLines - keepLines)th newline.
            let text = storage.string as NSString
            var cut = 0
            for _ in 0..<(shownLines - Self.keepLines) {
                let newline = text.range(of: "\n", options: [], range: NSRange(location: cut, length: text.length - cut))
                guard newline.location != NSNotFound else { break }
                cut = newline.location + 1
            }
            storage.deleteCharacters(in: NSRange(location: 0, length: cut))
            shownLines = Self.keepLines
        }
        storage.endEditing()
        if atBottom { textView.scrollToEndOfDocument(nil) }
    }

    // MARK: Actions

    @objc private func toggleStats(_ sender: NSButton) {
        settings.logShowsStats = sender.state == .on
        reload()
    }

    @objc private func clear(_ sender: Any?) {
        clearedSeq = lastSeq
        textView.string = ""
        shownLines = 0
    }

    @objc private func revealFile(_ sender: Any?) {
        if let url = HostLog.shared.fileURL { NSWorkspace.shared.activateFileViewerSelecting([url]) }
    }
}

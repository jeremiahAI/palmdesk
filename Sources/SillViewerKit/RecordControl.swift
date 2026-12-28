import AppKit
import SwiftUI
@_spi(iOSApp) import SillClientCore

/// Recording the stream, in the stream toolbar (the phones' Start Recording, RecordingLight and Record Sound; the
/// movies in Movies › Sill Recordings, ViewerRecordings). Idle: a record button whose menu starts it, sets Record
/// Sound and shows the folder. Then the phones' count, 3, 2, 1, in its place, and the light: a red dot with the
/// movie's time and size ("0:42 · 126 MB", "· 4 min left" in orange while space is low), "Starting…" with a dimmed
/// dot before its first picture. Clicking the count cancels, clicking the light stops. Never in the movie.
struct ViewerRecording: Equatable {
    var status = RecordingStatus()
    var row = RecordingPolicy.Row.startDimmed(.notConnected)
    var soundRow = RecordingPolicy.SoundRow.hidden
    var recordSound = true

    init(status: RecordingStatus = RecordingStatus(), row: RecordingPolicy.Row = .startDimmed(.notConnected),
         soundRow: RecordingPolicy.SoundRow = .hidden, recordSound: Bool = true) {
        self.status = status; self.row = row; self.soundRow = soundRow; self.recordSound = recordSound
    }

    init(state: SillClient.State, recordSound: Bool) {
        self.init(status: state.recording, row: state.recordingRow, soundRow: state.recordSoundRow, recordSound: recordSound)
    }

    /// Why Start is dimmed, in the phones' words.
    var dimmedHint: String? {
        if case .startDimmed = row { return RecordingPolicy.Copy.dimmedHint }
        return nil
    }
    /// The light's seconds: nil while "Starting…".
    var seconds: Double? { status.phase == .recording ? status.seconds ?? 0 : nil }
    var lightText: String { RecordingPolicy.Copy.light(seconds: seconds, bytes: status.bytes, minutesLeft: status.minutesLeft) }
    var lightSpoken: String { RecordingPolicy.Copy.lightSpoken(seconds: seconds, bytes: status.bytes, minutesLeft: status.minutesLeft) }
}

struct RecordControl: View {
    let model: ViewerRecording
    let hostName: String
    var start: () -> Void = {}
    var stop: () -> Void = {}
    var setRecordSound: (Bool) -> Void = { _ in }
    var showFolder: () -> Void = {}

    var body: some View {
        switch model.status.phase {
        case .counting(let n):
            Button(action: stop) {
                Text(RecordingPolicy.Copy.count(n))
                    .font(.system(size: 15, weight: .bold, design: .rounded)).monospacedDigit()
                    .foregroundStyle(.red)
                    .frame(width: 28, height: 28).contentShape(Rectangle())
                    .contentTransition(.numericText(countsDown: true))
            }
            .help(RecordingPolicy.Copy.cancel)
            .accessibilityLabel(RecordingPolicy.Copy.countSpoken(n))
            .accessibilityHint(RecordingPolicy.Copy.cancel)
        case .starting, .recording:
            Button(action: stop) {
                HStack(spacing: 6) {
                    Circle()
                        .fill(model.status.phase == .recording ? Color.red : Color.red.opacity(0.45))
                        .frame(width: 10, height: 10)
                    Text(model.lightText)
                        .font(.system(size: 12, weight: .semibold).monospacedDigit())
                        .lineLimit(1).fixedSize()
                }
                .foregroundStyle(model.status.minutesLeft == nil ? Color.white : Color.orange)
                .padding(.horizontal, 10).frame(height: 24)
                .background(.black.opacity(0.55), in: Capsule())
                .contentShape(Capsule())
            }
            .help("\(RecordingPolicy.Copy.stop) · the movie goes to \(ViewerRecordings.place)")
            .accessibilityLabel(model.lightSpoken)
            .accessibilityHint(RecordingPolicy.Copy.stop)
        case .idle, .finishing:
            Menu {
                Button(RecordingPolicy.Copy.start, action: start).disabled(model.row != .start)
                if let hint = model.dimmedHint { Text(hint) }
                if model.soundRow != .hidden {
                    Toggle(RecordingPolicy.Copy.recordSound,
                           isOn: Binding(get: { model.soundRow == .shown && model.recordSound }, set: setRecordSound))
                        .disabled(model.soundRow == .dimmed)
                    if model.soundRow == .dimmed { Text("Turn on Send Audio to record \(hostName)’s sound.") }
                }
                Divider()
                Button("Show Recordings in Finder", action: showFolder)
                Text("Saves what \(hostName) shows as a movie in \(ViewerRecordings.place), without Palmstation’s controls or the pointer. \(hostName) shows that this Mac is recording.")
            } label: {
                Image(systemName: "record.circle")
                    .foregroundStyle(model.row == .start ? ViewerStyle.text : ViewerStyle.muted)
                    .frame(width: 28, height: 28).contentShape(Rectangle())
            }
            .menuIndicator(.hidden).fixedSize()
            .help(model.dimmedHint.map { "Record · \($0)" } ?? "Record the stream")
            .accessibilityLabel("Record")
        }
    }

    /// The folder in Finder, the last recording's movies selected when they are there.
    @MainActor static func show(_ movies: [URL]) {
        let present = movies.filter { FileManager.default.fileExists(atPath: $0.path) }
        if !present.isEmpty { NSWorkspace.shared.activateFileViewerSelecting(present); return }
        let folder = (try? ViewerRecordings.make()) ?? ViewerRecordings.folder
        NSWorkspace.shared.open(folder)
    }
}

/// The note after a recording, under the toolbar as the clipboard's note is, with Show in Finder when it saved a movie.
struct RecordingNoteChip: View {
    let note: RecordingNote
    var show: (() -> Void)? = nil

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: note.warning ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                .foregroundStyle(note.warning ? Color.orange : ViewerStyle.accent)
                .accessibilityHidden(true)
            Text(note.text).foregroundStyle(ViewerStyle.text).fixedSize(horizontal: false, vertical: true)
            if let show {
                Button("Show in Finder", action: show).buttonStyle(.borderless).foregroundStyle(ViewerStyle.accent)
            }
        }
        .font(.system(size: 12, weight: .medium))
        .padding(.horizontal, 14).padding(.vertical, 8)
        .background(.ultraThinMaterial, in: Capsule()).environment(\.colorScheme, .dark)
        .frame(maxWidth: 520)
        .accessibilityElement(children: .combine)
    }
}

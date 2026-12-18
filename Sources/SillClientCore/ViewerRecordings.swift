import Foundation

// Recording the stream in the Mac viewer (batch 7). The recording itself is the phones' (StreamRecorder,
// RecordingPolicy, StreamClient+Recording, docs/recording-plan.md): the same count, keyframe ask, clock, parts, sound
// and `ClientStats.recording`. What only a Mac viewer decides is here: the movies go to Movies › Sill Recordings, as
// QuickTime's do, and the note says so in a Mac's words.

/// Where the Mac viewer keeps its recordings, and its words for them. Pure but for `make` and `availableCapacity`.
public enum ViewerRecordings {
    /// ~/Movies/Sill Recordings, or a test's own folder (`SILL_TEST_RECORDINGS`, a scratch folder: a headless run
    /// never writes into the person's Movies).
    public static var folder: URL {
        if let dir = ProcessInfo.processInfo.environment["SILL_TEST_RECORDINGS"], !dir.isEmpty {
            return URL(fileURLWithPath: dir, isDirectory: true)
        }
        let movies = FileManager.default.urls(for: .moviesDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSHomeDirectory(), isDirectory: true).appendingPathComponent("Movies", isDirectory: true)
        return movies.appendingPathComponent("Palmdesk Recordings", isDirectory: true)
    }

    /// The folder in the note's words.
    public static let place = "Movies › Palmdesk Recordings"

    /// Why a recording that ended without Stop ended, where the phones say "when Sill left the screen".
    public static let sleepWords = "when this Mac went to sleep"

    /// The folder, made when it is not there yet.
    public static func make() throws -> URL {
        let url = folder
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    /// The free space of the folder's volume (its nearest existing parent's before it is made), for important
    /// usage; nil when it cannot be read. DEBUG `-SillRecordingSpace <bytes>` says that many instead.
    public static func availableCapacity() -> Int64? {
        #if DEBUG
        let fake = UserDefaults.standard.double(forKey: "SillRecordingSpace")
        if fake > 0 { return Int64(fake) }
        #endif
        var url = folder
        while !FileManager.default.fileExists(atPath: url.path), url.pathComponents.count > 1 { url.deleteLastPathComponent() }
        let values = try? url.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey])
        return values?.volumeAvailableCapacityForImportantUsage
    }
}

import Foundation
import CoreImage
import ImageIO
import UniformTypeIdentifiers
import QuartzCore
@_spi(iOSApp) import SillClientCore
import SillViewerKit
import StreamProtocol

/// Script format: [{"delay":0.1,"event":{"key":{"hidUsage":6,"down":true,"modifiers":1048576}}}].
/// Delays are seconds since the preceding event; events are exact InputEvent wire JSON.
enum Headless {
    struct Step: Decodable { let delay: Double; let event: InputEvent }
    static func run() {
        let summaryFD = dup(STDOUT_FILENO)
        dup2(STDERR_FILENO, STDOUT_FILENO)
        do { try execute(summaryFD: summaryFD); close(summaryFD) } catch {
            FileHandle.standardError.write(Data("SillViewer test: \(error)\n".utf8)); exit(1)
        }
    }
    private static func execute(summaryFD: Int32) throws {
        let args = Array(CommandLine.arguments.dropFirst(2))
        func value(_ flag: String) -> String? { guard let i = args.firstIndex(of: flag), i+1 < args.count else { return nil }; return args[i+1] }
        guard let host = value("--host") else { throw Failure("--host is required") }
        let target = Int(value("--frames") ?? "60") ?? 0
        let seconds = Double(value("--seconds") ?? "20") ?? 0
        guard target > 0, seconds.isFinite, seconds > 0 else { throw Failure("positive --frames and --seconds required") }
        _ = try AddressParser.parse(host).get()
        let source: StreamSource
        let raw = value("--source") ?? "desktop"
        if raw == "desktop" { source = .desktop }
        else if raw.hasPrefix("window:"), let id = UInt32(raw.dropFirst(7)) { source = .window(id) }
        else { throw Failure("source must be desktop or window:<id>") }
        let script = try value("--script").map { try JSONDecoder().decode([Step].self,from: Data(contentsOf: URL(fileURLWithPath: $0))) } ?? []
        guard script.allSatisfy({ $0.delay.isFinite && $0.delay >= 0 }) else { throw Failure("script delays must be finite and nonnegative") }
        SillClient.keepsLoopbackForTests = true    // a test host is reached at 127.0.0.1, also after pairing
        let client = SillClient()
        let decoder = VideoDecoder(); decoder.headless = true
        let start = CACurrentMediaTime()
        var connected: Double?, first: Double?, lastFrameAt: Double?, frameCount = 0
        var durations: [Double] = [], last: CVPixelBuffer?
        var requested = false, scriptIndex = 0
        var inputFenceStarted = false
        var inputFenceComplete = false
        var measuredRTT: Double?
        var inputFenceFailed = false
        var nextEvent: Double = 0
        var recovery = KeyframeRecovery()
        decoder.onFailure = { recovery.interrupted(now: ProcessInfo.processInfo.systemUptime) }
        decoder.onPictureBack = { recovery.pictureBack(now: ProcessInfo.processInfo.systemUptime,active: true) }
        decoder.onSize = { [weak client] in client?.reportVideoSize($0) }
        decoder.onImage = { image,ms in
            // WaitForAsynchronousFrames joins this callback before the main loop reads these values.
            if first == nil { first = (CACurrentMediaTime()-start)*1000 }
            lastFrameAt = CACurrentMediaTime()
            last = image; frameCount += 1; durations.append(ms)
        }
        client.onParameterSets = { sets in DispatchQueue.main.async { decoder.apply(sets) } }
        client.onFrame = { data,key in DispatchQueue.main.async { decoder.enqueue(data,keyframe: key) } }
        // The Mac viewer's sound and clipboard (ViewerSync): --mute-at / --unmute-at seconds after connecting,
        // --copy TEXT put on this viewer's pasteboard and sent as its window would, --stay for all of --seconds.
        let muteAt = value("--mute-at").flatMap(Double.init), unmuteAt = value("--unmute-at").flatMap(Double.init)
        let copy = value("--copy"), stay = args.contains("--stay")
        let muteStore = SoundMuteStore(defaults: UserDefaults(suiteName: "dev.palmdesk.viewer.headless")!)
        var muted = false, unmuted = false, copied = false, lastNote: String?, lastLink: String?, lastStatus: String?, nextLook = 0.0
        // The Stream Settings popover's picks (StreamSettingsPanel): --set-at SECONDS fps=120,scale=1,bitrate=N,speed=1,vd=0
        // sends one change that many seconds after connecting, as the popover's controls do, and every change of the
        // settings shown or the running stream is printed.
        let setAt = value("--set-at").flatMap(Double.init), setTo = value("--set").map(settingsChange)
        var setSent = false, lastSettings: String?
        // Files (ViewerFiles): --send-file PATH (repeatable) once the host takes files, --get-files to ask the host
        // for its own (its Open panel), --accept-files to take a host's unasked offer. Each chip line is printed;
        // the run waits for each transfer's end. A test sets SILL_TEST_DOWNLOADS so nothing lands in ~/Downloads.
        let sendPaths = args.indices.filter { args[$0] == "--send-file" && $0 + 1 < args.count }.map { URL(fileURLWithPath: args[$0 + 1]) }
        let getFiles = args.contains("--get-files"), acceptFiles = args.contains("--accept-files")
        var sent = sendPaths.isEmpty, asked = !getFiles, lastChip: String?, filesOver = sendPaths.isEmpty && !getFiles
        // Recording (ViewerRecordings): --record-at SECONDS after connecting, Start Recording as the toolbar's menu
        // does; --record-for SECONDS of the light, then Stop. Each phase and the note are printed; the run waits for
        // the movie to be finished. A test sets SILL_TEST_RECORDINGS so nothing lands in ~/Movies.
        let recordAt = value("--record-at").flatMap(Double.init), recordFor = value("--record-for").flatMap(Double.init) ?? 5
        if args.contains("--no-record-sound") { client.recordSound = false }
        var recordStarted = false, recordStopped = false, lightAt: Double?, lastRecording: String?, recordingOver = recordAt == nil
        if let code = value("--code") { client.pair(code: code,address: host) }
        else { try client.connect(address: host) }
        while CACurrentMediaTime()-start < seconds {
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.01))
            let now = CACurrentMediaTime()
            if case .failed(let message) = client.state.pairing { throw Failure(message) }
            if client.state.connected && !requested {
                connected = (now-start)*1000; requested = true
                client.sendViewport(Viewport(width: 1280,height: 720,scale: nil,localCursor: true,fps: 60))
                client.selectSource(source)
                nextEvent = now + (script.first?.delay ?? 0)
            }
            if let connected {
                let since = (now-start) - connected/1000
                if let muteAt, !muted, since >= muteAt { muted = true; client.setMuted(true, host: "headless", store: muteStore) }
                if let unmuteAt, !unmuted, since >= unmuteAt { unmuted = true; client.setMuted(false, host: "headless", store: muteStore) }
                if let copy, !copied, client.state.hostTakesClipboard, since >= 1 {
                    copied = true
                    Platform.Pasteboard.general.setItems([["public.utf8-plain-text": copy]], options: [:])
                    client.clipboardMayHaveChanged()
                }
            }
            if let setAt, let setTo, !setSent, let connected, client.state.settingsShown != nil,
               (now-start) - connected/1000 >= setAt {
                setSent = true; client.changeSettings(setTo); print("settings: sent \(setTo)")
            }
            if let shown = client.state.settingsShown {
                let pending = client.state.settingsPending.map { "\($0)" }.sorted().joined(separator: ",")
                let stream = client.state.hostSettings?.stream.map { "\($0.width)x\($0.height)@\($0.fps) \($0.mbps) Mbps" } ?? "none"
                let line = "settings: shown fps=\(shown.maxFPS) scale=\(shown.captureScale) bitrate=\(shown.bitrate) speed=\(shown.prioritizeSpeed) vd=\(shown.virtualDisplay) pending=[\(pending)] running=\(stream)"
                if line != lastSettings { lastSettings = line; print(line) }
            }
            // As the stream window looks once a second while it is key: a host's copy written here never goes back.
            if let recordAt, let connected, !recordStarted, (now-start) - connected/1000 >= recordAt, client.state.recordingRow == .start {
                recordStarted = true; client.startRecording()
            }
            if recordStarted {
                let r = client.state.recording
                if r.phase == .recording, lightAt == nil { lightAt = now }
                if let lightAt, !recordStopped, now - lightAt >= recordFor { recordStopped = true; client.stopRecording() }
                let line = "recording: \(r.phase) \(r.phase == .recording || r.phase == .starting ? RecordingPolicy.Copy.light(seconds: r.phase == .recording ? r.seconds ?? 0 : nil, bytes: r.bytes, minutesLeft: r.minutesLeft) : "")"
                if line != lastRecording { lastRecording = line; print(String(format: "%.1f s ", now - start) + line) }
                if let note = client.state.recordingNote, r.phase == .idle {
                    if !recordingOver { print("recording note: \(note.text)"); print("recording movies: \(client.state.recordingMovies.map(\.lastPathComponent))") }
                    recordingOver = true
                }
            }
            if stay && copied && now >= nextLook { nextLook = now + 1; client.clipboardMayHaveChanged() }
            if let note = client.state.clipboardNote?.text, note != lastNote { lastNote = note; print("clipboard note: \(note)") }
            // The stream window's link line, away line and lock cover (StreamStatus.swift), as each changes.
            if requested {
                let status = ViewerLinkStatus(host: client.state.hostSettings, hostName: client.state.hostInfo?.name ?? "", lockView: client.state.lockView)
                let line = "link: line=\(status.streamLine ?? "none") away=\(status.away?.text ?? "none") cover=\(client.state.lockShade.map { LockedMac.title(mac: client.state.hostInfo?.name ?? "", shade: $0) } ?? "none") picker=\(client.state.locked.map { "\($0)" } ?? "unlocked")"
                if line != lastLink { lastLink = line; print(String(format: "%.1f s ", now - start) + line) }
            }
            // The connect screen's status line once a session has been up: a goodbye's words show here (Disconnect, Remove).
            if requested, client.state.status != lastStatus { lastStatus = client.state.status; print("status: \(client.state.status) (connected: \(client.state.connected))") }
            if connected != nil {
                if !sent, client.state.sendFiles == .yes { sent = true; client.sendFiles(sendPaths) }
                let sendOver = sendPaths.isEmpty || (client.state.filesChip.map { $0.id.hasPrefix("out-") && $0.buttons.isEmpty } ?? false)
                if sent, !asked, sendOver, client.state.getFiles == .yes {
                    asked = true; client.getFiles()
                }
                if let chip = client.state.filesChip {
                    let line = [chip.title, chip.detail].compactMap { $0 }.joined(separator: " · ")
                    if line != lastChip { lastChip = line; print("files chip: \(line)\(chip.buttons.isEmpty ? "" : " [\(chip.buttons.map { "\($0)" }.joined(separator: ", "))]")") }
                    if acceptFiles, chip.buttons.contains(.accept) { client.acceptFiles() }
                    let last = getFiles ? chip.id.hasPrefix("in-") : chip.id.hasPrefix("out-")
                    if sent, asked, last, chip.buttons.isEmpty || chip.buttons == [.showInFinder] { filesOver = true }
                }
            }
            if requested && scriptIndex < script.count && now >= nextEvent {
                client.sendInput(script[scriptIndex].event); scriptIndex += 1
                if scriptIndex < script.count { nextEvent = now + script[scriptIndex].delay }
            }
            if case .askNow = recovery.consider(now: ProcessInfo.processInfo.systemUptime,active: true,streaming: requested,
                wait: KeyframeRecovery.answerWait(worstRttMs: client.state.stats?.rttMaxMs)) { client.requestKeyframe() }
            if requested && scriptIndex == script.count && !inputFenceStarted {
                inputFenceStarted = true
                let sent = CACurrentMediaTime()
                client.synchronizeInput { ok in
                    inputFenceComplete = ok; inputFenceFailed = !ok
                    if ok { measuredRTT = (CACurrentMediaTime()-sent)*1000 }
                }
            }
            if inputFenceFailed { throw Failure("input receipt fence timed out") }
            if frameCount >= target && scriptIndex == script.count && inputFenceComplete && !stay && filesOver && recordingOver { break }
        }
        defer { client.disconnect() }
        if copy != nil || stay { print("clipboard: viewer pasteboard holds \(Platform.Pasteboard.general.string.map { "\"\($0)\"" } ?? "nothing")") }
        guard let connected, let first, frameCount >= target, scriptIndex == script.count, inputFenceComplete, let last else { throw Failure("timed out: \(frameCount)/\(target) frames, \(scriptIndex)/\(script.count) inputs") }
        if let path = value("--png") {
            let ci = CIImage(cvPixelBuffer: last)
            guard let image = CIContext().createCGImage(ci,from: ci.extent),
                  let output = CGImageDestinationCreateWithURL(URL(fileURLWithPath: path) as CFURL,UTType.png.identifier as CFString,1,nil) else { throw Failure("cannot write PNG") }
            CGImageDestinationAddImage(output,image,nil)
            guard CGImageDestinationFinalize(output) else { throw Failure("PNG write failed") }
        }
        // The device tile's picture: the last keyframe decoded on its own, as a stream window keeps it
        // when its session ends (TilePictures).
        if let path = value("--picture") {
            guard let keyframe = decoder.lastKeyframe, let image = VideoDecoder.picture(of: keyframe),
                  let output = CGImageDestinationCreateWithURL(URL(fileURLWithPath: path) as CFURL,UTType.png.identifier as CFString,1,nil) else { throw Failure("no keyframe decoded for --picture") }
            CGImageDestinationAddImage(output,image,nil)
            guard CGImageDestinationFinalize(output) else { throw Failure("picture write failed") }
        }
        let sorted = durations.sorted()
        func percentile(_ p: Double) -> Double { sorted[min(sorted.count-1,Int(Double(sorted.count-1)*p))] }
        let elapsed = max(0.001,(lastFrameAt ?? start)-start-first/1000)
        let summary = String(format: "connected_ms=%.1f first_frame_ms=%.1f frames=%d fps=%.1f decode_ms_p50=%.2f decode_ms_p95=%.2f rtt_ms=%.2f bytes=%lld",connected,first,frameCount,Double(max(0,frameCount-1))/elapsed,percentile(0.5),percentile(0.95),measuredRTT ?? Double(client.state.stats?.rttMs ?? -1),Int64(client.receivedBytes))
        FileHandle(fileDescriptor: summaryFD,closeOnDealloc: false).write(Data((summary+"\n").utf8))
    }
    /// "fps=120,scale=1,bitrate=25000000,speed=1,vd=0,audio=1" as the change the popover's controls send.
    private static func settingsChange(_ text: String) -> HostSettingsChange {
        var c = HostSettingsChange()
        for pair in text.split(separator: ",") {
            let kv = pair.split(separator: "=", maxSplits: 1).map(String.init)
            guard kv.count == 2 else { continue }
            switch kv[0] {
            case "fps": c.maxFPS = Int(kv[1])
            case "scale": c.captureScale = Double(kv[1])
            case "bitrate": c.bitrate = Int(kv[1])
            case "speed": c.prioritizeSpeed = kv[1] == "1"
            case "vd": c.virtualDisplay = kv[1] == "1"
            case "audio": c.sendAudio = kv[1] == "1"
            default: break
            }
        }
        return c
    }
    struct Failure: Error, CustomStringConvertible { let description: String; init(_ text: String) { description = text } }
}

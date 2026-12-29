import Foundation

/// Palmdesk Microphone's setup on this Mac (docs/microphone-plan.md §3.2, §7, §8): where the Audio Server Plug-in sits
/// inside Sill.app and where macOS loads it from, what state it is in, every word Sill for Mac says about it (the
/// Settings section and its row in Settings › Permissions, AGENT-RULES rule 16), and the scripts that install,
/// update, restart and remove it. Pure: Foundation only, checked with swiftc (Tests/checks/mic-setup).
///
/// How a person installs it (decided 2026-12-15, the plan's open question 3 settled by the brief: "an installer the
/// app runs with the system's own authorization prompt, never anything silent"): Install… runs `installScript`
/// through macOS's own administrator prompt (`do shell script … with administrator privileges`, the system's
/// Authorization Services dialog, which names Sill and asks for an administrator's password every time; Sill never
/// sees the password and keeps no right afterwards). The script copies the plug-in from the running Sill.app into a
/// folder only root can write, checks its signature there (its identifier, and with a team ID Sill's own team), and
/// only then moves it into /Library/Audio/Plug-Ins/HAL and restarts the Mac's sound (coreaudiod, which launchd
/// starts again at once). Remove… runs `removeScript` the same way. The same commands are printed in
/// docs/DEVELOPMENT.md for a person who prefers Terminal; Sill shows them nowhere and never runs anything without
/// the person's click and password.
package enum MicrophoneSetup {
    /// One explicit tap, on sill.mic. A nil result is a write awaiting Core Audio readback.
    /// A device UID survives a server restart. A process-local object ID does not.
    final class InputRoute {
        private var previous: String?
        private var token: UUID?
        private var selected = false
        private enum Pending { case selecting, restoring }
        private var pending: Pending?
        private var retryAt = 0.0
        /// Until when the input saved before a crash waits for macOS to choose ours again (`launched`).
        private var waitUntil: Double?
        /// The input in use when ours was last selected: what a write not finished yet still reads as.
        private var from: String?
        private let read: () -> String?
        private let select: (String, String) -> Bool
        private let save: (String?) -> Void

        init(previous: String?, read: @escaping () -> String?, select: @escaping (String, String) -> Bool,
             save: @escaping (String?) -> Void) {
            self.previous = previous
            self.read = read
            self.select = select
            self.save = save
        }

        private func remember(_ uid: String?) {
            guard previous != uid else { return }
            previous = uid
            save(uid)
        }

        /// Palmdesk opened, at `now`; once, before `update`. Its microphone went when it last quit or crashed, macOS
        /// fell back to another, and it picks ours again as it comes back. An input still saved is given back
        /// then. If ours is not picked within 3 s, whatever is in use stays: the person may have chosen it. A device
        /// that connects again meanwhile keeps the saved one: the input in use is most likely macOS's fallback.
        func launched(at now: Double) {
            guard previous != nil else { return }
            waitUntil = now + 3
            _ = update(nil, at: now)
        }

        func update(_ request: UUID?, at now: Double) -> Bool? {
            var fresh = request != token
            token = request
            if fresh, pending == nil { retryAt = 0 }
            guard request != nil || previous != nil else { return false }
            guard let current = read() else { selected = false; return false }
            let sill = MicrophoneSetup.microphoneUID
            // The next tap can arrive before the last write completes. Never confirm the old
            // value, and never forget what to restore just because a timer fired.
            switch pending {
            case .selecting:
                if current == from {
                    // Acknowledged but still unobserved. Keep the recovery UID for
                    // a late completion. Only a new, explicit tap may retry the write.
                    guard fresh, request != nil else { return nil }
                    // A failed retry cannot cancel the first write. Keep its recovery UID.
                    guard select(current, sill) else { return false }
                    guard read() == sill else { return nil }
                    pending = nil
                    selected = true
                    return true
                }
                selected = current == sill
                fresh = false
            case .restoring:
                if current == sill {
                    // Retry an unobserved restore at the same cadence as a failed
                    // one. Never acknowledge a new tap from this stale readback.
                    if let previous, now >= retryAt {
                        retryAt = now + 2
                        _ = select(sill, previous)
                        if read() == previous { return update(request, at: now) }
                    }
                    return nil
                }
                fresh = request != nil && current == previous
                selected = false
            case nil: break
            }
            pending = nil
            let waiting = previous != nil && now < waitUntil ?? now
            if !waiting {
                waitUntil = nil
                if current != sill { remember(nil) }
            }
            guard request != nil else {
                selected = false
                if let previous, current == sill, now >= retryAt {
                    // A disconnected original device can come back. Never substitute another microphone.
                    retryAt = now + 2
                    if select(sill, previous) {
                        if let actual = read(), actual != sill { remember(nil) }
                        else { pending = .restoring }
                    }
                }
                return false
            }
            if !fresh {
                selected = selected && current == sill
                return selected
            }
            selected = true
            if current == sill { return true }
            if !waiting { remember(current) }
            from = current
            guard select(current, sill) else {
                if !waiting { remember(nil) }
                selected = false
                return false
            }
            waitUntil = nil
            if read() == sill { return true }
            pending = .selecting
            return nil
        }

        /// Quit gets a final restore attempt even during a retry delay. Allow a bounded
        /// quarter second for in-flight changes. Keep the recovery UID until confirmed.
        func finish(at now: Double, wait: () -> Void) {
            retryAt = 0
            _ = update(nil, at: now)
            for _ in 0..<25 {
                guard pending != nil else { return }
                wait()
                _ = update(nil, at: now)
            }
            if pending == .selecting, let previous, read() == previous {
                // Queue the original behind the pending write if the server is still busy.
                _ = select(previous, previous)
            }
        }
    }

    /// The plug-in's bundle inside Sill.app, and where macOS's audio server loads plug-ins from.
    package static let bundledSubpath = "Contents/Library/Audio/Palmdesk Microphone.driver"
    package static let installedPath = "/Library/Audio/Plug-Ins/HAL/Palmdesk Microphone.driver"
    package static let driverName = "Palmdesk Microphone.driver"
    package static let driverBundleID = "dev.palmdesk.microphone"
    /// The two devices' UIDs (SillMicrophone.c): what any app records from, and the hidden one only Sill plays into.
    package static let microphoneUID = "dev.palmdesk.microphone"
    package static let feedUID = "dev.palmdesk.microphone.feed"

    /// Where Palmdesk Microphone stands.
    package enum State: String, Equatable, Sendable, CaseIterable {
        /// This copy of Sill carries no plug-in (the bare SillMenuBar binary of a source build): nothing to install.
        case unavailable
        /// Not in /Library/Audio/Plug-Ins/HAL.
        case missing
        /// There, but its devices are not: the Mac's sound has not restarted since it was installed.
        case notLoaded
        /// Loaded, older than the copy in this Sill.app. It still works (the contract is only the two UIDs and the
        /// format); an update is offered.
        case old
        /// Loaded, this Sill's version or newer.
        case setUp
    }

    /// The state from what was read: the installed bundle's CFBundleVersion (nil: not installed), the one inside
    /// this Sill.app (nil: none inside), and whether the feed device is found by its UID.
    package static func state(installed: Int?, bundled: Int?, feedFound: Bool) -> State {
        guard let installed else { return bundled == nil ? .unavailable : .missing }
        guard feedFound else { return .notLoaded }
        if let bundled, installed < bundled { return .old }
        return .setUp
    }

    /// Whether Sill can play into it now: loaded, whatever its version.
    package static func ready(_ s: State) -> Bool { s == .setUp || s == .old }

    /// Selecting the hidden feed can itself change the engine's configuration. Only a
    /// verified route back to that feed may keep playing without a new recording.
    enum FeedChange { case keep, resume, reset }

    static func feedChange(feed: UInt32?, output: UInt32?, running: Bool) -> FeedChange {
        guard let feed, output == feed else { return .reset }
        return running ? .keep : .resume
    }

    /// Allow the initial device switch and one correction. A broken route must
    /// not spin the engine or exhaust the phone's six recording starts a minute.
    struct Recovery {
        private var resumes: [Double] = []
        private var failures: [Double] = []

        mutating func mayResume(at now: Double) -> Bool {
            resumes.removeAll { $0 + 60 <= now }
            guard resumes.count < 6, resumes.suffix(2).filter({ $0 + 1 > now }).count < 2 else { return false }
            resumes.append(now)
            return true
        }

        mutating func retryDelay(at now: Double) -> Double {
            failures.removeAll { now - $0 >= 60 }
            let delays = [1.0, 4, 15, 60]
            let delay = delays[min(failures.count, delays.count - 1)]
            failures.append(now)
            return delay
        }
    }

    /// A bundle's CFBundleVersion as a build number: the digits of a whole number, nothing else.
    package static func buildNumber(_ value: Any?) -> Int? {
        if let n = value as? Int { return n >= 0 ? n : nil }
        guard let s = value as? String, !s.isEmpty, s.count <= 9, s.allSatisfy({ $0.isASCII && $0.isNumber }) else { return nil }
        return Int(s)
    }

    // MARK: Words

    package enum Copy {
        /// Settings › Streaming's switch (HostConfig.deviceMicrophone, off unless turned on).
        package static let switchTitle = "Use phone and tablet microphones (beta)"
        /// The section's row under the switch, while it is on.
        package static func line(_ s: State) -> String {
            switch s {
            case .unavailable: return "This copy of Palmstation can’t add Palmdesk Microphone"
            case .missing: return "Palmdesk Microphone isn’t installed"
            case .notLoaded: return "Your Mac hasn’t loaded it yet"
            case .old: return "Palmdesk Microphone needs an update"
            case .setUp: return "Palmdesk Microphone is ready"
            }
        }
        /// The lines that stand out: something was working, or should be, and is not.
        package static func warns(_ s: State) -> Bool { s == .old || s == .notLoaded || s == .unavailable }
        /// Under the section: what comes before macOS asks for the password, or how the microphone is used.
        package static func footnote(on: Bool, _ s: State) -> String {
            guard on else { return "Tap Mic on your phone and this Mac will hear you through it." }
            switch s {
            case .missing, .old, .notLoaded: return passwordNote
            case .setUp: return "Tap Mic on your phone and this Mac will switch to it, then switch back when you turn it off. An app set to a particular mic won’t follow: set that app to use the system’s default mic."
            case .unavailable: return "Palmdesk Microphone comes with Palmdesk.app."
            }
        }
        package static let passwordNote = "Your Mac will ask for your password, and all sound will stop for a moment."
        /// Removing asks first, in the same row.
        package static let removing = "Remove Palmdesk Microphone?"
        package static let cancel = "Cancel"
        package static let confirmRemove = "Remove"
        /// The section's button for each state (nil: none), and the one that removes it while it is installed.
        package static func button(_ s: State) -> String? {
            switch s {
            case .unavailable, .setUp: return nil
            case .missing: return install
            case .notLoaded: return restart
            case .old: return update
            }
        }
        package static let install = "Install…"
        package static let update = "Update…"
        package static let restart = "Restart Sound…"
        package static let remove = "Remove…"
        package static func removable(_ s: State) -> Bool { s == .notLoaded || s == .old || s == .setUp }

        /// Settings › Permissions' row (AGENT-RULES rule 16): its name, what it is for, its status in plain words, the
        /// button. Always shown, so it is found while setting up, and optional until the switch is on: Palmdesk works
        /// without it, so it warns of nothing and isn't in the list's count.
        package static let rowTitle = "Palmdesk Microphone"
        package static let rowPurpose = "Lets apps on this Mac hear you through your phone or tablet."
        /// The purpose, and before a button that brings up macOS's prompt, what that asks.
        package static func rowExplanation(_ s: State) -> String { button(s) == nil ? rowPurpose : rowPurpose + " " + passwordNote }
        package static func rowShown(_ s: State) -> Bool { s != .unavailable }
        package static func rowOptional(switchOn: Bool, _ s: State) -> Bool { !switchOn && s == .missing }
        package static let optional = "Optional"
        package static func rowAllowed(_ s: State) -> Bool { ready(s) }
        /// The row's right side when it is not "Installed": its button (the same as the section's, or, once set
        /// up, the way to its place in System Settings).
        package static func rowButton(_ s: State) -> String {
            switch s {
            case .missing, .unavailable: return install
            case .notLoaded: return restart
            case .old: return update
            case .setUp: return openSound
            }
        }
        package static let installed = "Installed"
        package static let openSound = "Open Sound Settings…"

        /// macOS's administrator prompt carries this line under its own "Palmdesk wants to make changes."
        package static let installPrompt = "Palmstation will add Palmdesk Microphone, so apps on this Mac can hear you through your phone or tablet. All sound will stop for a moment."
        package static let removePrompt = "Palmstation will remove Palmdesk Microphone. All sound will stop for a moment."
        package static let restartPrompt = "Palmstation will restart this Mac’s sound so Palmdesk Microphone shows up. All sound will stop for a moment."
        /// A failure, under the section's buttons (never an alert); the person's Cancel says nothing.
        package static func failed(_ what: Action, detail: String?) -> String {
            let head: String
            switch what {
            case .install: head = "Palmdesk Microphone wasn’t installed."
            case .remove: head = "Palmdesk Microphone wasn’t removed."
            case .restart: head = "This Mac’s sound wasn’t restarted."
            }
            guard let detail, !detail.isEmpty else { return head }
            return head + " " + String(detail.prefix(200))
        }

        /// The menu's line while a device's microphone is Palmdesk Microphone's input, and its row's word.
        package static func inUse(device: String?) -> String { "Palmdesk Microphone hears \(device ?? "a device")." }
        package static let rowWord = "Microphone"
    }

    // MARK: Scripts

    package enum Action: String, Equatable, Sendable { case install, remove, restart }

    /// A first install from the setup list turns Use phone and tablet microphones on: one click, not two places. An
    /// update leaves the switch as the person had it.
    package static func turnsOn(_ before: State) -> Bool { before == .missing }

    /// The shell script for `action`, run as root by macOS's administrator prompt. `app` is the running Sill.app's
    /// path; `team` its signing team (a ten-character team ID), nil for an `adHoc` build, which then checks the
    /// identifier alone: with neither, its own signature could not be read, and nothing is installed. Nil when `app` or `team` is not one Sill would ever have.
    package static func script(_ action: Action, app: String, team: String?, adHoc: Bool = false) -> String? {
        switch action {
        case .remove:
            return "set -eu; /bin/rm -rf \(quote(installedPath)); /usr/bin/killall coreaudiod || true"
        case .restart:
            return "/usr/bin/killall coreaudiod"
        case .install:
            let app = app.hasSuffix("/") ? String(app.dropLast()) : app
            guard app.hasPrefix("/"), app.hasSuffix(".app"), !app.contains("\0"), !app.contains("\n") else { return nil }
            if let team { guard validTeam(team) else { return nil } } else if !adHoc { return nil }
            let source = app + "/" + bundledSubpath
            let folder = (installedPath as NSString).deletingLastPathComponent
            return [
                "set -eu",
                "umask 022",
                "tmp=$(/usr/bin/mktemp -d /private/tmp/palmdesk-microphone.XXXXXX)",
                "trap '/bin/rm -rf \"$tmp\"' EXIT",
                // A copy only root can reach, made root's and then checked, before it goes anywhere the audio
                // server looks: `ditto` keeps its owner, who could change it once it is out of this folder.
                "/usr/bin/ditto \(quote(source)) \"$tmp/\(driverName)\"",
                "/usr/sbin/chown -R root:wheel \"$tmp/\(driverName)\"",
                "/usr/bin/codesign --verify --strict -R=\(quote(requirement(team: team))) \"$tmp/\(driverName)\"",
                "/bin/mkdir -p \(quote(folder))",
                "/bin/rm -rf \(quote(installedPath))",
                "/bin/mv \"$tmp/\(driverName)\" \(quote(installedPath))",
                "/usr/bin/killall coreaudiod || true",
            ].joined(separator: "; ")
        }
    }

    /// The code requirement the copy must meet: Palmdesk Microphone's identifier, and with a team, Sill's team's
    /// certificate from Apple (Developer ID or Apple Development).
    package static func requirement(team: String?) -> String {
        let id = "identifier \"\(driverBundleID)\""
        guard let team else { return id }
        return id + " and anchor apple generic and certificate leaf[subject.OU] = \"\(team)\""
    }

    /// A team ID: ten capital letters and digits.
    package static func validTeam(_ team: String) -> Bool {
        team.count == 10 && team.allSatisfy { ($0.isASCII && $0.isUppercase) || ($0.isASCII && $0.isNumber) }
    }

    /// `s` as one shell word: single quotes, each single quote inside closed, escaped and reopened.
    package static func quote(_ s: String) -> String {
        "'" + s.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }

    /// The AppleScript that runs `script` through macOS's administrator prompt with `prompt` under its title.
    package static func appleScript(_ script: String, prompt: String) -> String {
        "do shell script \(appleScriptString(script)) with prompt \(appleScriptString(prompt)) with administrator privileges"
    }

    /// `s` as an AppleScript string literal: backslashes and double quotes escaped, in double quotes.
    package static func appleScriptString(_ s: String) -> String {
        "\"" + s.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\"") + "\""
    }
}

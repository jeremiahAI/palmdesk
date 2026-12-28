"""Mutants of the microphone's wire and rules (Microphone.swift, MicrophonePolicy.swift, and kind 48's and kind
16's lines in StreamMessage.swift and HostSettings.swift): each copies Sources/StreamProtocol, applies one
mutation, compiles it with the check and expects it to fail.
usage: mutants.py WORKTREE"""
import os, shutil, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor
WT = sys.argv[1]
HERE = os.path.dirname(os.path.abspath(__file__))
MP = "MicrophonePolicy.swift"
MW = "Microphone.swift"
MUTANTS = [
    ("a burst refused for a minute", MP, "guard now - since >= Self.tooMuchFor else", "guard false else"),
    ("a flood never refused", MP, "guard now - since >= Self.tooMuchFor else", "guard now - since >= .infinity else"),
    ("an old burst counts towards the next", MP, "now - s.tooMuchLast > Self.soundWindow ? now : s.tooMuchSince", "s.tooMuchSince == -.infinity ? now : s.tooMuchSince"),
    ("control messages wait without end", MP, "waiting + size <= (sound ? maxSoundWaiting : maxWaiting)", "!sound || waiting + size <= maxSoundWaiting"),
    ("sound never gives way", MP, "waiting + size <= (sound ? maxSoundWaiting : maxWaiting)", "waiting + size <= maxWaiting"),
    ("old host gets an input request", MP, "pause == nil && d.state?.defaultInput != nil : first", "pause == nil : first"),
    ("a lock keeps the input", MP, "let r = inputRequest, !available || holder", "let r = inputRequest, holder"),
    ("a call keeps the input", MP, "default: inputRequest = nil     //", "default: break //"),
    ("the background drops the input", MP, "case MicrophoneFormat.background?: inputRequest?.heldSince = r.heldSince ?? now", "case MicrophoneFormat.background?: inputRequest = nil"),
    ("a second gap starts the ten seconds again", MP, "case MicrophoneFormat.background?: inputRequest?.heldSince = r.heldSince ?? now", "case MicrophoneFormat.background?: inputRequest?.heldSince = now"),
    ("held for good", MP, " || now - (r.heldSince ?? now) >= Self.grace", ""),
    ("the input stays the last device's", MP, "!available || holder != r.key || now", "!available || now"),
    ("a new session never goes on", MP, "r.session == id || f.inputRequest == r.token {", "r.session == id {"),
    ("any new session goes on", MP, "r.key == key, r.session == id || f.inputRequest == r.token {", "r.key == key {"),
    ("a renewal claims", MP, "if claimOwed ? pause == nil && d.state?.defaultInput != nil : first {", "if claimOwed {"),
    ("the tap held for good", MP, "if now - since >= Host.grace { ended", "if false { ended"),
    ("a late return goes on", MP, "next == .keep || next == .hold,", "next == .hold,"),
    ("a stopped tap starts again", MP, "if let ended { return .stop(ended) }", ""),
    ("idle before the renewal ends it", MP, "} else if selected, !renewing {", "} else if selected {"),
    ("a move is not a renewal", MP, "public mutating func moved() { renewing = true }", "public mutating func moved() {}"),
    ("another device's is not told", MP, "case MicrophoneState.another where selected: return .stop(.another)\n", ""),
    ("records only while wanted", MP, "on && d.permission == .granted && d.chosen && pause(d) == nil", "on && records(d)"),
    ("kept past a gap", "PreRoll.swift", "if abs(hostTime - end) > Self.gap { samples.removeAll(keepingCapacity: true) }", ""),
    ("kept twice", "PreRoll.swift", "        defer { clear() }\n", ""),
    ("the oldest kept", "PreRoll.swift", "samples.suffix(", "samples.prefix("),
    ("stamped at its end", "PreRoll.swift", "end - Double(taken.count) / Self.rate", "end"),
    ("kept sound skipped", "PreRoll.swift", "kept ? nil : maxUnsentMessages", "maxUnsentMessages"),
    ("lost input request", MW, "try c.encodeIfPresent(inputRequest, forKey: .inputRequest)", ""),
    ("idle input never released", MP, " || d.state?.defaultInput == true || request != nil", ""),
    # The wire.
    ("kind 48 as 250", "StreamMessage.swift", "case microphone = 48", "case microphone = 250"),
    ("the end as type 4", MW, "public static let typeEnd: UInt8 = 3", "public static let typeEnd: UInt8 = 4"),
    ("an end with bytes after it taken", MW, "return payload.count == 1 ? .end : nil", "return .end"),
    ("a format past the cap read", MW, "guard payload.count <= maxFormatPayload,\n", "guard payload.count <= maxFormatPayload + 1024,\n"),
    ("a format past the cap written", MW, "return d.count > 1 && d.count <= Self.maxFormatPayload ? d : nil", "return d.count > 1 ? d : nil"),
    ("two channels taken", MW, "if let v = f.channels, v != MicrophoneCodec.channels { return false }\n", ""),
    ("44.1 kHz taken", MW, "if let v = f.sampleRate, v != MicrophoneCodec.sampleRate { return false }\n", ""),
    ("an epoch without a cookie taken", MW, "&& f.primingFrames != nil && f.epoch != nil && f.cookie != nil", "&& f.primingFrames != nil && f.epoch != nil"),
    ("an empty cookie taken", MW, "public static let cookieBytes = 1...256", "public static let cookieBytes = 0...256"),
    ("the claim never written", MW, "try c.encodeIfPresent(claim, forKey: .claim)\n", ""),
    ("the pause never read", MW, "pause = try c.decodeIfPresent(String.self, forKey: .pause)", "pause = nil"),
    ("an unknown pause read as background", MW, "return Self.pauses.contains(pause) ? pause : Self.unavailable", "return Self.pauses.contains(pause) ? pause : Self.background"),
    ("256 packets written", MW, "guard (1...AudioPackets.maxCount).contains(p.packets.count),", "guard (1...300).contains(p.packets.count),"),
    ("packets stamped with nothing", MW, "StreamMessage(kind: .microphone, timestamp: captured,", "StreamMessage(kind: .microphone, timestamp: 0,"),
    ("the codec chosen in the device's order", MW, "return taken.first { makes.contains($0) }", "return makes.first { taken.contains($0) }"),
    ("a later state read as idle", "HostSettings.swift", "public var knownState: String { Self.states.contains(state) ? state : Self.off }", "public var knownState: String { Self.states.contains(state) ? state : Self.idle }"),
    ("offers taken while refused", "HostSettings.swift", "public var takesOffers: Bool { [Self.idle, Self.another, Self.inUse].contains(state) }", "public var takesOffers: Bool { [Self.idle, Self.another, Self.inUse, Self.refused].contains(state) }"),
    ("the list's microphone never kept", "Switcher.swift", "    public var microphone: Int?\n", "    public var microphone: Int? { get { nil } set {} }\n"),
    ("the card's session one off", MP, "            return id\n        }\n\n        // MARK: Events", "            return id + 1\n        }\n\n        // MARK: Events"),
    # The device.
    ("offers without the permission", MP, "d.switchOn && d.permission == .granted && macTakes(d)", "d.switchOn && macTakes(d)"),
    ("offers from a window not chosen", MP, "macTakes(d) && d.chosen && (d.state", "macTakes(d) && (d.state"),
    ("records in the background", MP, "        if !d.foreground { return MicrophoneFormat.background }\n", ""),
    ("records during a call", MP, "        if d.interrupted { return MicrophoneFormat.busy }\n", ""),
    ("records while idle", MP, "offers(d) && pause(d) == nil && d.state?.wanted == true && codec(d) != nil", "offers(d) && pause(d) == nil && codec(d) != nil"),
    ("kind 48 to a Mac that says 0", MP, "(d.list ?? 0) >= MicrophoneCodec.generation", "(d.list ?? 0) >= 0"),
    ("kind 48 to a locked Mac", MP, ">= MicrophoneCodec.generation && !d.locked", ">= MicrophoneCodec.generation"),
    ("no end when the switch goes off", MP, "if offered, !d.switchOn || d.permission == .denied {", "if false {"),
    ("an end at every step while inUse", MP, "} else if needsEnd, !endedInUse || request != endedRequest {", "} else if needsEnd {"),
    ("no end for an inUse it will not record", MP, "} else if needsEnd, !endedInUse || request != endedRequest {", "} else if false {"),
    ("the claim never spent", MP, "return ([.format(f)], claimOwed)", "return ([.format(f)], false)"),
    ("300 ms unsent", MP, "public static let maxUnsentSeconds = 0.2", "public static let maxUnsentSeconds = 0.3"),
    # The Mac.
    ("an unpaired session's offer taken", MP, "if !s.paired || s.key == nil { return .unpaired }", "if s.key == nil { return .unpaired }"),
    ("an offer without a claim takes it", MP, "if holder == nil || (f.claim == true && holder != key) {", "if holder != key {"),
    ("a claim ignored", MP, "if holder == nil || (f.claim == true && holder != key) {", "if holder == nil {"),
    ("the grace never over", MP, "guard let o = offers[key], let left = o.leftAt, now - left >= Self.grace else { continue }", "guard let o = offers[key], let left = o.leftAt, now - left >= Self.grace * 100 else { continue }"),
    ("wanted without an app", MP, "guard unlocked, refusal(id, at: now) == nil, appUses, let key", "guard unlocked, refusal(id, at: now) == nil, let key"),
    ("wanted while locked", MP, "guard unlocked, refusal(id, at: now) == nil, appUses, let key", "guard refusal(id, at: now) == nil, appUses, let key"),
    ("a state while locked", MP, "guard let s = sessions[id], unlocked else { return nil }", "guard let s = sessions[id] else { return nil }"),
    ("expired starts renew a refusal", MP, "s.epochTimes.removeAll { $0 + 60 <= now }", "if f.isEpoch { s.epochTimes.removeAll { $0 + 60 <= now } }"),
    ("the backlog all arrives", MP, "min(0.2, max(0, gained + excess))", "0"),
    ("slowdown looks like a burst", MP, "return excess > 0 && gained >= 0.150 && available", "return available"),
    ("twice the sound a second", MP, "public static let maxSoundPerSecond = 1.5", "public static let maxSoundPerSecond = 3.0"),
    ("eleven offers a second", MP, "public static let maxOffersPerSecond = 10", "public static let maxOffersPerSecond = 11"),
    ("one more epoch a minute", MP, "public static let maxEpochsPerMinute = 60", "public static let maxEpochsPerMinute = 61"),
    ("refused for no time", MP, "sessions[id]?.refusedUntil = now + Self.refusedFor", "sessions[id]?.refusedUntil = now"),
    ("packets of any epoch", MP, "guard let s = sessions[id], s.epoch?.format.epoch == epoch else", "guard let s = sessions[id] else"),
    ("an end from any session of the device", MP, "guard let key = sessions[id]?.key, offers[key]?.session == id else { break }\n                out += withdraw(key, why: .stopped, at: now)", "guard let key = sessions[id]?.key else { break }\n                out += withdraw(key, why: .stopped, at: now)"),
    ("the oldest offer succeeds", MP, "if best == nil || o.since > best!.since", "if best == nil || o.since < best!.since"),
    ("no took-over line", MP, "                    out.append(.line(Copy.tookOver(name: o.name, from: p.name)))\n", ""),
    ("a removed device kept for the grace", MP, "                if offers[key] != nil { out += withdraw(key, why: .removed, at: now) }\n", ""),
    ("an old epoch kept", MP, "                if !wanted(id, at: now) { sessions[id]?.epoch = nil }\n", ""),
    ("the live line at every move", MP, "if liveSaid?.key != next.key || liveSaid?.epoch != next.epoch {", "if true {"),
    ("silent after 1 s", MP, "public static let silenceAfter: Double = 2", "public static let silenceAfter: Double = 1"),
    ("names not cleaned", MP, "sessions[id] = Session(key: key, paired: paired, name: Self.clean(name))", "sessions[id] = Session(key: key, paired: paired, name: name)"),
    ("the list says 1 with Palmdesk Microphone not set up", MP, "public var advertised: Int { switchOn && ready ? MicrophoneCodec.generation : 0 }", "public var advertised: Int { switchOn ? MicrophoneCodec.generation : 0 }"),
    ("refusal lines every time", MP, "if r != .refused, now - (s.refusalLineAt[r] ?? -.infinity) >= Self.refusalLineSpacing {", "if r != .refused {"),
]
CHECK = open(os.path.join(HERE, "main.swift")).read()    # as it is now: an edit during a long run changes nothing
ONLY = sys.argv[2:]                                       # names, to try those alone
if ONLY: MUTANTS = [m for m in MUTANTS if m[0] in ONLY]
def tried(mutant):
    """Whether the check caught it, and its line."""
    name, file, old, new = mutant
    with tempfile.TemporaryDirectory() as t:
        src = os.path.join(t, "StreamProtocol"); shutil.copytree(os.path.join(WT, "Sources/StreamProtocol"), src)
        path = os.path.join(src, file); text = open(path).read()
        if text.count(old) != 1:
            return False, f"{name}: NOT APPLIED (pattern found {text.count(old)} times)"
        open(path, "w").write(text.replace(old, new, 1))
        files = [os.path.join(src, f) for f in sorted(os.listdir(src)) if f.endswith(".swift")]
        exe, check = os.path.join(t, "check"), os.path.join(t, "main.swift")
        open(check, "w").write(CHECK)
        c = subprocess.run(["swiftc", "-O", *files, check, "-o", exe], capture_output=True, text=True)
        if c.returncode != 0:
            return False, f"{name}: did not compile\n{c.stderr[:400]}"
        try:
            r = subprocess.run([exe, os.path.join(WT, "Tests/Fixtures/wire")], capture_output=True, text=True, timeout=300)
            code, out = r.returncode, r.stdout
        except subprocess.TimeoutExpired:
            code, out = -1, "FAIL timed out"
        failed = [l for l in out.splitlines() if l.startswith("FAIL")]
        if code == 0: return False, f"{name}: NOT CAUGHT"
        return True, f"{name}: caught ({failed[0][:100] if failed else f'exit status {code}'})"
caught = 0
with ThreadPoolExecutor(4) as pool:
    for ok, line in pool.map(tried, MUTANTS):
        caught += ok
        print(line, flush=True)
print(f"mutants caught: {caught} of {len(MUTANTS)}")
sys.exit(0 if caught == len(MUTANTS) else 1)

"""Mutants of MicrophoneSetup (Sources/SillHost/MicrophoneSetup.swift): each must compile and make the check fail.
usage: mutants.py ROOT"""
import hashlib, os, subprocess, sys, tempfile
ROOT = sys.argv[1]; HERE = os.path.dirname(os.path.abspath(__file__))
SRC = os.path.join(ROOT, "Sources/SillHost/MicrophoneSetup.swift")
MUTANTS = [
    ("no wait after a crash", "waitUntil = now + 3", "waitUntil = now"),
    ("wait for good", "now < waitUntil ?? now", "waitUntil != nil"),
    ("a tap saves the fallback", "if !waiting { remember(current) }", "remember(current)"),
    ("still waiting after a tap", "            waitUntil = nil\n            if read() == sill", "            if read() == sill"),
    ("reclaim manual override", "if !fresh {", "if false {"),
    ("override user on restart", "if current != sill { remember(nil) }", "if false { remember(nil) }"),
    ("lose original on takeover", "if current == sill { return true }", "if current == sill { remember(nil); return true }"),
    ("forget pending selection", "guard fresh, request != nil else { return nil }", "guard fresh, request != nil else { return false }"),
    ("confirm a pending restore", "return nil\n                }\n                fresh = request", "return true\n                }\n                fresh = request"),
    ("skip quit retry", "retryAt = 0\n            _ = update(nil", "_ = update(nil"),
    ("unlimited periodic resumes", "resumes.count < 6, ", ""),
    ("no backoff", "let delays = [1.0, 4, 15, 60]", "let delays = [1.0]"),
    ("selecting the feed always tears down", "return running ? .keep : .resume", "return .reset"),
    ("a stopped engine stays stopped", "return running ? .keep : .resume", "return .keep"),
    ("another output can play", "guard let feed, output == feed", "guard let feed"),
    ("two missing devices match", "guard let feed, output == feed", "guard output == feed"),
    ("not loaded read as set up", "        guard feedFound else { return .notLoaded }\n", ""),
    ("old never said", "        if let bundled, installed < bundled { return .old }\n", ""),
    ("old for the same version", "if let bundled, installed < bundled { return .old }", "if let bundled, installed <= bundled { return .old }"),
    ("missing read as unavailable", "guard let installed else { return bundled == nil ? .unavailable : .missing }", "guard let installed else { return .unavailable }"),
    ("old not ready", "package static func ready(_ s: State) -> Bool { s == .setUp || s == .old }", "package static func ready(_ s: State) -> Bool { s == .setUp }"),
    ("letters in a build number", "s.allSatisfy({ $0.isASCII && $0.isNumber })", "s.allSatisfy({ $0.isASCII })"),
    ("the row while unavailable", "rowShown(_ s: State) -> Bool { s != .unavailable }", "rowShown(_ s: State) -> Bool { true }"),
    ("the row only once installed", "rowShown(_ s: State) -> Bool { s != .unavailable }", "rowShown(_ s: State) -> Bool { removable(s) }"),
    ("optional while the switch is on", "{ !switchOn && s == .missing }", "{ s == .missing }"),
    ("optional while its sound needs a restart", "{ !switchOn && s == .missing }", "{ !switchOn }"),
    ("the row's password not said", "button(s) == nil ? rowPurpose : rowPurpose + \" \" + passwordNote", "rowPurpose"),
    ("an update turns it on", "turnsOn(_ before: State) -> Bool { before == .missing }", "turnsOn(_ before: State) -> Bool { before != .setUp }"),
    ("removable when missing", "package static func removable(_ s: State) -> Bool { s == .notLoaded || s == .old || s == .setUp }",
     "package static func removable(_ s: State) -> Bool { s != .unavailable }"),
    ("restart offered as install", "case .missing: return install\n            case .notLoaded: return restart\n", "case .missing: return install\n            case .notLoaded: return install\n"),
    ("a straight quote", "\"Palmdesk Microphone isn’t installed\"", "\"Palmdesk Microphone isn't installed\""),
    ("the password not said first", "case .missing, .old, .notLoaded: return passwordNote", "case .missing, .notLoaded: return passwordNote\n            case .old: return line(s)"),
    ("the off footnote only when missing", "guard on else { return", "guard on || s != .missing else { return"),
    ("an update reads as fine", "s == .old || s == .notLoaded || s == .unavailable }\n        /// Under", "s == .notLoaded || s == .unavailable }\n        /// Under"),
    ("the detail uncut", "return head + \" \" + String(detail.prefix(200))", "return head + \" \" + detail"),
    ("quote leaves a quote", "s.replacingOccurrences(of: \"'\", with: \"'\\\\''\")", "s.replacingOccurrences(of: \"'\", with: \"\\\\'\")"),
    ("AppleScript backslashes unescaped", ".replacingOccurrences(of: \"\\\\\", with: \"\\\\\\\\\")", ""),
    ("AppleScript quotes unescaped", ".replacingOccurrences(of: \"\\\"\", with: \"\\\\\\\"\")", ""),
    ("no signature check", "                \"/usr/bin/codesign --verify --strict -R=\\(quote(requirement(team: team))) \\\"$tmp/\\(driverName)\\\"\",\n", ""),
    ("any team", "        return id + \" and anchor apple generic and certificate leaf[subject.OU] = \\\"\\(team)\\\"\"", "        return id"),
    ("a bad team taken", "guard validTeam(team) else { return nil }", "_ = team"),
    ("a relative path taken", "guard app.hasPrefix(\"/\"), app.hasSuffix(\".app\")", "guard app.hasSuffix(\".app\")"),
    ("a line break taken", ", !app.contains(\"\\n\") else { return nil }", " else { return nil }"),
    ("not set -e", "                \"set -eu\",\n", ""),
    ("copied straight into place", "                \"/usr/bin/ditto \\(quote(source)) \\\"$tmp/\\(driverName)\\\"\",", "                \"/usr/bin/ditto \\(quote(source)) \\(quote(installedPath))\","),
    ("the temporary folder kept", "                \"trap '/bin/rm -rf \\\"$tmp\\\"' EXIT\",\n", ""),
    ("not root's", "                \"/usr/sbin/chown -R root:wheel \\\"$tmp/\\(driverName)\\\"\",\n", ""),
    ("root's only once in place", "root:wheel \\\"$tmp/\\(driverName)\\\"\"", "root:wheel \\(quote(installedPath))\""),
    ("an unread signature taken for ad hoc", " else if !adHoc { return nil }", ""),
    ("the sound not restarted", "                \"/usr/bin/killall coreaudiod || true\",\n            ].joined", "            ].joined"),
    ("remove takes the folder", "return \"set -eu; /bin/rm -rf \\(quote(installedPath)); /usr/bin/killall coreaudiod || true\"",
     "return \"set -eu; /bin/rm -rf \\(quote((installedPath as NSString).deletingLastPathComponent)); /usr/bin/killall coreaudiod || true\""),
    ("without administrator privileges", " with administrator privileges\"", "\""),
    ("a team of nine", "team.count == 10 &&", "team.count >= 9 &&"),
]
caught = 0
orig = open(SRC).read()
# What run.sh passes: the plug-in's version, its source's hash, and plugin.sha.
_plugin = os.path.join(ROOT, "Sources/SillMicrophone")
PLUGIN = [subprocess.run(["/usr/libexec/PlistBuddy", "-c", "Print :CFBundleVersion", _plugin + "/Info.plist"], capture_output=True, text=True).stdout.strip(),
          hashlib.sha256(open(_plugin + "/SillMicrophone.c", "rb").read()).hexdigest(), open(os.path.join(HERE, "plugin.sha")).read().strip()]

for name, old, new in MUTANTS:
    if orig.count(old) != 1:
        print(f"{name}: NOT APPLIED (pattern found {orig.count(old)} times)"); continue
    with tempfile.TemporaryDirectory() as t:
        src = os.path.join(t, "MicrophoneSetup.swift"); open(src, "w").write(orig.replace(old, new, 1))
        exe = os.path.join(t, "check")
        c = subprocess.run(["swiftc", "-O", "-package-name", "sill", src, os.path.join(HERE, "main.swift"), "-o", exe], capture_output=True, text=True)
        if c.returncode != 0:
            print(f"{name}: did not compile\n{c.stderr[:300]}"); continue
        r = subprocess.run([exe] + PLUGIN, capture_output=True, text=True, timeout=120)
        failed = [l for l in r.stdout.splitlines() if l.startswith("FAIL")]
        if r.returncode != 0:
            caught += 1; print(f"{name}: caught ({failed[0][:100] if failed else r.returncode})")
        else:
            print(f"{name}: NOT CAUGHT")
print(f"mutants caught: {caught} of {len(MUTANTS)}")
sys.exit(0 if caught == len(MUTANTS) else 1)

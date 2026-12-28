"""Mutants of the Mic button (Sources/SillClientCore/MicController.swift): each must compile and make
mic-button/main.swift fail. usage: mutants.py ROOT"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import module
C = "Sources/SillClientCore/MicController.swift"
M = [
    ("a move not told to the tap", C, "            if now.link != nil { tap?.moved() }\n", ""),
    ("the new connection owes nothing", C, "            offers = MicrophonePolicy.DeviceLink()\n", ""),
    ("still refused after Settings", C, "refused, device.permission == .granted { refused = false }", "false { refused = false }"),
    ("the button gone with the connection", C, "        if now.link != nil, !now.locked { shown = now.list != nil }", "        shown = now.list != nil"),
    ("begins behind the prompt", C, "        if granted, !seen.foreground { allowed = true; return }\n", ""),
    ("the answer behind the prompt lost", C, "        if asking, allowed, now.foreground { asking = false; begin() } else { step() }", "        step()"),
    ("an answer after leaving", C, "        guard asking else { return }\n", ""),
    ("Settings before a word", C, "if refused { device.openSettings() } else { refused = true; say(.notAllowed) }", "device.openSettings()"),
    ("no time limit on the Mac's word", C, "            self.end(.failed)\n", ""),
    ("an old tap's limit ends a new one", C, "now.token == t.token, ", ""),
    ("the hold never looked at again", C, "{ self?.step() } }", "{ } }"),
    ("held at once shown as on", C, "                holding = true\n", ""),
    ("the claim owed for good", C, "        if step.claimed { claimOwed = false }\n", ""),
    ("no microphone goes unnoticed", C, "{ recording = nil; return false }", "{ recording = nil }"),
    ("always sending", C, "device.setSending(MicrophonePolicy.sends(d, on: d.switchOn), mode: mode)", "device.setSending(true, mode: mode)"),
    ("the mode not kept", C, "        device.savedMode = mode\n", ""),
    ("the mode changed only at the next tap", C, "        device.savedMode = mode\n        step()\n", "        device.savedMode = mode\n"),
    ("a call goes unnoticed", C, "        micGone = true\n", ""),
    ("the Mac quitting is only a gap", C, "    func macLeft() { if tap != nil { end(.lost) } }", "    func macLeft() {}"),
    ("the last end's reason kept by a new tap", C, "        why = because\n", "        why = because ?? why\n"),
    ("the button stays after leaving", C, "        shown = false\n        giveUp()", "        giveUp()"),
    ("on before the Mac says so", C, "now = !tap.selected ? .connecting : ", "now = "),
    ("words never go", C, "{ self?.said = nil } }", "{ } }"),
    ("an old word's timer takes a new one", C, "if self?.words == mine { self?.said = nil }", "self?.said = nil"),
    ("the screen may sleep", C, "    var holdsScreen: Bool { tap != nil }", "    var holdsScreen: Bool { false }"),
]
sys.exit(0 if module.mutate("mic-button", M, sys.argv[1]) else 1)

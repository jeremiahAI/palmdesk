**The Mac viewer sends a tablet pen's pressure and tilt (2026-12-14, branch `claude/viewer-pen` from main).**

What: the desktop viewer (Sill.app's stream windows) sends a tablet pen, such as a Wacom-style tablet or Sidecar's Apple Pencil, as kind 45 PenInput, the same messages an iPad's Pencil sends. Every host since the Pencil work already takes them. Before this, a tablet reached the Mac only as a mouse, so pressure and tilt were lost.

How: `TabletPen` (SillClientCore, pure) turns NSEvent tablet points into kind 45, reusing `PenStrokes` for messages, moves of 32 and each point's `t`. `StreamView+Pen.swift` feeds it the view's mouse events whose subtype is tabletPoint, plus its tabletProximity events. Everything else stays on the mouse path unchanged.

Decisions:
- The switch is the iPad's own key, `Sill.pencilPressure`, shown in the Stream menu as Pen Pressure and Tilt. It is off unless turned on. A Mac whose window list has no `pencil` gets the mouse as before.
- The mode is fixed as the tip lands, as on the iPad, so a stroke never changes route halfway through.
- The eraser end goes as the mouse. The wire has no eraser field, so this is the same as an iPad's Pencil, which sends no eraser.
- Barrel buttons and a right-click stay mouse.
- Tilt: macOS's `NSEvent.tilt` is exactly what the host's `PenTablet.tilt` posts (tiltX = sinθ·cos az, tiltY = −sinθ·sin az). The viewer inverts it: lean = hypot, az = atan2(−ty, tx), alt = π/2 − asin(lean). A round trip lands on the same tilt.
- Losing key, the stream stopping, the switch going off or the pen leaving with its tip down all send a cancel and then a leave, so the host never holds the button.
- After a cancel, the rest of that contact is swallowed (no mouse moves under a stroke the host has ended), and so are barrel-button events while a pen stroke is down.
- A hover that leaves the picture tells the host the pen left, then goes on as the mouse.
- Until a proximity event has said which end is near, a tablet point goes as the mouse, so an eraser that came into range over another app never draws.
- AppKit's mouse coalescing is off while a pen stroke is down, so a fast stroke keeps its samples. A zoomed window follows the pen as it does the mouse.

Verified: `swift build -c release`; `Tests/checks/pen` (the TabletPen section: tilt round trip, upright, flat and NaN, a stroke's messages and times, chunking, mouse mode, the mode fixed at down, the eraser, cancel and leave, and a stroke into `PenTablet.take`); `repo-rules`. Live: a loopback `--synthetic` test host with `SILL_TEST_INPUT_LOG` and the viewer's TEST ONLY `-SillViewerAfter '… pen; … pen eraser'` step. The step builds real tablet CGEvents and NSEvents and passes them to the view's own handlers. The host logged "pen enters", a down at pressure 0.200, drags rising to 1.000 with the tilt, an up and "pen leaves". The eraser stroke arrived as plain mouse events.

Not tested on hardware: a real Wacom/tablet or Sidecar's Apple Pencil on a real Mac, and so neither how Sidecar's hover events behave nor its coalescing rate. The test events are built to match what Sidecar is recorded to send (tabletPoint subtype, proximity events, a mouseMoved with subtype tabletProximity) but did not come from a device.

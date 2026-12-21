import IOKit.pwr_mgt

/// Keeps the display on at the lock screen while a device watches it: a display-sleep assertion, held only
/// between `set(true)` and `set(false)`. Declaring user activity wakes the display but lets it sleep again
/// after about 30 seconds; this holds it on (measured on macOS 27.2, 2026-12-21).
final class LockDisplayHold {
    private var id: IOPMAssertionID = 0
    private var held = false

    func set(_ on: Bool) {
        guard on != held else { return }
        if on {
            held = IOPMAssertionCreateWithName(kIOPMAssertionTypePreventUserIdleDisplaySleep as CFString,
                                               IOPMAssertionLevel(kIOPMAssertionLevelOn),
                                               "Palmdesk: a device is showing the lock screen" as CFString, &id) == kIOReturnSuccess
            if held { print("Holding the display on: a device is showing the lock screen.") }
        } else {
            IOPMAssertionRelease(id)
            held = false
            print("Released the display: no device is showing the lock screen.")
        }
    }

    deinit { if held { IOPMAssertionRelease(id) } }
}

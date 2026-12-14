**The Mac viewer has Groups, as the phones do (2026-12-14, branch `claude/viewer-groups` from main at e3836241).**

What a group is: the phones' model, reused as is. `ConnectionList` (SillClientCore) keeps a map of saved host ID
to group name in `Sill.macGroups`; the presets are Home, Work and Personal, a preset name in any case is the
preset, a blank name or "Other" is no group, names are cut to 32 characters, and a name that differs from one in
use only in case reuses it. Only a saved pairing has a group; Forget drops it and the saved list prunes groups of
hosts no longer saved. No protocol change, and the phones and the Mac read the same key format.

**The Devices window.** `ViewerDevices.sections` splits the list: one section per group first, in the phones'
order (presets, then the rest in Finder order), then the existing Nearby and Saved sections for the rest. The
phones put ungrouped hosts under "Other"; the Mac keeps Nearby and Saved instead, so a viewer with no groups
looks as it did. Search matches a host's name or its group's name.
- The group is set from a host's context menu (Group ▸ None, the presets and names in use, checked; New Group…)
  and from the Inspector's Group pop-up. New Group… asks for a name in an alert; Add is off until the name is a
  group.
- `SillClient.groups` / `setGroup(_:for:)`; the viewer's windows each hold a `SillClient`, so groups are reloaded
  from defaults with the saved list (`observeViewerSavedHosts`).
- The header no longer wraps "Devices" or clips Add Device when the Inspector is open in a narrow window: the
  title and button keep their size and the search field gives way (96–170 pt).

**Verified.** `swift test` (ViewerGroupsTests: no groups keeps Nearby/Saved, groups first in the phones' order,
only a saved pairing has a group, unclean stored names are the presets, search by name or group) and
`Tests/checks/run-all.sh`. By hand on a test build with six fake saved hosts (`-Sill.savedMacs`,
`-Sill.macGroups`, a private service type so no real host shows): sections in icons and list views, the context
menu's Group submenu, New Group moving a host into a new section, the Inspector pop-up back to None, search by
group.

**Not tested.** Groups set on a phone are not synced to the Mac (each device keeps its own, as on the phones).

**The Mac app installs as Palmstation.app (2026-12-31, branch `fix/palmstation-app-name` from the fork's main at 1537c2df).** Mac packaging only.

- **Why.** Spotlight and Finder go by the file's name, so the rebranded app still showed as Palmdesk. The disk image's window also still said "To install Sill".
- **What.** `Palmstation.dmg` (was `Palmdesk.dmg`) shows and installs `Palmstation.app`, and its window says Palmstation. `make-app.sh --install` installs `/Applications/Palmstation.app` and removes a `Palmdesk.app` beside it when that is this same app. Release titles say Palmstation.
- **Kept on purpose.** `.build/Palmdesk.app`, and `Palmdesk.zip` with `Palmdesk.app` inside: the updater in every installed copy accepts only that name. The swap goes by path, so a copy keeps whatever name it was installed under. The executable, the bundle ID and the nightly files' names are unchanged too.
- **So** a copy installed as Palmdesk.app keeps that name through Update Now. Its owner can quit it and rename it. Dragging the new app in beside it leaves two copies of the same app; the release's notes should say to delete the old one, and that the download is now `Palmstation.dmg`.
- **Verified.** The update harness, with a new case where the installed copy's name isn't the zip's (updated, put back, nothing left beside it); an ad hoc disk image made and checked; the install step in scratch folders over nothing, over the old name, and with another app under either name.
- **Untested.** A Developer ID, notarized release with the new names, and Update Now from a public 0.9.0 to it.

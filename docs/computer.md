# Computer use

Accessibility and screen capture run inside `Aegis.app`, which is the process macOS remembers in System Settings. The app announces `captures: true` only when both Accessibility and Screen Recording are granted. Until then the brain will not take a screenshot, and the brain process itself never injects clicks. The Rust brain decides whether an action is safe. The app performs it.

## Modes

- Dry-run and guide describe the action and do not change the Mac.
- Background uses Accessibility. It can list apps and windows, read a bounded tree, find a control, press it, set a value, raise or minimize a window, and open an app without activating it. It does not warp the pointer or post a key.
- Drive posts real mouse, drag, scroll, and key events. Use it only while you are watching the screen.

Closing a window always asks for confirmation. A secure password field is never read and never typed into. Escape twice stops the turn.

## Permissions

The menu and a small permission card show whether Accessibility and Screen Recording are granted. **Open System Settings** opens Privacy & Security → Accessibility. **Open Accessibility** and **Open Screen Recording** jump to those panes. After you open Settings, the card names whichever grant is still missing and tells you to quit and reopen. **Quit and reopen** starts the app again. Capture stays off until both are granted and the app has been opened again. On that next launch the menu bar announces `captures: true`, the status line says Capture on, and a short “Capture is on.” note appears. If the brain is down, the app starts it again and the menu has **Start brain**. Grant them to `Aegis.app`, not to the `aegis` command. An ad-hoc rebuild changes the code signature, so both grants have to be given again.

Drive mode glides the pointer to the action’s exact x, y in a few mouse-moved events, then clicks that point. Dry-run and guide draw a reticle where the click would land and do not move the pointer. Background mode uses the Accessibility tree and does not move the pointer. The menu bar reports the frontmost app to the brain, and the iPhone shows that name. The phone cannot announce capture. `list_apps` and `aegis://apps` list running apps (name, bundle id, pid, frontmost) so a request can name Safari without a hard-coded table.

## Wake phrase

The default phrase is `hey aegis`, heard on device by the menu-bar app. A match listens for about eight seconds and sends the transcript as one request. The menu item “Wake phrase” turns the listener off. Push-to-talk remains Control-Space.

## MCP

`aegis_ax` reads the desktop through the running session. `aegis_screen` is the gated action tool. Neither tool shares memory with `aegis serve`. The read is a loopback HTTP call that carries the pairing token and does not print it.

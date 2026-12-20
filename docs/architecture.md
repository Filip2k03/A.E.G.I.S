# Architecture

A.E.G.I.S. is a local Mac agent with a finite turn. It plans a few steps, reports what it sees, acts only when the safety gate allows it, then stops. It does not keep an open-ended loop running.

```
menu bar (Swift)  --WebSocket :8765-->  brain (Rust)
iPhone (SwiftUI)  --WebSocket :8765-->        |
Shortcuts         --HTTP :8766-->             |
MCP client        --stdio-->  `aegis mcp` --> HTTP :8766 when `aegis serve` is up
```

Shared state is the Rust session: mode, capture, front app, last reply, and the recent-action log. There is no separate web store.

## Swift menu-bar app

`Aegis.app` (`city.aegis.menubar`) is the permission owner, the icon, and the launcher. It is the only process that may announce `captures: true` or inject.

- Accessibility and Screen Recording are read with `AXIsProcessTrusted` and `CGPreflightScreenCaptureAccess`. Both must be true. Screen Recording often stays false until the app is quit and opened again.
- The menu and the permission card name the missing grant and open the matching System Settings pane. **Request Accessibility…** and **Request Screen Recording…** prompt and open those panes.
- On launch, and again whenever the front app changes, the app re-reads the grants. If both are present it announces `captures: true`. The menu title and the overlay say **Capture on**, and a short note says “Capture is on.”
- The app starts `aegis serve` from `Contents/Helpers/aegis` and retries if the pairing token is missing. **Start brain** does the same thing. A listener is replaced only when this app has no token and the binary name is `aegis`.
- Drive mode glides the pointer to the exact point in four short steps, then clicks. Dry-run and guide draw a reticle and do not move the pointer. Background mode uses the Accessibility tree and does not move the pointer.

## Rust brain

`aegis serve` is the session, the safety gate, and the screen loop. `aegis mcp` is a separate stdio process. It forwards to the live brain over HTTP when that process is up, and classifies actions in-process when it is not. The in-process fallback cannot see the screen or click.

- A turn is at most `agent.max_steps` steps, clamped to 8. Each model reply contributes at most two actions. When the budget ends, the brain stops and reports the result.
- Targeting prefers the Accessibility tree (`ax_press`, `switch_app`, `open_app`). A screenshot is taken only when a point is required, and the PNG bytes are dropped as soon as that call returns.
- “Focus Safari” and “click the reload button in Chrome” resolve the running app from `list_apps` (name, bundle id, PID, frontmost, window titles when Accessibility allows).
- “What should I do next” and “optimize this” suggest one to three next actions and dry-run them. “Optimize this workflow” suggests up to six steps and also does not inject.
- The persona is calm, precise, and brief. `aegis://persona` and the status JSON expose that tone with the current mode.

## Communication

| Path | Use |
| --- | --- |
| WebSocket `/v1/ws` on `server.port` (default 8765) | Menu bar and iPhone. First frame is `hello` with the pairing token. |
| HTTP on port + 1 (default 8766) | `GET /v1/status`, `POST /v1/utterance`, `POST /v1/action`, screenshots, settings, stop, and resume. `Authorization: Bearer` is required. |
| `aegis mcp` on stdio | Tools and resources for an external client. Protocol `2024-11-05`. |

The pairing token lives in `~/.aegis/runtime.json` (mode `0600`). An empty token never authorizes. The phone cannot use `127.0.0.1`. Set `server.host` to `0.0.0.0` or a Tailscale address, then restart the brain.

## Safety

- Real injection requires a connected menu-bar client that announced `captures: true`, and a mode that executes (`background` or `drive`).
- Drive is the only mode that moves the pointer.
- Dry-run and guide never inject. They may describe the action and show where a click would land.
- Passwords, secrets, and secure fields stay blocked, even when `approved` is true.
- Escape twice, or Emergency stop, sets the stop flag before the next injection. A second request stays refused until Resume.
- Confirmation is `normal` or `strict`. There is no setting that skips the gate.
- Clipboard and file tools stay inside the home folder. Deletes, secret paths, and secret clipboard writes are refused.
- Closing a window asks for confirmation.
- The iPhone hello sends `captures: false` and `inputs: false`. It cannot turn Mac capture on.

## iOS contract

See `docs/ios.md`. The phone shows status, sends text or voice as `POST /v1/utterance`, and receives talk-back on clients that set `speaks: true`. Hello and `front_app` events include `mac_captures`. Clicks stay on the Mac.

## A normal turn

1. The user speaks (push-to-talk or the wake phrase) or a client posts text.
2. The brain routes the sentence. App-list questions and “focus Safari” are answered locally. “What should I do next” is a recommendation. Screen words start a bounded screen turn. Other sentences get a short spoken reply.
3. The menu bar shows the state: looking, acting, confirming, or idle. Each step says what is visible and the one next action.
4. The safety gate classifies the action. A block or a denied confirmation stops the turn. Dry-run records the action and does not inject. Background uses Accessibility. Drive may move the pointer only after capture is on.
5. The turn ends on `done`, a block, a failed action, an emergency stop, or the step limit. The last line is the status report. The recent-action log keeps that line. No further steps are started.

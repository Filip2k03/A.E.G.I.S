# iPhone companion

The companion is a SwiftUI app in `apps/ios`. It is meant to be built in Xcode against your own signing team. The project target is iOS 17.

## Connection

The Mac brain listens on `server.host` and `server.port` (default `127.0.0.1:8765`). A phone cannot use loopback. Set the host to `0.0.0.0` to listen on every interface, or to the Mac’s Tailscale address if you only want that interface. Restart `aegis serve`.

The WebSocket path is `/v1/ws`. The first message is `hello` with the pairing token from `~/.aegis/runtime.json`. A wrong token closes the socket. The token is not optional once the brain has generated one.

The phone transcribes with `SFSpeechRecognizer` and sends text. The Mac’s reply arrives as `speech` and is spoken with `AVSpeechSynthesizer`. `speech_stop` interrupts it. Confirmation requests render Allow and Cancel, which post `confirm` back to the brain. The phone does not inject clicks. The Mac does, under the same policy as the menu bar.

## Shortcuts

`AskAegisIntent` posts to `http://<mac>:8766/v1/utterance`. Port 8766 is the HTTP port, one above the WebSocket port. The intent reads the host and token saved when you connected in the app.

Use the system Messages, Calendar, and Reminders actions in the same Shortcut if you want those apps involved. Pass their output into the request text. A.E.G.I.S. does not request access to those stores.

## Server contract

The phone is a client of the Mac brain. Shared state is the Rust session (`mode`, `captures`, `front_app`, last reply). There is no separate web store. The phone sends `captures: false` and `inputs: false` and cannot turn Mac capture on.

| Call | Use |
| --- | --- |
| WebSocket `ws://<mac>:8765/v1/ws` | First message `{"type":"hello","client":"ios","token":"...","speaks":true,"captures":false,"inputs":false}`. |
| Hello reply | `mode`, `speak`, `captures` (the phone’s own false), `mac_captures` (true only when the menu-bar app has announced capture), `front_app`. |
| `{"type":"front_app","name","captures"}` | Frontmost Mac app, and whether the Mac is capturing. |
| `{"type":"speech","text"}` | Talk-back. `speech_stop` interrupts it. |
| `GET http://<mac>:8766/v1/status` | Bearer token. Mode, capture, stop, front app, last action. |
| `POST http://<mac>:8766/v1/utterance` | Bearer token. Body `{"text":"..."}` for a typed or spoken command. |

Loopback is not reachable from a phone. Set `server.host` to `0.0.0.0` or the Mac’s Tailscale address, then restart `aegis serve`.

## Handoff

Start a request on the phone or on the Mac. Both clients share one brain, so a confirmation raised by a screen step appears on whichever client is connected. Talk-back plays on each client that declared `speaks: true`. Disconnect the phone if you only want to hear the Mac.

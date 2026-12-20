# A.E.G.I.S.

Advanced Executive Guidance & Intelligence System. A local-first voice and screen agent for macOS. The long-running brain is a small Rust binary. The menu bar is native Swift. An iOS companion talks to the same socket. A Python package remains in the tree as a legacy adapter.

The brain plans. The Mac performs clicks only after the safety gate. The default mode is dry-run: A.E.G.I.S. shows what it would do and does not touch the pointer. There is no telemetry. Idle work stays on a single-threaded runtime, with no MCP child and no HTTP client until something asks for one.

## What you get

- Models: xAI Grok, OpenAI, Anthropic, Gemini, DeepSeek, OpenRouter, and any OpenAI-compatible local server (Ollama, LM Studio, vLLM). A phrase list routes the turn. The fast model answers, and the planner handles a screen step. If the first provider fails, the fallback list is tried and the error names every failure.
- Voice: hold Control-Space to talk. The Mac or the iPhone transcribes on device. Replies are spoken with a macOS voice, or with OpenAI, ElevenLabs, or a local TTS server. A new utterance interrupts the current one.
- Screen: Accessibility first (apps, windows, tree, find, press, set value), screenshot second. Modes are dry-run, guide, background (no pointer movement), and drive (real mouse and keys). Say “Hey AEGIS” or hold Control-Space.
- Safety: passwords and keys are refused, send/delete/pay actions wait for confirmation, Escape twice stops the turn, and private capture refuses to send screenshots to a cloud model.
- Other agents: an MCP server on stdio, plus Grok and ChatGPT as delegated backends. Codex and the ChatGPT desktop app stay off until you enable them.
- iPhone: a SwiftUI companion that streams transcripts and talk-back over your LAN or Tailscale, and a Shortcut intent for the same HTTP API.

Windows and Linux run the brain, dry-run, and guide. Pointer injection is implemented for macOS.

## Install

From a checkout, with Rust (1.85 or newer; this tree was built with 1.99):

```bash
bash scripts/install.sh
```

That builds `target/release/aegis`, copies it to `~/.aegis/bin/aegis`, copies `config/default.toml` when you do not already have a config, writes a pairing token into that config and into `runtime.json` (mode `0600`), and builds `dist/Aegis.app` when Swift is available.

A disk image for a Mac that does not have the checkout:

```bash
bash scripts/build-dmg.sh
open dist/AEGIS.dmg
```

The image contains `Aegis.app`, an Applications alias, and a short note on the two permissions. The app icon and wordmark are drawn by `scripts/render_branding.py`. The release brain is copied into `Aegis.app/Contents/Helpers/aegis` and the menu-bar app launches it when nothing is already listening. `AEGIS_BIN` still overrides that path.

The menu shows whether the brain is connected, whether capture is on, and the current mode. **Status window…** opens a Rust egui panel (`aegis-panel`) for the same facts, the recent action log, and settings: wake phrase, speech, reply model, confirmation level, and private capture. The panel does not hold Accessibility or Screen Recording.

On launch the app reads `https://ai.thuyakyaw.com/aegis/status.json` (or `AEGIS_STATUS_URL`) and adds “Update available” when that document’s `version` is newer. It does not download an update. The document shape is `apps/macos/status.example.json`.

A Grok bot, or any local scheduled process, drives the running brain through `aegis mcp` or `http://127.0.0.1:8766`. Dry-run is the default. Real clicks still require the menu-bar app, and confirmations are asked there. See [docs/mcp.md](docs/mcp.md).

Sign with a Developer ID when you have one. `scripts/build-macos.sh` uses an Apple Development certificate when one is installed, so later rebuilds keep the same permission grant. An ad-hoc signature is valid for a local app, and a rebuild asks for Accessibility and Screen Recording again because the cdhash changed.

```bash
AEGIS_CODESIGN_IDENTITY="Developer ID Application: Your Name (TEAMID)" bash scripts/build-dmg.sh
```

Build it yourself:

```bash
cargo test --workspace
cargo build --release -p aegis
./target/release/aegis doctor
./target/release/aegis mcp      # stdio MCP server
./target/release/aegis serve    # WebSocket :8765 and HTTP :8766
```

The release profile uses thin LTO, one codegen unit, `opt-level = "z"`, stripped symbols, and `panic = abort`.

### Keys

Keys stay in the environment or the macOS Keychain. They are not written into the config file.

```bash
printf '%s' "$KEY" | ~/.aegis/bin/aegis keys set XAI_API_KEY
```

`aegis doctor` reports which configured profiles have a key and does not print the key. `aegis token` prints the pairing token.

### Run

```bash
~/.aegis/bin/aegis serve
open dist/Aegis.app
```

The menu-bar app starts the brain if `~/.aegis/install.json` points at it and nothing is listening yet. The iPhone reads the token from the person who runs `aegis token`. It is also in `~/.aegis/runtime.json`.

One request, without the menu bar:

```bash
aegis once "What should I review before the 9am?"
```

`aegis once --yes` approves confirm-level actions for that process. Password-shaped input is still blocked. Dry-run still does not click.

The legacy Python brain is `python3 -m aegis` from a 3.11+ venv (`pip install -e .`). New installs use the Rust binary.

## Permissions

Grant Accessibility and full Screen Recording to `Aegis.app`, not to the `aegis` command and not to Terminal. System Audio Recording Only does not turn capture on. The menu shows the running app path and **Reveal Aegis.app in Finder**. Open Screen Recording opens Screen & System Audio Recording. Open Accessibility opens Accessibility, or Device Control and Data Access on newer macOS.

The menu-bar app is the only process that may announce capture or inject input. Capture stays off until that exact app has both grants. Dry-run and guide never inject. Passwords stay blocked. Escape twice stops the turn before the next action.

The wake phrase “Hey Aegis” needs Microphone and Speech Recognition for this same `Aegis.app`. The menu-bar app listens on device, answers “Yes?”, then listens for about eight seconds and speaks the reply. Audio is not uploaded. Details are in [docs/computer.md](docs/computer.md).

Dry-run and guide do not inject input. Guide still needs a screenshot to point at the right place.

Control-Space is the push-to-talk chord. macOS also uses Control-Space to switch input sources. If the system takes the chord, set another one in `~/.aegis/config.toml`:

```toml
[hotkey]
push_to_talk = "ctrl+alt+space"
```

Restart the menu-bar app after changing it. The app reads the chord from `~/.aegis/runtime.json`, which is rewritten when the brain starts.

## Modes

| Mode | What it does |
| --- | --- |
| dry_run | Plans and draws the reticle. No clicks, no typing. |
| guide | Same as dry-run, and it speaks the reason for each step. |
| background | Performs allowed actions and warps the pointer back. Irreversible actions still confirm. |
| drive | Performs allowed actions and leaves the pointer where the action put it. |

Change mode from the menu, `POST /v1/mode`, or the config file. Escape twice is the emergency stop from the menu-bar app. The menu has the same command.

## Models

Profiles live under `[models.*]`. `agent.planner` and `agent.fast` name two of them. `agent.fallback` is the ordered backup list.

```toml
[agent]
planner = "grok-planner"
fast = "grok-fast"
fallback = ["openai-fast", "anthropic-fast", "local"]
```

Shipped defaults, as of December 2026. Change the `model` string when a provider renames one:

| Profile | Provider | Model id |
| --- | --- | --- |
| grok-planner | xAI Responses API | `grok-4.7` |
| grok-fast | xAI Responses API | `grok-4.3` |
| openai-planner | OpenAI chat | `gpt-6.1-terra` |
| openai-fast | OpenAI chat | `gpt-6-luna` |
| anthropic-planner | Anthropic | `claude-sonnet-5-5` |
| anthropic-fast | Anthropic | `claude-haiku-5-5` |
| gemini-fast | Gemini | `gemini-3.5-flash-lite` |
| local | Ollama | `llama3.2` at `http://127.0.0.1:11434/v1` |

A local OpenAI-compatible server, including LM Studio and vLLM, is the `local-vision` profile. Point `base_url` at it. Set `vision = true` only when that server accepts images. Private capture (`capture.private = true`) will not send a screenshot to a host other than localhost.

Grok and ChatGPT as collaborators: say “Ask Grok …” or “Ask ChatGPT …”. The turn goes to `collaborators.grok_model` or `collaborators.chatgpt_model`. Optional `bot_id` on a profile is sent as `x-grok-bot-id`.

Live voice (`voice.live = true`, `voice.live_provider = "openai"` or `"gemini"`) opens a realtime socket. If that socket fails, push-to-talk is unchanged.

## iPhone

1. Set `server.host` to `0.0.0.0` only if the phone is on your LAN or Tailscale, then restart the brain. The pairing token is required for every connection, including localhost HTTP.
2. Open `apps/ios/AegisCompanion.xcodeproj` in Xcode, select your team, and run it on the phone.
3. Enter the Mac’s address, port `8765`, and the token. Hold the talk control. Replies play on the phone.
4. The Shortcut “Ask A.E.G.I.S.” calls `POST /v1/utterance` on port `8766`.

Messages, Calendar, and Reminders stay in Shortcuts: chain the system actions around “Ask A.E.G.I.S.”. The companion does not read those databases itself.

## Other agents

```bash
aegis mcp
```

Claude Code, Cursor, Codex, or a Grok bot can launch that stdio process. Tools: `aegis_status`, `aegis_set_mode`, `aegis_submit`, `aegis_stop`. MCP cannot approve an irreversible action. Those actions are denied unless a person confirms them in the menu-bar app or on the phone during a normal turn. See [docs/mcp.md](docs/mcp.md).

Codex CLI and “open the ChatGPT app and submit” are off:

```toml
[collaborators]
codex = false
chatgpt_desktop = false
```

Turn them on only when you want A.E.G.I.S. to launch those tools. Both still stop for confirmation.

## Layout

```
src/aegis/            Python brain
apps/macos/           Swift menu-bar app
apps/ios/             SwiftUI companion
config/default.toml   shipped configuration
docs/                 architecture, safety, models, MCP, iOS
scripts/install.sh    installer
```

## Develop

```bash
python3.12 -m venv .venv
source .venv/bin/activate
pip install -e ".[dev]"
pytest
bash scripts/build-macos.sh
```

## License

MIT. See [LICENSE](LICENSE) and [CONTRIBUTING.md](CONTRIBUTING.md).

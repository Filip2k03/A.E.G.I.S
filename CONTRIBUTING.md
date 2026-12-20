# Contributing

A.E.G.I.S. is a local agent that can click and type. Changes to that path get a stricter review than changes to copy or docs.

## Setup

Rust for the brain, and Xcode or the Swift toolchain if you touch the apps. Python 3.11 is only for the legacy adapter.

```bash
cargo test --workspace
cargo build --release -p aegis
```

Legacy adapter:

```bash
python3.12 -m venv .venv
source .venv/bin/activate
pip install -e ".[dev]"
pytest
```

The menu-bar app:

```bash
bash scripts/build-macos.sh
open dist/Aegis.app
```

The iOS companion opens in Xcode from `apps/ios/AegisCompanion.xcodeproj`.

## What to keep true

- Dry-run and guide never call the input injector. Add a test if you change `AgentLoop._perform`.
- Password fields, secret-shaped text, and private keys are blocked, not confirmed. Do not add a bypass flag.
- Cloud vision is refused when `capture.private` is set. Localhost endpoints are the exception.
- Do not log API keys, pairing tokens, screenshot bytes, or typed text that failed the secret check.
- Do not add telemetry, update pings, or a default that phones home.
- New model providers implement `complete` and `stream` and surface provider errors through `ModelError` with the key redacted.
- MCP screen tools go through `turn::gate`. They do not get a private executor. `approved` must not bypass `Risk::Blocked`.

## Tests

`pytest` covers the policy, the plan parser, fallback order, private capture, the dry-run loop, HTTP auth, and MCP framing. Run it before you open a pull request. If you change coordinate conversion or CoreGraphics posting, say in the pull request that you tried a click on a real Mac, and what the pointer did.

## Style

Match the file you are editing. Python uses dataclasses and stdlib types. The menu bar stays a status item, an overlay, and confirmation alerts. No new visual theme.

## Safety review

If a change can send a message, delete a file, move money, or type into a focused field, describe the gate in the pull request. Irreversible actions confirm. Unknown actions are blocked.

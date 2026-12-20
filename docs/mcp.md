# MCP

`aegis mcp` is a Rust MCP server and host on stdin and stdout. Messages are newline-delimited JSON-RPC 2.0. The advertised protocol version is `2024-11-05`, which current clients negotiate. Streamable HTTP is not linked, so an idle process does not open another server. Desktop reads go to the menu-bar app through the existing loopback API.

A client config that launches the brain:

```json
{
  "mcpServers": {
    "aegis": {
      "command": "/Users/you/.aegis/bin/aegis",
      "args": ["mcp"]
    }
  }
}
```

A.E.G.I.S. is the server in that snippet. It is also a host: each `[[mcp.servers]]` entry with `enabled = true` and a stdio `command` is spawned on the first `aegis_list_tools` or `aegis_call_tool`, then dropped after `idle_secs` (at least 5). Nothing is spawned at startup.

## Tools

| Tool | Effect |
| --- | --- |
| `aegis_status` | Mode, speech, stop state, and the last reply. |
| `aegis_set_mode` | `dry_run`, `guide`, `background`, or `drive`. |
| `aegis_submit` | One model turn. Confirmations are denied on stdio. |
| `aegis_stop` / `aegis_resume` | Emergency stop, then clear it. |
| `aegis_ax` | Read permissions, apps, windows, a bounded accessibility tree, or a find. No clicks. Secure values are omitted. Requires the menu-bar app. |
| `aegis_screen` | One action. Background uses Accessibility and does not move the pointer. Drive may. `approved` covers confirm only. |
| `click` | One click at `x`, `y`. `dry_run: true` never injects. Requires `captures: true`. |
| `type_text` | Type one string. A password stays blocked even with `approved: true`. |
| `take_screenshot` | One screenshot from the menu-bar app. Refuses when captures is off or the session is stopped. Not saved. |
| `list_apps` | Running apps: name, bundle id, pid, frontmost, and window titles when Accessibility allows. No clicks. |
| `list_windows` | Window list. No clicks. |
| `manage_window` | Raise, focus, minimize, or close one window. Close confirms. Dry-run does not change it. |
| `switch_app` | Bring an app forward. Requires captures. |
| `clipboard_get` / `clipboard_set` | Read or replace the clipboard. Secrets are redacted or blocked. |
| `file_list` / `file_read` / `file_write` | Text files under the home folder. Delete is not a tool. |
| `optimize_workflow` | Suggest a repeated workflow and dry-run it. Does not inject. |
| `aegis_optimize` | Same dry-run as `optimize_workflow`. |
| `aegis_assess` | Classify an action and do not perform it. |
| `aegis_voice` | Store a talk-back line. `speak` uses `say` on macOS. |
| `aegis_route` | Call one configured model profile. No clicks. |
| `aegis_system` | Version, OS, and enabled MCP servers. No secrets. |
| `aegis_list_servers` | Configured servers, without spawning them. |
| `aegis_list_tools` / `aegis_call_tool` | Talk to one child stdio server. |

Resources, read from the running brain when it is up: `aegis://status`, `aegis://last-action`, `aegis://mode`, `aegis://apps`, `aegis://persona`, plus `aegis://config` (token redacted), `aegis://actions` (recent actions), and `aegis://screen`. `aegis://persona` is the calm, precise tone plus mode, capture, and the front app. `aegis://apps` and `list_apps` return the menu-bar app list. If that app is closed, the body is an error string and no app list is invented. Prompts: `Optimize this workflow`, `morning_brief`, `screen_task`, `delegate_grok`, `delegate_chatgpt`.

`click`, `type_text`, `switch_app`, and the other screen tools call the same gate as `aegis_screen`. Dry-run and guide never inject. Background and drive inject only after the menu-bar app has announced `captures: true`. An emergency stop returns before that injection. Spoken replies use the menu-bar voice, or macOS `say` when that app has no speaker. Live voice stays off.

Cancellation is the MCP `notifications/cancelled` path handled by the SDK. A model HTTP call already in flight finishes; the next step sees the stop flag.

`aegis_submit` and `aegis_screen` use the same policy as a spoken request. MCP has no confirmation UI, so a confirm-level action is denied unless that call passes `approved: true`. Blocked actions stay blocked even then. Leave the server in dry-run unless you are at the machine and watching the overlay.

When `aegis serve` is already running, `aegis_status`, `aegis_submit`, `aegis_set_mode`, `aegis_screen`, `aegis_stop`, `aegis_resume`, and `aegis_optimize` forward to that process over `127.0.0.1` and the pairing token in `runtime.json`. The menu-bar app remains the process that captures and clicks. If nothing is listening, the tools fall back to this process, which can answer and classify actions but cannot see the screen.

## A Grok bot, or any scheduled caller

Point the bot at the stdio server. Leave the menu-bar app running so capture and confirmation stay on this Mac.

```json
{
  "mcpServers": {
    "aegis": {
      "command": "/Users/you/.aegis/bin/aegis",
      "args": ["mcp"]
    }
  }
}
```

Safe pattern:

1. Call `aegis_status` first. Drive nothing unless `mode` is what you expect and `captures` is true for a screen task.
2. The default mode is `dry_run`. A dry-run plans and logs the action. It does not click or type.
3. `aegis_submit` sends one request. Confirmations are still asked in the menu-bar app. This channel cannot approve them by itself.
4. `aegis_screen` runs one action through the same gate. `approved: true` covers a confirm-level action only. A password or other blocked action stays blocked.
5. `aegis_optimize` suggests a repeated workflow and dry-runs every step. It does not inject, including when the live mode is background or drive.
6. `aegis_stop` is the emergency stop. `aegis_resume` clears it. Escape twice in the menu-bar app does the same thing and halts before the next injection.

The same calls work over HTTP on port `8766` (`runtime.json` field `http_port`) with `Authorization: Bearer $TOKEN`:

| Method and path | Effect |
| --- | --- |
| `GET /v1/status` | Mode, capture, stop, last action, and the recent log. |
| `POST /v1/utterance` | One request. Body `{"text":"..."}`. |
| `POST /v1/action` | One gated action. Body fields: `kind`, `x`, `y`, `dx`, `dy`, `seconds`, `text`, `key`, `modifiers`, `app`, `reason`, `approved`, `dry_run`. |
| `POST /v1/screenshot` | One screenshot when captures is on and the session is not stopped. |
| `POST /v1/optimize` | Suggest and dry-run a workflow. |
| `POST /v1/mode` | Change mode. |
| `POST /v1/stop` and `POST /v1/resume` | Emergency stop, then clear it. |
| `POST /v1/settings` | Wake phrase, speech, reply model, confirmation (`normal` or `strict`), private capture. |

`strict` asks before every action except wait. There is no setting that skips the password block.

Do not point a bot at `aegis mcp` on a Mac where the menu-bar app is closed and then expect clicks. Nothing is injected without that app announcing itself.

```bash
curl -s -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  -d '{"text":"Summarise the last reply in one sentence."}' \
  http://127.0.0.1:8766/v1/utterance
```

# Models

Every profile is a name in `config.toml`. The brain never hard-codes a vendor call outside `src/aegis/models/`.

| `provider` | Adapter | Endpoint |
| --- | --- | --- |
| `xai` | Responses API when `api_style = "responses"` | `{base_url}/responses` |
| `openai`, `deepseek`, `openrouter`, `ollama`, `lmstudio`, `vllm`, `openai_compatible` | Chat completions | `{base_url}/chat/completions` |
| `anthropic` | Messages, streamed | `{base_url}/v1/messages` |
| `gemini` | generateContent | `{base_url}/models/{model}:generateContent` |

xAI’s Grok 4.7 documentation uses the Responses API, so that is the default for the Grok profiles. If your account still expects chat completions, set `api_style = "chat"`.

Images are sent as a PNG data URL (OpenAI-style and Responses), a base64 image block (Anthropic), or inline data (Gemini). Profiles with `vision = false` are skipped when the turn has a screenshot, and the error says so.

## Fallback

`ModelRegistry.complete` tries the requested profile, then `agent.fallback`, and raises one `ModelError` that lists each miss. Streaming replies try the primary profile first. If that fails before any audio has been spoken, the same chain runs as a single completion.

## Keys

`api_key_env` is the variable name. `resolve_api_key` checks the environment, then `security find-generic-password -s AEGIS -a NAME`. `api_key_optional = true` is for local servers that do not need a key.

## Talk-back and dictation

- Speech-to-text in the apps is Apple’s on-device recognizer. Audio posted to the brain uses faster-whisper, a `whisper` CLI, a Parakeet-compatible URL, or OpenAI transcription, in that order when `voice.stt = "auto"`.
- `voice.tts` is `system` (`say -v`), `openai`, `elevenlabs`, or `local`. The menu bar and the phone speak with AVSpeechSynthesizer when they are connected.
- Live mode is optional and isolated in `voice/realtime.py`. A failed handshake does not disable push-to-talk.

## Delegating

“Ask Grok” and “Ask ChatGPT” call the collaborator profile with the task and no screen tools. “Ask Codex” runs `codex exec` only when `collaborators.codex` is true and a person confirms. A custom Grok CLI is `collaborators.grok_cli_command`, and the task is the last argument. Empty means the API is used instead.

Model ids in the shipped config match public names as of December 2026. They will go stale. Change the string in your config. The brain does not silently retarget a renamed model.

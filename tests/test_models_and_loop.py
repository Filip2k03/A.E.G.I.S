import asyncio

from aegis.agent.loop import AgentLoop
from aegis.config import ModelProfile, Settings, load_settings
from aegis.config import BUNDLED_CONFIG
from aegis.hub import Hub
from aegis.models.base import ModelError
from aegis.models.openai_compatible import parse_responses_body, sse_text
from aegis.models.registry import ModelRegistry
from aegis.types import Action, ActionResult, Completion
from aegis.voice.tts import Speech


def test_bundled_config_loads():
    settings = load_settings(BUNDLED_CONFIG)
    assert settings.mode == "dry_run"
    assert settings.models["grok-planner"].model == "grok-4.7"
    assert settings.models["grok-planner"].api_style == "responses"
    assert settings.models["local"].is_local
    assert settings.models["openai-fast"].is_local is False


def test_responses_and_sse_parsers():
    body = parse_responses_body(
        {"output": [{"content": [{"type": "output_text", "text": "Standing by."}]}]}
    )
    assert body == "Standing by."
    assert sse_text('data: {"choices":[{"delta":{"content":"Hi"}}]}') == "Hi"
    assert sse_text("data: [DONE]") == ""


class Switch:
    async def complete(self, profile, messages, max_tokens=1200):
        if profile.name == "primary":
            raise ModelError("primary down")
        return Completion(text="fallback ok", model=profile.model, provider=profile.provider, profile=profile.name)

    async def stream(self, profile, messages, max_tokens=1200):
        yield "unused"


def _settings() -> Settings:
    primary = ModelProfile(
        name="primary",
        provider="openai",
        model="one",
        base_url="https://example.invalid/v1",
        vision=True,
        api_key_env="OPENAI_API_KEY",
    )
    secondary = ModelProfile(
        name="secondary",
        provider="openai",
        model="two",
        base_url="https://example.invalid/v1",
        vision=True,
        api_key_env="OPENAI_API_KEY",
    )
    local = ModelProfile(
        name="local",
        provider="ollama",
        model="llama",
        base_url="http://127.0.0.1:11434/v1",
        vision=True,
        api_key_optional=True,
    )
    cloud = ModelProfile(
        name="cloud",
        provider="openai",
        model="cloud",
        base_url="https://api.openai.com/v1",
        vision=True,
        api_key_env="OPENAI_API_KEY",
    )
    settings = Settings(planner="primary", fast="primary", fallback=["secondary"], models={
        "primary": primary,
        "secondary": secondary,
        "local": local,
        "cloud": cloud,
    })
    return settings


def test_fallback_skips_a_failed_profile():
    settings = _settings()
    registry = ModelRegistry(settings)
    registry._openai = Switch()

    async def run():
        result = await registry.complete("primary", [])
        return result.text

    assert asyncio.run(run()) == "fallback ok"


def test_private_capture_skips_cloud_vision():
    settings = _settings()
    settings.capture_private = True
    settings.fallback = ["cloud"]
    registry = ModelRegistry(settings)
    called = []

    class LocalOnly(Switch):
        async def complete(self, profile, messages, max_tokens=1200):
            called.append(profile.name)
            return Completion(text="local", model="m", provider="p", profile=profile.name)

    registry._openai = LocalOnly()

    async def run():
        return await registry.complete("cloud", [], need_vision=True)

    try:
        asyncio.run(run())
    except ModelError as exc:
        assert "private capture" in str(exc)
    else:
        raise AssertionError("cloud vision was allowed")
    assert called == []


class Script:
    def __init__(self, replies):
        self.replies = list(replies)

    async def complete(self, name, messages, **kwargs):
        return Completion(text=self.replies.pop(0), model="m", provider="p", profile=name)

    async def stream(self, name, messages, **kwargs):
        if False:
            yield ""
        raise ModelError("use complete")


class BoomExecutor:
    async def execute(self, action: Action) -> ActionResult:
        raise AssertionError(f"dry-run executed {action.kind}")


def test_dry_run_previews_and_does_not_inject():
    settings = _settings()
    hub = Hub()
    hub.mode = "dry_run"
    hub.speak_replies = False
    registry = Script(
        [
            '{"route":"screen","complexity":"fast","delegate":null,"say":""}',
            '{"say":"I would open Notes.","done":true,"actions":[{"kind":"open_app","app":"Notes","reason":"You asked for Notes."}]}',
        ]
    )
    loop = AgentLoop(settings, registry, hub, Speech(settings), executor=BoomExecutor())

    async def fake_capture(**kwargs):
        return b"\x89PNG\r\n"

    import aegis.agent.loop as loop_module

    loop_module.capture_png = fake_capture
    reply = asyncio.run(loop.handle_text("open Notes"))
    assert "Notes" in reply
    assert loop.preview.previewed[0].app == "Notes"


def test_blocked_password_never_reaches_the_executor():
    settings = _settings()
    hub = Hub()
    hub.mode = "drive"
    hub.speak_replies = False
    registry = Script(
        [
            '{"route":"screen","complexity":"fast","say":""}',
            '{"say":"Typing.","done":true,"actions":[{"kind":"type","text":"api_key=sk-test-1234567890","reason":"enter the key","secret":true}]}',
        ]
    )
    loop = AgentLoop(settings, registry, hub, Speech(settings), executor=BoomExecutor())

    async def fake_capture(**kwargs):
        return b"\x89PNG"

    import aegis.agent.loop as loop_module

    loop_module.capture_png = fake_capture
    reply = asyncio.run(loop.handle_text("click the field and type the key"))
    assert "Refusing" in reply
    assert loop.preview.previewed == []

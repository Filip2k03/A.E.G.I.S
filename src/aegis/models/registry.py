"""Profile lookup, provider selection, and ordered fallback."""

from __future__ import annotations

from aegis.config import ModelProfile, Settings
from aegis.models.anthropic import AnthropicAdapter
from aegis.models.base import ModelError
from aegis.models.gemini import GeminiAdapter
from aegis.models.openai_compatible import OpenAICompatibleAdapter
from aegis.safety.policy import private_capture_allows
from aegis.types import ChatMessage, Completion

_OPENAI_STYLE = {"openai", "xai", "deepseek", "openrouter", "ollama", "lmstudio", "vllm", "openai_compatible", "local"}


class ModelRegistry:
    def __init__(self, settings: Settings, *, key_resolver=None) -> None:
        self.settings = settings
        kwargs = {} if key_resolver is None else {"key_resolver": key_resolver}
        self._openai = OpenAICompatibleAdapter(**kwargs)
        self._anthropic = AnthropicAdapter(**kwargs)
        self._gemini = GeminiAdapter(**kwargs)

    def adapter_for(self, profile: ModelProfile):
        if profile.provider == "anthropic" or profile.api_style == "anthropic":
            return self._anthropic
        if profile.provider == "gemini" or profile.api_style == "gemini":
            return self._gemini
        if profile.provider in _OPENAI_STYLE or profile.api_style in {"chat", "responses"}:
            return self._openai
        raise ModelError(f"No adapter for provider '{profile.provider}'.")

    async def complete(
        self,
        profile_name: str,
        messages: list[ChatMessage],
        *,
        max_tokens: int = 1200,
        need_vision: bool = False,
    ) -> Completion:
        names = self._chain(profile_name)
        errors: list[str] = []
        for name in names:
            try:
                profile = self.settings.profile(name)
            except KeyError as exc:
                errors.append(str(exc))
                continue
            if need_vision and not profile.vision:
                errors.append(f"{name}: model is not marked vision-capable")
                continue
            if not private_capture_allows(
                profile.is_local,
                private=self.settings.capture_private,
                need_vision=need_vision,
            ):
                errors.append(f"{name}: private capture blocks cloud vision")
                continue
            try:
                return await self.adapter_for(profile).complete(
                    profile, messages, max_tokens=max_tokens
                )
            except ModelError as exc:
                errors.append(f"{name}: {exc}")
            except Exception as exc:  # network and parse failures stay recoverable
                errors.append(f"{name}: {exc.__class__.__name__}: {exc}")
        detail = "; ".join(errors) if errors else "no profiles configured"
        raise ModelError(f"Every model failed. {detail}")

    async def stream(
        self,
        profile_name: str,
        messages: list[ChatMessage],
        *,
        max_tokens: int = 1200,
    ):
        profile = self.settings.profile(profile_name)
        adapter = self.adapter_for(profile)
        async for piece in adapter.stream(profile, messages, max_tokens=max_tokens):
            yield piece

    def _chain(self, primary: str) -> list[str]:
        ordered = [primary]
        for name in self.settings.fallback:
            if name not in ordered:
                ordered.append(name)
        return ordered

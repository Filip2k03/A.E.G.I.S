"""Talk-back. The macOS and iOS apps speak when they are connected; this covers headless use."""

from __future__ import annotations

import asyncio
import shutil
import sys
import tempfile
from pathlib import Path

import httpx

from aegis.config import Settings
from aegis.secrets import SecretError, resolve_api_key


class Speech:
    def __init__(self, settings: Settings) -> None:
        self.settings = settings
        self._proc: asyncio.subprocess.Process | None = None
        self._generation = 0

    def interrupt(self) -> None:
        self._generation += 1
        proc = self._proc
        if proc and proc.returncode is None:
            proc.terminate()

    async def speak(self, text: str) -> None:
        cleaned = " ".join(text.split()).strip()
        if not cleaned or not self.settings.speak_replies:
            return
        generation = self._generation
        kind = self.settings.tts
        if kind == "openai":
            await self._openai(cleaned, generation)
        elif kind == "elevenlabs":
            await self._eleven(cleaned, generation)
        elif kind == "local":
            await self._local(cleaned, generation)
        else:
            await self._system(cleaned, generation)

    async def _system(self, text: str, generation: int) -> None:
        if sys.platform != "darwin" or shutil.which("say") is None:
            return
        if generation != self._generation:
            return
        self._proc = await asyncio.create_subprocess_exec(
            "say",
            "-v",
            self.settings.system_voice,
            text,
            stdout=asyncio.subprocess.DEVNULL,
            stderr=asyncio.subprocess.DEVNULL,
        )
        try:
            await self._proc.wait()
        except asyncio.CancelledError:
            self.interrupt()
            raise

    async def _play(self, audio: bytes, suffix: str, generation: int) -> None:
        if generation != self._generation:
            return
        player = "afplay" if sys.platform == "darwin" else shutil.which("ffplay")
        if player is None:
            return
        with tempfile.NamedTemporaryFile(suffix=suffix, delete=False) as handle:
            handle.write(audio)
            path = Path(handle.name)
        try:
            command = [player, str(path)] if player == "afplay" else [player, "-nodisp", "-autoexit", str(path)]
            self._proc = await asyncio.create_subprocess_exec(
                *command,
                stdout=asyncio.subprocess.DEVNULL,
                stderr=asyncio.subprocess.DEVNULL,
            )
            await self._proc.wait()
        finally:
            path.unlink(missing_ok=True)

    async def _openai(self, text: str, generation: int) -> None:
        try:
            key = resolve_api_key("OPENAI_API_KEY")
        except SecretError:
            await self._system(text, generation)
            return
        async with httpx.AsyncClient(timeout=60) as http:
            response = await http.post(
                "https://api.openai.com/v1/audio/speech",
                headers={"Authorization": f"Bearer {key}"},
                json={
                    "model": self.settings.openai_tts_model,
                    "voice": self.settings.openai_tts_voice,
                    "input": text[:4000],
                },
            )
        if response.status_code >= 400:
            await self._system(text, generation)
            return
        await self._play(response.content, ".mp3", generation)

    async def _eleven(self, text: str, generation: int) -> None:
        try:
            key = resolve_api_key("ELEVENLABS_API_KEY")
        except SecretError:
            await self._system(text, generation)
            return
        voice = self.settings.eleven_voice or "21m00Tcm4TlvDq8ikWAM"
        async with httpx.AsyncClient(timeout=60) as http:
            response = await http.post(
                f"https://api.elevenlabs.io/v1/text-to-speech/{voice}",
                headers={"xi-api-key": key, "accept": "audio/mpeg"},
                json={"text": text[:4000], "model_id": "eleven_multilingual_v2"},
            )
        if response.status_code >= 400:
            await self._system(text, generation)
            return
        await self._play(response.content, ".mp3", generation)

    async def _local(self, text: str, generation: int) -> None:
        url = self.settings.local_tts_url
        if not url:
            await self._system(text, generation)
            return
        async with httpx.AsyncClient(timeout=60) as http:
            response = await http.post(url, json={"text": text[:4000]})
        if response.status_code >= 400 or not response.content:
            await self._system(text, generation)
            return
        await self._play(response.content, ".wav", generation)

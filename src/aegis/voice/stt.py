"""Speech to text. On-device Apple recognition is done by the apps; this handles audio clips."""

from __future__ import annotations

import asyncio
import shutil
import tempfile
from pathlib import Path

import httpx

from aegis.config import Settings
from aegis.secrets import SecretError, resolve_api_key


class TranscriptionError(RuntimeError):
    pass


class Transcriber:
    def __init__(self, settings: Settings) -> None:
        self.settings = settings

    async def transcribe(self, audio: bytes, *, filename: str = "speech.wav") -> str:
        if not audio:
            raise TranscriptionError("No audio in the request.")
        choice = self.settings.stt
        errors: list[str] = []
        order = ["whisper", "parakeet", "openai"] if choice == "auto" else [choice]
        for backend in order:
            try:
                if backend == "whisper":
                    return await asyncio.to_thread(self._whisper, audio, filename)
                if backend == "parakeet":
                    return await self._http_audio(self.settings.parakeet_url, audio, filename, headers={})
                if backend == "openai":
                    key = resolve_api_key("OPENAI_API_KEY")
                    return await self._http_audio(
                        "https://api.openai.com/v1/audio/transcriptions",
                        audio,
                        filename,
                        headers={"Authorization": f"Bearer {key}"},
                        data={"model": "gpt-4o-mini-transcribe"},
                    )
                if backend == "apple":
                    raise TranscriptionError("Apple speech recognition runs in the macOS or iOS app.")
            except (TranscriptionError, SecretError, OSError) as exc:
                errors.append(f"{backend}: {exc}")
        detail = "; ".join(errors) or "no speech backend configured"
        raise TranscriptionError(
            "Could not transcribe audio. Use the macOS app (on-device recognition), "
            f"install faster-whisper, or set a cloud key. {detail}"
        )

    def _whisper(self, audio: bytes, filename: str) -> str:
        cli = shutil.which("whisper-cli") or shutil.which("whisper")
        if cli:
            return self._whisper_cli(cli, audio, filename)
        try:
            from faster_whisper import WhisperModel
        except ImportError as exc:
            raise TranscriptionError("faster-whisper is not installed.") from exc
        with tempfile.NamedTemporaryFile(suffix=Path(filename).suffix or ".wav", delete=False) as handle:
            handle.write(audio)
            path = handle.name
        try:
            model = WhisperModel(self.settings.whisper_model, device="auto", compute_type="int8")
            segments, _info = model.transcribe(path)
            text = " ".join(segment.text.strip() for segment in segments).strip()
        finally:
            Path(path).unlink(missing_ok=True)
        if not text:
            raise TranscriptionError("Whisper returned an empty transcript.")
        return text

    def _whisper_cli(self, cli: str, audio: bytes, filename: str) -> str:
        with tempfile.TemporaryDirectory(prefix="aegis-stt-") as directory:
            source = Path(directory) / filename
            source.write_bytes(audio)
            proc = __import__("subprocess").run(
                [cli, "-m", self.settings.whisper_model, "-otxt", "-of", str(source), str(source)],
                check=False,
                capture_output=True,
                text=True,
            )
            if proc.returncode != 0:
                raise TranscriptionError(proc.stderr.strip() or "whisper-cli failed")
            sidecar = source.with_suffix(source.suffix + ".txt")
            if sidecar.exists():
                return sidecar.read_text(encoding="utf-8").strip()
            return proc.stdout.strip()

    async def _http_audio(
        self,
        url: str,
        audio: bytes,
        filename: str,
        *,
        headers: dict[str, str],
        data: dict | None = None,
    ) -> str:
        if not url:
            raise TranscriptionError("No transcription URL configured.")
        files = {"file": (filename, audio, "application/octet-stream")}
        async with httpx.AsyncClient(timeout=90) as http:
            response = await http.post(url, headers=headers, files=files, data=data or {})
        if response.status_code >= 400:
            raise TranscriptionError(f"HTTP {response.status_code}")
        body = response.json()
        text = body.get("text") if isinstance(body, dict) else ""
        if not isinstance(text, str) or not text.strip():
            raise TranscriptionError("Transcription service returned no text.")
        return text.strip()

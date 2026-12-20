import asyncio
import io
import json

from aegis.http_api import HttpApi, _authorized
from aegis.hub import Hub
from aegis.mcp.server import McpServer, handle_message, read_message, write_message


class SilentLoop:
    last_reply = ""

    def interrupt(self):
        return None

    async def handle_text(self, text: str) -> str:
        self.last_reply = f"echo {text}"
        return self.last_reply


def test_http_requires_the_pairing_token():
    assert _authorized({"headers": {}, "json": {}}, "secret") is False
    assert _authorized({"headers": {"authorization": "Bearer secret"}, "json": {}}, "secret") is True

    settings = __import__("aegis.config", fromlist=["Settings"]).Settings(pairing_token="secret")
    hub = Hub()
    api = HttpApi(settings, SilentLoop(), hub)

    async def run():
        denied, _ = await api.handle({"method": "GET", "path": "/v1/status", "headers": {}, "json": None})
        allowed, body = await api.handle(
            {
                "method": "POST",
                "path": "/v1/utterance",
                "headers": {"authorization": "Bearer secret"},
                "json": {"text": "status"},
            }
        )
        return denied, allowed, body

    denied, allowed, body = asyncio.run(run())
    assert denied == 401
    assert allowed == 200
    assert body["reply"] == "echo status"


def test_mcp_framing_round_trip():
    buffer = io.BytesIO()
    write_message(buffer, {"jsonrpc": "2.0", "id": 1, "method": "tools/list"})
    buffer.seek(0)
    message = read_message(buffer)
    assert message["method"] == "tools/list"


def test_mcp_lists_tools_and_stops():
    hub = Hub()
    hub.mode = "dry_run"
    server = McpServer(SilentLoop(), hub)

    async def run():
        listed = await handle_message(
            server, {"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}
        )
        stopped = await handle_message(
            server, {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "aegis_stop"}}
        )
        return listed, stopped

    listed, stopped = asyncio.run(run())
    names = [tool["name"] for tool in listed["result"]["tools"]]
    assert "aegis_submit" in names
    assert "stopped" in stopped["result"]["content"][0]["text"]
    assert hub.stopped.is_set()
    assert json.loads(json.dumps(listed))["jsonrpc"] == "2.0"

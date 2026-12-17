"""Observability and transport for the pinned Lark SDK in this gateway only."""
from datetime import datetime, timezone
import json
import logging
import os
from pathlib import Path
import re
import tempfile
import threading
from urllib.parse import urlsplit

import requests

STATUS = Path("/opt/data/.labrelay-link.json")
LOCK = threading.RLock()
session_id = os.getenv("HOSTNAME", "")
state = "connecting"
bot_name = ""
ALLOWED_HOSTS = {"open.feishu.cn", "open.larksuite.com"}


def publish(new_state=None, name=None):
    global state, bot_name
    with LOCK:
        if new_state:
            state = new_state
        if name:
            bot_name = name
        payload = {"state":state, "container":session_id,
                   "observed":datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%S"),
                   "name":bot_name}
        tmp = None
        try:
            with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=STATUS.parent,
                                             prefix=".link-", delete=False) as f:
                tmp = Path(f.name)
                json.dump(payload, f, ensure_ascii=False)
            os.replace(tmp, STATUS)
        except OSError:
            if tmp is not None:
                try:
                    tmp.unlink(missing_ok=True)
                except OSError:
                    pass
        if new_state:
            print("LABRELAY_FEISHU_" + state.upper(), flush=True)


class LinkFilter(logging.Filter):
    # Lark's SDK logs this event only after await websockets.connect returned.
    # The outer "Connected in websocket mode" message merely starts a thread.
    def filter(self, record):
        if record.name != "Lark":
            return True
        msg = record.getMessage()
        if msg.startswith("connected to wss://"):
            publish("connected")
        elif msg.startswith(("disconnected to ", "connect failed", "trying to reconnect", "ping failed")):
            publish("disconnected")
        # Never put signed WebSocket URLs in the instance or Docker log.
        if "wss://" in msg:
            record.msg = re.sub(r"wss://\S+", "[Feishu WebSocket]", msg)
            record.args = ()
        return True


class Client:
    """Keep verified TLS connections warm. Do not replay outgoing messages."""
    def __init__(self, transport):
        self.base = transport
        self.session = requests.Session()
        self.lock = threading.Lock()

    def __getattr__(self, name):
        return getattr(self.base, name)

    def post(self, url, **kwargs):
        return self.request("POST", url, **kwargs)

    def request(self, method, url, **kwargs):
        parsed = urlsplit(url)
        if parsed.scheme != "https" or parsed.netloc not in ALLOWED_HOSTS:
            return self.base.request(method, url, **kwargs)
        # Only repeat a read, credential exchange or endpoint discovery. The
        # Feishu adapter controls retry and UUID deduplication for messages.
        path = parsed.path
        bootstrap = path in ("/callback/ws/endpoint", "/open-apis/auth/v3/tenant_access_token/internal",
                             "/open-apis/auth/v3/app_access_token/internal")
        attempts = 2 if bootstrap or method=="GET" else 1
        timeout = kwargs.get("timeout")
        if timeout is None or isinstance(timeout, (int, float)):
            limit = float(timeout or 30)
            kwargs["timeout"] = (min(limit, 3.5), min(limit, 8 if bootstrap else 25))
        elif isinstance(timeout, tuple) and len(timeout)==2:
            kwargs["timeout"] = (min(timeout[0] or 30, 3.5), min(timeout[1] or 30, 8 if bootstrap else 25))
        with self.lock:
            for attempt in range(attempts):
                self.session.cookies.clear()
                try:
                    response = self.session.request(method, url, **kwargs)
                    break
                except (requests.exceptions.ConnectionError, requests.exceptions.Timeout):
                    if attempt + 1 == attempts:
                        raise
            if path.rstrip("/") == "/open-apis/bot/v3/info" and response.status_code == 200:
                try:
                    bot = response.json().get("bot") or {}
                    name = bot.get("app_name") or bot.get("name")
                    if isinstance(name, str) and name.strip() and len(name) <= 100 and name.isprintable():
                        publish(name=name.strip())
                except (ValueError, AttributeError):
                    pass
            return response


def install():
    from lark_oapi.core.http import transport
    from lark_oapi.ws import client
    logger = logging.getLogger("Lark")
    with LOCK:
        if getattr(logger, "_labrelay_installed", False):
            return
        publish("connecting")
        logger.addFilter(LinkFilter())
        # Only replace the SDK module aliases. Do not alter global requests,
        # the model client, or the connection settings of other services.
        transport.requests = Client(transport.requests)
        if hasattr(client.requests, "_real"):
            client.requests._real = Client(client.requests._real)
        else:
            client.requests = Client(client.requests)
        logger._labrelay_installed = True

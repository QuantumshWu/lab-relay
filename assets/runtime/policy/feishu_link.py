"""Observability and transport for the pinned Lark SDK in this gateway only."""
from datetime import datetime, timezone
import asyncio
import contextlib
import contextvars
from http.cookiejar import DefaultCookiePolicy
import json
import logging
import os
from pathlib import Path
import re
import socket
import struct
import tempfile
import threading
from urllib.parse import urlsplit

import requests
from requests.adapters import HTTPAdapter
from urllib3.connection import HTTPConnection
from urllib3.util.retry import Retry

if __package__:
    from . import delivery
else:
    import delivery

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


class Pool(HTTPAdapter):
    def init_poolmanager(self, *args, **kwargs):
        super().init_poolmanager(*args, socket_options=[*HTTPConnection.default_socket_options,
            (socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))], **kwargs)


class Client:
    """One pool of verified TLS connections for this gateway. Requests run side by side, so a slow one delays nobody.

    What never reached Feishu is sent again, whatever it is. What may have arrived is only repeated here when doing it
    twice is the same as doing it once. A new message is repeated by the adapter, under an id that Feishu uses against
    doubles, and an upload by delivery.py.
    """
    def __init__(self, transport):
        self.base = transport
        self.session = requests.Session()
        self.session.cookies.set_policy(DefaultCookiePolicy(allowed_domains=[]))
        # read=False: once a request is on its way, the rules below decide.
        # A request that is given up is dropped at once, with all that the system has not sent of it yet.
        self.session.mount("https://", Pool(pool_maxsize=16, max_retries=Retry(
            total=2, connect=2, read=False, redirect=0, status=0, other=0, allowed_methods=None, backoff_factor=.2)))

    def __getattr__(self, name):
        return getattr(self.base, name)

    def post(self, url, **kwargs):
        return self.request("POST", url, **kwargs)

    def request(self, method, url, **kwargs):
        parsed = urlsplit(url)
        if parsed.scheme != "https" or parsed.netloc not in ALLOWED_HOSTS:
            return self.base.request(method, url, **kwargs)
        path = parsed.path
        bootstrap = path in ("/callback/ws/endpoint", "/open-apis/auth/v3/tenant_access_token/internal",
                             "/open-apis/auth/v3/app_access_token/internal")
        brief = BRIEF.get()
        attempts = 1 if brief else 2 if bootstrap or method != "POST" else 1
        if brief or "/reactions" in path:
            kwargs["timeout"] = (2, 4)
        else:
            timeout = kwargs.get("timeout")
            connect, read = timeout if isinstance(timeout, tuple) and len(timeout) == 2 else (timeout, timeout)
            kwargs["timeout"] = (min(connect or 30, 3.5), min(read or 30, 8 if bootstrap else 25))
        for attempt in range(attempts):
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


BRIEF = contextvars.ContextVar("labrelay_brief", default=False)


@contextlib.contextmanager
def brief():
    """For a status that the next one replaces within a second. Never for anything a person waits for: whatever starts
    inside, a task or a thread, keeps this limit for good."""
    cookie = BRIEF.set(True)
    try:
        yield
    finally:
        BRIEF.reset(cookie)


BACKGROUND = set()


def spawn(coro):
    task = asyncio.create_task(coro)
    BACKGROUND.add(task)
    task.add_done_callback(BACKGROUND.discard)
    return task


async def progress(adapter, event, done):
    turn=delivery.find({"chat_id":event.source.chat_id,"message_id":event.message_id,"user_id":event.source.user_id})
    if not turn:return
    try:
        await delivery.tick(adapter,turn,done)
        # The final send can take longer than the status interval. Its ledger
        # remains active until the processing hook resolves this exact turn.
        if not done.done():
            await asyncio.shield(done)
    finally:
        outcome=done.result() if done.done() and not done.cancelled() else "CANCELLED"
        await delivery.finish(adapter,event,outcome,expected=turn)


async def settle(adapter, event, done, outcome):
    """A queued message reports a failure just before the text that explains it. Leave its card open for that text."""
    turn = delivery.find({"chat_id":event.source.chat_id,"message_id":event.message_id,"user_id":event.source.user_id})
    for _ in range(40):
        if outcome == "SUCCESS" or not turn or not turn.waits or turn.first.finishing:
            break
        await asyncio.sleep(.25)
    if not done.done():
        done.set_result(outcome)


async def processing(adapter, hook, event, outcome=None):
    try:
        await take_on(adapter, hook, event, outcome)
    finally:
        known = getattr(event, "_labtwin_known", None)
        if known and hook == "on_processing_start":
            known.set()


async def take_on(adapter, hook, event, outcome):
    mid = getattr(event, "message_id", None)
    if not mid:
        return
    pending = adapter.__dict__.setdefault("_labrelay_feedback", {})
    if hook == "on_processing_complete":
        done = pending.pop(mid, None)
        if done is not None and not done.done():
            spawn(settle(adapter, event, done, getattr(outcome, "name", "") or str(outcome or "")))
        return
    source = event.source
    if __package__:from .audience import permitted
    else:from audience import permitted
    if mid in pending or getattr(source,"is_bot",False) or not permitted(
            source.user_id,source.chat_id,getattr(source,"chat_type","")):
        return
    # The official adapter has already checked @mentions. Exclude synthetic
    # events such as card clicks and incoming emoji notifications as well.
    raw = getattr(getattr(event.raw_message, "event", None), "message", None)
    if getattr(raw, "message_id", None) != mid:
        return
    if getattr(raw,"chat_type",None) == "group" and not adapter._mentions_self(raw):
        return
    if len(pending) >= 256:
        return
    done = pending[mid] = asyncio.get_running_loop().create_future()
    turn=delivery.begin(event)
    async def expire():
        """Hermes always says when it is done. If it ever does not, the card must not stay busy for good. A long task may
        take as long as it likes."""
        while not done.done():
            await asyncio.wait([done], timeout=600)
            if delivery.idle(turn) > 5400 and not done.done():
                pending.pop(mid, None)
                done.set_result("TIMEOUT")
    spawn(expire())
    if __package__ and hasattr(adapter,"_event_session_key"):
        turn.adapter=adapter
        turn.session=adapter._event_session_key(event)
        from . import live
        live.install_model_headers()
    spawn(progress(adapter, event, done))


def install_feedback():
    # Feishu can be discovered after this plugin. Dispatch on the actual
    # adapter at hook time, leaving every other adapter and hook unchanged.
    from gateway.platforms.base import BasePlatformAdapter
    original = BasePlatformAdapter._run_processing_hook
    if getattr(original, "_labrelay", False):
        return

    async def dispatch(self, hook_name, *args, **kwargs):
        if (type(self).__name__ == "FeishuAdapter" and
                hook_name in ("on_processing_start", "on_processing_complete")):
            try:
                await processing(self, hook_name, *args, **kwargs)
            except Exception:
                logging.getLogger(__name__).debug("Optional Feishu feedback unavailable")
            return
        return await original(self, hook_name, *args, **kwargs)
    dispatch._labrelay = True
    BasePlatformAdapter._run_processing_hook = dispatch


def install():
    from .audience import install_gateway
    install_gateway()
    from .inbox import install_recovery
    install_recovery()
    from agent import repetition_guard
    # Hermes takes a long answer that repeats itself for the loop of a weak model, and throws it away. It can be a table that somebody wants.
    repetition_guard.is_repetition_dominated=lambda text:False
    from lark_oapi.core.http import transport
    from lark_oapi.ws import client
    install_feedback()
    from .feishu_actions import install_adapter
    from gateway.platforms.base import BasePlatformAdapter
    # The gateway can discover either plugin first. Bind to the exact adapter
    # class as it is constructed, before the SDK accepts any events.
    original=BasePlatformAdapter.__init__
    if not getattr(original,"_labrelay_office",False):
        def init(self,*args,**kwargs):
            if type(self).__name__=="FeishuAdapter":install_adapter(type(self))
            original(self,*args,**kwargs)
        init._labrelay_office=True
        BasePlatformAdapter.__init__=init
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

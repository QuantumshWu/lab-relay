"""Observability and transport for the pinned Lark SDK in this gateway only."""
from collections import deque
from datetime import datetime, timezone
import asyncio
import contextvars
import json
import logging
import os
from pathlib import Path
import re
import tempfile
import threading
from urllib.parse import urlsplit

import requests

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


class Client:
    """Keep verified TLS connections warm. Do not replay outgoing messages."""
    def __init__(self, transport):
        self.base = transport
        self.session = requests.Session()
        self.lock = threading.Lock()
        self.feedback = requests.Session()
        self.feedback_lock = threading.Lock()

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
        side = FEEDBACK.get() or "/reactions" in path
        session = self.feedback if side else self.session
        if side:
            attempts = 1
            kwargs["timeout"] = (2, 4)
        with self.feedback_lock if side else self.lock:
            for attempt in range(attempts):
                session.cookies.clear()
                try:
                    response = session.request(method, url, **kwargs)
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


FEEDBACK = contextvars.ContextVar("labrelay_feedback", default=False)
BACKGROUND = set()


def spawn(coro):
    task = asyncio.create_task(coro)
    BACKGROUND.add(task)
    task.add_done_callback(BACKGROUND.discard)
    return task


async def feedback(adapter, event, done):
    # Use the pinned plugin's own SDK types and tenant. Never block a turn
    # behind the reaction or race deletion against an unfinished create.
    FEEDBACK.set(True)
    mid = event.message_id
    try:
        reaction = await adapter._add_reaction(mid, "Typing")
    except Exception:
        reaction = None
    try:
        outcome = await asyncio.wait_for(asyncio.shield(done), 7200)
    except asyncio.TimeoutError:
        outcome = "TIMEOUT"
    try:
        if reaction:
            await adapter._remove_reaction(mid, reaction)
        if outcome == "FAILURE":
            await adapter._add_reaction(mid, "CrossMark")
    except Exception:
        pass


async def progress(adapter, event, done):
    FEEDBACK.set(True)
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


UNASKED = deque(maxlen=512)  # Messages of a group that did not mention the robot.


def replayed(event):
    """A message that Hermes takes from its queue again after a restart. It comes back without the data of Feishu."""
    text = str(getattr(event, "text", "") or "")
    return (not getattr(event, "internal", False) and str(event.message_id).startswith("om_") and
            event.message_id not in UNASKED and bool(text) and not text.startswith(("/", "!", "reaction:")))


async def settle(adapter, event, done, outcome):
    """A queued message reports a failure just before the text that explains it. Leave its card open for that text."""
    turn = delivery.find({"chat_id":event.source.chat_id,"message_id":event.message_id,"user_id":event.source.user_id})
    for _ in range(40):
        if outcome == "SUCCESS" or not turn or not turn.waits or turn.result:
            break
        await asyncio.sleep(.25)
    if not done.done():
        done.set_result(outcome)


async def processing(adapter, hook, event, outcome=None):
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
    if not (getattr(raw, "message_id", None) == mid if raw else replayed(event)):
        return
    if raw and getattr(raw,"chat_type",None) == "group" and not adapter._mentions_self(raw):
        UNASKED.append(mid)
        return
    if len(pending) >= 256:
        return
    done = pending[mid] = asyncio.get_running_loop().create_future()
    def expire():
        if pending.get(mid) is done:
            pending.pop(mid)
            done.set_result("TIMEOUT")
    timer = asyncio.get_running_loop().call_later(7200, expire)
    done.add_done_callback(lambda _: timer.cancel())
    turn=delivery.begin(event)
    if __package__ and hasattr(adapter,"_event_session_key"):
        turn.adapter=adapter
        turn.session=adapter._event_session_key(event)
        from . import live
        live.install_model_headers()
    spawn(feedback(adapter, event, done))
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

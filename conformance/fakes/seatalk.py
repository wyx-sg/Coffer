"""Fake SeaTalk Open API + control channel for the generated fake SDK stub."""

from __future__ import annotations

import json
import re
import time
from collections import defaultdict, deque
from dataclasses import dataclass, field
from typing import Any

from .server_base import LocalHttpServer, RecordedRequest, json_response

_MENTION_RE = re.compile(r'<mention-tag target="seatalk://user\?id=([^"]+)"/>')


@dataclass
class RecordedSentMessage:
    message_id: str
    chat_kind: str
    chat_id: str
    employee_code: str
    group_id: str
    thread_id: str
    text: str
    mentions: list[str] = field(default_factory=list)
    raw_message: dict[str, Any] = field(default_factory=dict)

    @property
    def raw(self) -> dict[str, Any]:
        return self.raw_message


def _extract_text(message: dict[str, Any]) -> str:
    tag = str(message.get("tag", ""))
    if tag == "text":
        body = message.get("text") or {}
        return str(body.get("content") or body.get("plain_text") or "")
    if tag == "interactive_message":
        card = message.get("interactive_message") or {}
        parts: list[str] = []
        for element in card.get("elements") or []:
            if not isinstance(element, dict):
                continue
            kind = element.get("element_type")
            if kind == "title":
                parts.append(str((element.get("title") or {}).get("text", "")))
            elif kind == "description":
                parts.append(str((element.get("description") or {}).get("text", "")))
        return "\n".join(part for part in parts if part)
    return ""


class FakeSeaTalkServer(LocalHttpServer):
    def __init__(self, *, app_id: str = "app-1", app_secret: str = "app-secret") -> None:
        self.app_id = app_id
        self.app_secret = app_secret
        self.valid_tokens: set[str] = set()
        self._token_counter = 0
        self._message_counter = 0
        self._event_counter = 0
        self._callback_counter = 0
        self.token_credentials: list[dict[str, str]] = []
        self.sent_messages: list[RecordedSentMessage] = []
        self.updated_cards: list[dict[str, Any]] = []
        self.typing_events: list[dict[str, Any]] = []
        self.file_downloads: list[str] = []
        self.files: dict[str, bytes] = {}
        self.messages_by_id: dict[str, dict[str, Any]] = {}
        self.threads: dict[tuple[str, str, str], list[dict[str, Any]]] = {}
        self.thread_requests: list[dict[str, Any]] = []
        self.expired_cards: set[str] = set()
        self.large_groups: set[str] = set()
        self.inbound_events: list[dict[str, Any]] = []
        self.delivered_callback_ids: list[str] = []
        self._controls: deque[dict[str, Any]] = deque()
        self._fail_next: dict[str, deque[tuple[int, dict[str, Any]]]] = defaultdict(deque)
        self._connect_requests: list[dict[str, Any]] = []
        super().__init__()

    # -- injectable controls --------------------------------------------------

    def inject_dm(
        self,
        employee_code: str = "u-alice",
        text: str = "hello",
        thread_id: str = "",
        message_id: str | None = None,
    ) -> dict[str, Any]:
        mid = message_id or self._next_message_id("dm")
        message = {
            "message_id": mid,
            "thread_id": thread_id,
            "tag": "text",
            "text": {"content": text},
        }
        event = {
            "employee_code": employee_code,
            "email": f"{employee_code}@example.com",
            "message": message,
        }
        if thread_id:
            self._remember_thread("direct", employee_code, thread_id, message, employee_code)
        return self._push_event("message_from_bot_subscriber", event, mid)

    def inject_group_message(
        self,
        group_id: str = "g-team",
        sender_id: str = "u-alice",
        text: str = "check this",
        mentioned: bool = True,
        thread_id: str = "t-1",
        message_id: str | None = None,
    ) -> dict[str, Any]:
        mid = message_id or self._next_message_id("gm")
        mentioned_list = [{"username": "Bot", "seatalk_id": "bot-1"}] if mentioned else []
        message = {
            "message_id": mid,
            "thread_id": thread_id,
            "sender": {
                "seatalk_id": f"st-{sender_id}",
                "employee_code": sender_id,
                "email": f"{sender_id}@example.com",
                "sender_type": 1,
            },
            "tag": "text",
            "text": {"plain_text": text, "content": text, "mentioned_list": mentioned_list},
        }
        event = {"group_id": group_id, "message": message}
        if thread_id:
            self._remember_thread("group", group_id, thread_id, message, sender_id)
        return self._push_event("new_mentioned_message_received_from_group_chat", event, mid)

    def inject_forwarded(
        self,
        employee_code: str = "emp-1",
        texts: tuple[str, ...] = ("forwarded one", "forwarded two"),
        message_id: str | None = None,
    ) -> dict[str, Any]:
        mid = message_id or self._next_message_id("dm")
        content = []
        for idx, text in enumerate(texts):
            content.append(
                {
                    "tag": "text",
                    "message_id": f"fwd-{mid}-{idx}",
                    "message_sent_time": int(time.time()),
                    "sender": {"email": f"fwd{idx}@example.com", "sender_type": 1},
                    "text": {"content": text},
                }
            )
        message: dict[str, Any] = {
            "message_id": mid,
            "tag": "combined_forwarded_chat_history",
            "combined_forwarded_chat_history": {"content": content},
        }
        event = {
            "employee_code": employee_code,
            "email": f"{employee_code}@example.com",
            "message": message,
        }
        return self._push_event("message_from_bot_subscriber", event, mid)

    def inject_quote(
        self,
        chat_id: str = "emp-1",
        quoted_message_id: str = "m-orig",
        quoted_text: str = "original",
        text: str = "explain this",
        *,
        thread_id: str = "",
    ) -> dict[str, Any]:
        quoted = {
            "message_id": quoted_message_id,
            "message_sent_time": int(time.time()) - 60,
            "sender": {"email": "quoted@example.com", "sender_type": 1},
            "tag": "text",
            "text": {"content": quoted_text},
        }
        self.messages_by_id.setdefault(quoted_message_id, quoted)
        mid = self._next_message_id("dm")
        message = {
            "message_id": mid,
            "thread_id": thread_id,
            "quoted_message_id": quoted_message_id,
            "tag": "text",
            "text": {"content": text},
        }
        event = {
            "employee_code": chat_id,
            "email": f"{chat_id}@example.com",
            "message": message,
        }
        return self._push_event("message_from_bot_subscriber", event, mid)

    def inject_media(
        self,
        chat_id: str = "emp-1",
        kind: str = "image",
        content: bytes = b"fakemedia",
        filename: str = "a.png",
        *,
        thread_id: str = "",
        message_id: str | None = None,
    ) -> dict[str, Any]:
        self._message_counter += 1
        file_id = f"file-{self._message_counter}"
        self.files[file_id] = content
        url = f"{self.base_url}/messaging/v2/file/{file_id}"
        mid = message_id or self._next_message_id("dm")
        tag = kind if kind in ("image", "file") else "file"
        if tag == "image":
            message: dict[str, Any] = {"tag": "image", "image": {"content": url}}
        else:
            message = {"tag": "file", "file": {"filename": filename, "content": url}}
        message["message_id"] = mid
        if thread_id:
            message["thread_id"] = thread_id
        event = {
            "employee_code": chat_id,
            "email": f"{chat_id}@example.com",
            "message": message,
        }
        return self._push_event("message_from_bot_subscriber", event, mid)

    def inject_button_callback(
        self,
        chat_id: str = "emp-1",
        message_id: str = "msg-1",
        callback_value: str = "opt_a",
        thread_id: str = "t-1",
        *,
        group_id: str = "",
        sender_id: str = "",
    ) -> dict[str, Any]:
        if group_id:
            event: dict[str, Any] = {
                "group_id": group_id,
                "thread_id": thread_id,
                "sender": {
                    "employee_code": sender_id or chat_id,
                    "email": f"{sender_id or chat_id}@example.com",
                },
                "value": callback_value,
                "message_id": message_id,
            }
        else:
            event = {
                "employee_code": chat_id,
                "thread_id": thread_id,
                "value": callback_value,
                "message_id": message_id,
            }
        return self._push_event("interactive_message_click", event, message_id)

    def inject_lifecycle(self, event_type: str, event: dict[str, Any]) -> dict[str, Any]:
        return self._push_event(event_type, event, None)

    def inject_thread_message(
        self,
        chat_kind: str,
        chat_id: str,
        thread_id: str,
        *,
        text: str,
        sender_email: str = "sender@example.com",
        message_id: str | None = None,
        sent_time: int | None = None,
    ) -> dict[str, Any]:
        self._message_counter += 1
        mid = message_id or f"tm-{self._message_counter}"
        message: dict[str, Any] = {
            "message_id": mid,
            "message_sent_time": sent_time if sent_time is not None else int(time.time()),
            "sender": {"email": sender_email, "sender_type": 1},
            "tag": "text",
            "text": {"content": text, "plain_text": text},
        }
        key = (chat_kind, chat_id, thread_id)
        self.threads.setdefault(key, []).append(message)
        self.messages_by_id[mid] = message
        self.notify_state()
        return message

    def expire_card(self, message_id: str) -> None:
        self.expired_cards.add(message_id)

    def set_large_group(self, group_id: str) -> None:
        self.large_groups.add(group_id)

    def invalidate_current_token(self) -> None:
        with self.state_cond:
            self.valid_tokens.clear()
            self.state_cond.notify_all()

    def fail_next(
        self,
        path: str,
        status: int = 429,
        body: dict[str, Any] | None = None,
    ) -> None:
        payload = body if body is not None else {"code": status, "message": "rate limited"}
        with self.state_cond:
            self._fail_next[path].append((status, payload))
            self.state_cond.notify_all()

    def inject_kick(self, reason: str = "another connection registered") -> None:
        with self.state_cond:
            self._controls.append({"type": "kick", "reason": reason})
            self.state_cond.notify_all()

    def drop_connection(self, reason: str = "network reset") -> None:
        with self.state_cond:
            self._controls.append({"type": "drop", "reason": reason})
            self.state_cond.notify_all()

    def wait_for_sent(self, predicate: Any, timeout: float = 10.0) -> RecordedSentMessage:
        def find() -> RecordedSentMessage | None:
            for message in self.sent_messages:
                if predicate(message):
                    return message
            return None

        try:
            return self.wait_for_state(find, timeout=timeout, description="seatalk send")
        except TimeoutError as exc:
            raise TimeoutError(f"{exc}; sent={self.sent_messages!r}") from exc

    # -- internal helpers -----------------------------------------------------

    def _next_message_id(self, prefix: str) -> str:
        self._message_counter += 1
        return f"{prefix}-{self._message_counter}"

    def _remember_thread(
        self,
        chat_kind: str,
        chat_id: str,
        thread_id: str,
        message: dict[str, Any],
        sender_id: str,
    ) -> None:
        mid = str(message.get("message_id", ""))
        stored = {
            "message_id": mid,
            "message_sent_time": int(time.time()),
            "sender": {"email": f"{sender_id}@example.com", "employee_code": sender_id, "sender_type": 1},
            "tag": message.get("tag", "text"),
            "text": message.get("text") or {},
        }
        self.threads.setdefault((chat_kind, chat_id, thread_id), []).append(stored)
        self.messages_by_id[mid] = stored

    def _push_event(self, event_type: str, event: dict[str, Any], message_id: str | None) -> dict[str, Any]:
        self._event_counter += 1
        self._callback_counter += 1
        envelope: dict[str, Any] = {
            "event_id": f"evt-{self._event_counter}",
            "event_type": event_type,
            "timestamp": int(time.time()),
            "app_id": self.app_id,
            "event": event,
        }
        if message_id:
            self.messages_by_id.setdefault(
                message_id,
                {
                    "message_id": message_id,
                    "message_sent_time": int(time.time()),
                    "sender": {"email": "user@example.com", "sender_type": 1},
                    "tag": "text",
                    "text": {"content": str((event.get("message") or {}).get("text", {}).get("content", ""))},
                },
            )
        control = {
            "type": "event",
            "data": envelope,
            "callback_id": f"cb-{self._callback_counter}",
        }
        with self.state_cond:
            self.inbound_events.append(envelope)
            self._controls.append(control)
            self.state_cond.notify_all()
        return envelope

    # -- HTTP dispatch --------------------------------------------------------

    def _authorized(self, request: RecordedRequest) -> bool:
        auth = request.header("authorization")
        if not auth.startswith("Bearer "):
            return False
        return auth.removeprefix("Bearer ").strip() in self.valid_tokens

    def dispatch(self, request: RecordedRequest) -> Any:
        path = request.path
        if path == "/_control/next_event":
            return self._control_next_event(request)
        if path == "/_control/ack":
            body = request.body_json if isinstance(request.body_json, dict) else {}
            callback_id = str(body.get("callback_id") or "")
            with self.state_cond:
                if callback_id:
                    self.delivered_callback_ids.append(callback_id)
                self.state_cond.notify_all()
            return json_response({"ok": True})
        if path == "/_control/connect":
            body = request.body_json if isinstance(request.body_json, dict) else {}
            with self.state_cond:
                self._connect_requests.append(body)
                self.state_cond.notify_all()
            return json_response({"type": "ok"})
        if path == "/_control/close":
            return json_response({"ok": True})

        with self.state_cond:
            queue = self._fail_next.get(path)
            if queue:
                status, body = queue.popleft()
                return json_response(body, status=status)

        if request.method == "POST" and path == "/auth/app_access_token":
            return self._auth_token(request)

        if path.startswith("/messaging/v2/file/") and request.method == "GET":
            if not self._authorized(request):
                return json_response({"code": 100, "message": "invalid token"}, status=401)
            file_id = path.removeprefix("/messaging/v2/file/")
            data = self.files.get(file_id)
            if data is None:
                return json_response({"code": 102, "message": "file not found"}, status=404)
            self.file_downloads.append(file_id)
            return 200, {"Content-Type": "application/octet-stream"}, data

        if not self._authorized(request):
            return json_response({"code": 100, "message": "invalid or expired token"})

        body = request.body_json if isinstance(request.body_json, dict) else {}
        if request.method == "POST":
            if path == "/messaging/v2/single_chat":
                return self._send_chat(body, chat_kind="direct")
            if path == "/messaging/v2/group_chat":
                return self._send_chat(body, chat_kind="group")
            if path == "/messaging/v2/update":
                return self._update_message(body)
            if path == "/messaging/v2/single_chat_typing":
                self.typing_events.append({"chat_kind": "direct", **body})
                self.notify_state()
                return json_response({"code": 0})
            if path == "/messaging/v2/group_chat_typing":
                self.typing_events.append({"chat_kind": "group", **body})
                self.notify_state()
                if str(body.get("group_id", "")) in self.large_groups:
                    return json_response({"code": 7003, "message": "group chat too large"})
                return json_response({"code": 0})

        if path in (
            "/messaging/v2/group_chat/get_thread_by_thread_id",
            "/messaging/v2/single_chat/get_thread_by_thread_id",
        ) and request.method in ("GET", "POST"):
            return self._thread_read(path, body if request.method == "POST" else request.query)
        if path == "/messaging/v2/get_message_by_message_id" and request.method in ("GET", "POST"):
            params = body if request.method == "POST" else request.query
            message_id = str(params.get("message_id") or "")
            stored = self.messages_by_id.get(message_id)
            if stored is None:
                return json_response({"code": 102, "message": "message not found"})
            return json_response({**stored, "code": 0})
        return json_response({"code": 404, "message": "not found"}, status=404)

    def _control_next_event(self, request: RecordedRequest) -> Any:
        try:
            timeout = min(float(request.query.get("timeout") or 0), 2.0)
        except (TypeError, ValueError):
            timeout = 0.0
        deadline = time.monotonic() + max(timeout, 0.0)
        with self.state_cond:
            while True:
                if self._controls:
                    return json_response(self._controls.popleft())
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    return json_response({"type": "none"})
                self.state_cond.wait(timeout=remaining)

    def _auth_token(self, request: RecordedRequest) -> Any:
        body = request.body_json if isinstance(request.body_json, dict) else {}
        app_id = str(body.get("app_id") or "")
        app_secret = str(body.get("app_secret") or "")
        self.token_credentials.append({"app_id": app_id, "app_secret": app_secret})
        if app_secret.startswith("bad"):
            return json_response({"code": 101, "message": "invalid app secret"})
        with self.state_cond:
            self._token_counter += 1
            token = f"tok-{self._token_counter}"
            self.valid_tokens.add(token)
            self.state_cond.notify_all()
        return json_response({"code": 0, "app_access_token": token, "expire": 7200})

    def _send_chat(self, body: dict[str, Any], *, chat_kind: str) -> Any:
        message = body.get("message") if isinstance(body.get("message"), dict) else {}
        text = _extract_text(message)
        if str(message.get("tag", "")) == "text" and len(text.encode("utf-8")) > 4096:
            return json_response({"code": 102, "message": "text content exceeds 4096 bytes"})
        if chat_kind == "group":
            chat_id = str(body.get("group_id") or "")
            employee_code = ""
            group_id = chat_id
        else:
            chat_id = str(body.get("employee_code") or "")
            employee_code = chat_id
            group_id = ""
        self._message_counter += 1
        message_id = f"m{self._message_counter}"
        thread_id = str(message.get("thread_id") or "")
        record = RecordedSentMessage(
            message_id=message_id,
            chat_kind=chat_kind,
            chat_id=chat_id,
            employee_code=employee_code,
            group_id=group_id,
            thread_id=thread_id,
            text=text,
            mentions=_MENTION_RE.findall(text),
            raw_message=message,
        )
        with self.state_cond:
            self.sent_messages.append(record)
            self.messages_by_id[message_id] = {
                "message_id": message_id,
                "message_sent_time": int(time.time()),
                "sender": {"sender_type": 2, "email": "bot", "seatalk_id": "bot-1"},
                "tag": message.get("tag", "text"),
                "text": {"content": text},
            }
            self.state_cond.notify_all()
        return json_response({"code": 0, "message_id": message_id})

    def _update_message(self, body: dict[str, Any]) -> Any:
        message_id = str(body.get("message_id") or "")
        message = body.get("message") if isinstance(body.get("message"), dict) else {}
        if message_id in self.expired_cards:
            return json_response({"code": 102, "message": "card expired"})
        if message_id not in self.messages_by_id:
            return json_response({"code": 102, "message": "message not found"})
        text = _extract_text(message)
        with self.state_cond:
            self.updated_cards.append({"message_id": message_id, "message": message, "text": text})
            self.messages_by_id[message_id]["message"] = message
            self.state_cond.notify_all()
        return json_response({"code": 0})

    def _thread_read(self, path: str, params: dict[str, Any]) -> Any:
        chat_kind = "group" if "group_chat" in path else "direct"
        chat_id = str(params.get("group_id") or params.get("employee_code") or "")
        thread_id = str(params.get("thread_id") or "")
        try:
            page_size = int(params.get("page_size") or 100)
        except (TypeError, ValueError):
            page_size = 100
        self.thread_requests.append({"path": path, **{k: str(v) for k, v in params.items()}})
        if page_size > 100:
            return json_response({"code": 102, "message": "page_size must be <= 100"})
        messages = self.threads.get((chat_kind, chat_id, thread_id), [])
        try:
            start = int(params.get("cursor") or 0)
        except (TypeError, ValueError):
            start = 0
        page = messages[start : start + page_size]
        next_cursor = str(start + page_size) if start + page_size < len(messages) else ""
        return json_response({"code": 0, "thread_messages": page, "next_cursor": next_cursor})

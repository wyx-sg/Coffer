"""Fake Telegram Bot API: long-poll getUpdates, commands, forum topics, callbacks,
message edits/delete, media files, and injectable failures."""

from __future__ import annotations

import re
import time
from collections import defaultdict, deque
from typing import Any

from .server_base import LocalHttpServer, RecordedRequest, json_response


class FakeTelegramServer(LocalHttpServer):
    def __init__(
        self,
        *,
        token: str = "123456:TEST-TOKEN",
        bot_username: str = "coffer_test_bot",
        bot_id: int = 123456,
    ) -> None:
        self.token = token
        self.bot_username = bot_username
        self.bot_id = bot_id
        self.threaded_mode_enabled = True
        self._updates: list[dict[str, Any]] = []
        self._next_update_id = 0
        self._next_message_id = 0
        self._next_topic_id = 100
        self.sent_messages: list[dict[str, Any]] = []
        self.edited_messages: list[dict[str, Any]] = []
        self.deleted_messages: list[dict[str, Any]] = []
        self.callback_acks: list[dict[str, Any]] = []
        self.chat_actions: list[dict[str, Any]] = []
        self.reactions: list[dict[str, Any]] = []
        self.registered_commands: list[dict[str, Any]] = []
        self.created_topics: list[dict[str, Any]] = []
        self.uploads: list[dict[str, Any]] = []
        self.files: dict[str, dict[str, Any]] = {}
        self.files_by_path: dict[str, bytes] = {}
        self._fail_next: dict[str, deque[tuple[int, dict[str, Any]]]] = defaultdict(deque)
        super().__init__()

    # -- injectable state -----------------------------------------------------

    def _append_update(self, update: dict[str, Any]) -> int:
        with self.state_cond:
            self._next_update_id += 1
            update["update_id"] = self._next_update_id
            self._updates.append(update)
            self.state_cond.notify_all()
            return self._next_update_id

    def _new_message_id(self) -> int:
        self._next_message_id += 1
        return self._next_message_id

    def inject_message(
        self,
        chat_id: int | str = 1001,
        text: str = "hello",
        *,
        message_id: int | None = None,
        user_id: int = 1001,
        username: str = "alice",
        chat_type: str = "private",
        thread_id: int | None = None,
        entities: list[dict[str, Any]] | None = None,
        reply_to: int | None = None,
        reply_to_text: str | None = None,
        forwarded: bool = False,
    ) -> dict[str, Any]:
        message: dict[str, Any] = {
            "message_id": message_id if message_id is not None else self._new_message_id(),
            "from": {"id": user_id, "is_bot": False, "first_name": username, "username": username},
            "chat": {"id": chat_id, "type": chat_type},
            "date": int(time.time()),
            "text": text,
        }
        if thread_id is not None:
            message["message_thread_id"] = thread_id
        if entities:
            message["entities"] = entities
        if reply_to is not None or reply_to_text is not None:
            reply: dict[str, Any] = {
                "message_id": reply_to if reply_to is not None else self._new_message_id(),
                "chat": {"id": chat_id},
                "from": {"id": 9999, "is_bot": False, "username": "someone"},
            }
            if reply_to_text is not None:
                reply["text"] = reply_to_text
            message["reply_to_message"] = reply
        if forwarded:
            message["forward_origin"] = {"type": "user", "date": int(time.time())}
        self._append_update({"message": message})
        return message

    def inject_group_message(
        self,
        chat_id: int | str = -1001,
        text: str = "hello",
        *,
        sender_id: int = 2002,
        username: str = "bob",
        message_id: int | None = None,
        thread_id: int | None = None,
        entities: list[dict[str, Any]] | None = None,
    ) -> dict[str, Any]:
        if entities is None and self.bot_username in text:
            mention = f"@{self.bot_username}"
            offset = text.find(mention)
            entities = [{"type": "mention", "offset": offset, "length": len(mention)}]
        return self.inject_message(
            chat_id,
            text,
            message_id=message_id,
            user_id=sender_id,
            username=username,
            chat_type="supergroup",
            thread_id=thread_id,
            entities=entities,
        )

    def _inject_media_message(
        self,
        chat_id: int | str,
        media: dict[str, Any],
        *,
        user_id: int = 1001,
        username: str = "alice",
        chat_type: str = "private",
        thread_id: int | None = None,
        caption: str | None = None,
    ) -> dict[str, Any]:
        message: dict[str, Any] = {
            "message_id": self._new_message_id(),
            "from": {"id": user_id, "is_bot": False, "username": username},
            "chat": {"id": chat_id, "type": chat_type},
            "date": int(time.time()),
            **media,
        }
        if caption is not None:
            message["caption"] = caption
        if thread_id is not None:
            message["message_thread_id"] = thread_id
        self._append_update({"message": message})
        return message

    def inject_photo(
        self,
        chat_id: int | str = 1001,
        *,
        file_id: str = "photo-1",
        caption: str | None = None,
        user_id: int = 1001,
        chat_type: str = "private",
        thread_id: int | None = None,
    ) -> dict[str, Any]:
        return self._inject_media_message(
            chat_id,
            {"photo": [{"file_id": file_id, "file_unique_id": f"u-{file_id}", "width": 1, "height": 1}]},
            user_id=user_id,
            chat_type=chat_type,
            thread_id=thread_id,
            caption=caption,
        )

    def inject_document(
        self,
        chat_id: int | str = 1001,
        *,
        file_id: str = "doc-1",
        filename: str = "report.pdf",
        mime_type: str = "application/pdf",
        caption: str | None = None,
        user_id: int = 1001,
        chat_type: str = "private",
        thread_id: int | None = None,
    ) -> dict[str, Any]:
        return self._inject_media_message(
            chat_id,
            {"document": {"file_id": file_id, "file_unique_id": f"u-{file_id}", "file_name": filename, "mime_type": mime_type}},
            user_id=user_id,
            chat_type=chat_type,
            thread_id=thread_id,
            caption=caption,
        )

    def inject_voice(
        self,
        chat_id: int | str = 1001,
        *,
        file_id: str = "voice-1",
        user_id: int = 1001,
        chat_type: str = "private",
        thread_id: int | None = None,
    ) -> dict[str, Any]:
        return self._inject_media_message(
            chat_id,
            {"voice": {"file_id": file_id, "file_unique_id": f"u-{file_id}", "duration": 2, "mime_type": "audio/ogg"}},
            user_id=user_id,
            chat_type=chat_type,
            thread_id=thread_id,
        )

    def inject_callback_query(
        self,
        chat_id: int | str = 1001,
        data: str = "opt_a",
        *,
        message_id: int = 1,
        callback_id: str | None = None,
        from_id: int = 1001,
        username: str = "alice",
        chat_type: str = "private",
        thread_id: int | None = None,
    ) -> dict[str, Any]:
        cbid = callback_id or f"cbq-{int(time.time() * 1000)}"
        message: dict[str, Any] = {
            "message_id": message_id,
            "chat": {"id": chat_id, "type": chat_type},
            "date": int(time.time()),
        }
        if thread_id is not None:
            message["message_thread_id"] = thread_id
        callback = {
            "id": cbid,
            "from": {"id": from_id, "is_bot": False, "username": username},
            "message": message,
            "chat_instance": "fake-chat-instance",
            "data": data,
        }
        self._append_update({"callback_query": callback})
        return callback

    def inject_album(
        self,
        chat_id: int | str = 1001,
        media_group_id: str = "album-1",
        *,
        items: list[dict[str, Any]] | None = None,
        user_id: int = 1001,
        chat_type: str = "private",
        thread_id: int | None = None,
    ) -> list[dict[str, Any]]:
        messages: list[dict[str, Any]] = []
        for index, item in enumerate(items or [{"kind": "photo"}]):
            file_id = str(item.get("file_id") or f"photo-{index + 1}")
            if item.get("kind", "photo") == "document":
                media = {
                    "document": {
                        "file_id": file_id,
                        "file_unique_id": f"u-{file_id}",
                        "file_name": item.get("filename", f"file-{index + 1}.bin"),
                        "mime_type": item.get("mime_type", "application/octet-stream"),
                    }
                }
            else:
                media = {
                    "photo": [
                        {
                            "file_id": file_id,
                            "file_unique_id": f"u-{file_id}",
                            "width": 1,
                            "height": 1,
                        }
                    ]
                }
            message: dict[str, Any] = {
                "message_id": self._new_message_id(),
                "from": {"id": user_id, "is_bot": False, "username": "alice"},
                "chat": {"id": chat_id, "type": chat_type},
                "date": int(time.time()),
                "media_group_id": media_group_id,
                **media,
            }
            if item.get("caption"):
                message["caption"] = str(item["caption"])
            if thread_id is not None:
                message["message_thread_id"] = thread_id
            self._append_update({"message": message})
            messages.append(message)
        return messages

    def register_file(self, file_id: str, data: bytes, filename: str) -> str:
        path = f"files/{filename}"
        with self.state_cond:
            self.files[file_id] = {"data": data, "filename": filename, "path": path}
            self.files_by_path[path] = data
        return path

    def set_threaded_mode(self, enabled: bool) -> None:
        self.threaded_mode_enabled = enabled

    def fail_next(
        self,
        method: str,
        status: int = 429,
        body: dict[str, Any] | None = None,
    ) -> None:
        payload = body or {
            "ok": False,
            "error_code": status,
            "description": "Too Many Requests",
            "parameters": {"retry_after": 1},
        }
        with self.state_cond:
            self._fail_next[method].append((status, payload))
            self.state_cond.notify_all()

    # -- wait helpers ---------------------------------------------------------

    def wait_for_sent(self, predicate: Any, timeout: float = 5.0) -> dict[str, Any]:
        def find() -> dict[str, Any] | None:
            for message in self.sent_messages:
                if predicate(message):
                    return message
            return None

        try:
            return self.wait_for_state(find, timeout=timeout, description="telegram send")
        except TimeoutError as exc:
            raise TimeoutError(f"{exc}; sent={self.sent_messages!r}") from exc

    def wait_for_callback_ack(
        self, predicate: Any = None, timeout: float = 5.0
    ) -> dict[str, Any]:
        check = predicate or (lambda ack: True)

        def find() -> dict[str, Any] | None:
            for ack in self.callback_acks:
                if check(ack):
                    return ack
            return None

        try:
            return self.wait_for_state(find, timeout=timeout, description="callback ack")
        except TimeoutError as exc:
            raise TimeoutError(f"{exc}; acks={self.callback_acks!r}") from exc

    # -- HTTP dispatch --------------------------------------------------------

    def dispatch(self, request: RecordedRequest) -> Any:
        path = request.path
        file_match = re.match(r"^/file/bot([^/]+)/(.+)$", path)
        if file_match and request.method == "GET":
            data = self.files_by_path.get(file_match.group(2))
            if data is None:
                return json_response({"ok": False, "description": "file not found"}, status=404)
            return 200, {"Content-Type": "application/octet-stream"}, data
        api_match = re.match(r"^/bot([^/]+)/([A-Za-z_]+)$", path)
        if not api_match:
            return json_response({"ok": False, "error_code": 404, "description": "Not Found"}, status=404)
        method = api_match.group(2)
        with self.state_cond:
            queue = self._fail_next.get(method)
            if queue:
                status, body = queue.popleft()
                return json_response(body, status=status)
        body = request.body_json if isinstance(request.body_json, dict) else {}
        handler = getattr(self, f"_api_{_snake(method)}", None)
        if handler is None:
            return json_response(
                {"ok": False, "error_code": 404, "description": f"Not Found: {method}"},
                status=404,
            )
        return handler(body, request)

    def _api_get_me(self, body: dict[str, Any], request: RecordedRequest) -> Any:
        del body, request
        return json_response(
            {
                "ok": True,
                "result": {
                    "id": self.bot_id,
                    "is_bot": True,
                    "first_name": "Coffer Test",
                    "username": self.bot_username,
                },
            }
        )

    def _api_get_updates(self, body: dict[str, Any], request: RecordedRequest) -> Any:
        del request
        try:
            offset = int(body.get("offset") or 0)
        except (TypeError, ValueError):
            offset = 0
        try:
            wait_seconds = min(float(body.get("timeout") or 0), 2.0)
        except (TypeError, ValueError):
            wait_seconds = 0.0
        deadline = time.monotonic() + max(wait_seconds, 0.0)
        with self.state_cond:
            self._updates = [u for u in self._updates if u.get("update_id", 0) >= offset]
            while True:
                pending = [u for u in self._updates if u.get("update_id", 0) >= offset]
                if pending:
                    return json_response({"ok": True, "result": pending})
                remaining = deadline - time.monotonic()
                if remaining <= 0 or wait_seconds <= 0:
                    return json_response({"ok": True, "result": []})
                self.state_cond.wait(timeout=remaining)

    def _api_send_message(self, body: dict[str, Any], request: RecordedRequest) -> Any:
        del request
        message_id = self._new_message_id()
        record = {
            "message_id": message_id,
            "chat_id": body.get("chat_id"),
            "text": body.get("text"),
            "reply_markup": body.get("reply_markup"),
            "message_thread_id": body.get("message_thread_id"),
            "parse_mode": body.get("parse_mode"),
        }
        with self.state_cond:
            self.sent_messages.append(record)
            self.state_cond.notify_all()
        result: dict[str, Any] = {
            "message_id": message_id,
            "chat": {"id": body.get("chat_id"), "type": "private"},
            "date": int(time.time()),
            "text": body.get("text") or "",
        }
        if body.get("message_thread_id") is not None:
            result["message_thread_id"] = body.get("message_thread_id")
        return json_response({"ok": True, "result": result})

    def _api_edit_message_text(self, body: dict[str, Any], request: RecordedRequest) -> Any:
        del request
        record = {
            "chat_id": body.get("chat_id"),
            "message_id": body.get("message_id"),
            "text": body.get("text"),
            "reply_markup": body.get("reply_markup"),
            "parse_mode": body.get("parse_mode"),
        }
        with self.state_cond:
            self.edited_messages.append(record)
            for message in self.sent_messages:
                if message.get("message_id") == body.get("message_id"):
                    message["text"] = body.get("text")
            self.state_cond.notify_all()
        return json_response(
            {
                "ok": True,
                "result": {
                    "message_id": body.get("message_id"),
                    "chat": {"id": body.get("chat_id")},
                    "text": body.get("text") or "",
                },
            }
        )

    def _api_delete_message(self, body: dict[str, Any], request: RecordedRequest) -> Any:
        del request
        with self.state_cond:
            self.deleted_messages.append(
                {"chat_id": body.get("chat_id"), "message_id": body.get("message_id")}
            )
            self.state_cond.notify_all()
        return json_response({"ok": True, "result": True})

    def _api_answer_callback_query(
        self, body: dict[str, Any], request: RecordedRequest
    ) -> Any:
        del request
        with self.state_cond:
            self.callback_acks.append(
                {
                    "callback_query_id": body.get("callback_query_id"),
                    "text": body.get("text"),
                    "show_alert": body.get("show_alert", False),
                }
            )
            self.state_cond.notify_all()
        return json_response({"ok": True, "result": True})

    def _api_send_chat_action(self, body: dict[str, Any], request: RecordedRequest) -> Any:
        del request
        with self.state_cond:
            self.chat_actions.append(
                {"chat_id": body.get("chat_id"), "action": body.get("action")}
            )
            self.state_cond.notify_all()
        return json_response({"ok": True, "result": True})

    def _api_set_message_reaction(
        self, body: dict[str, Any], request: RecordedRequest
    ) -> Any:
        del request
        with self.state_cond:
            self.reactions.append(
                {
                    "chat_id": body.get("chat_id"),
                    "message_id": body.get("message_id"),
                    "reaction": body.get("reaction"),
                }
            )
            self.state_cond.notify_all()
        return json_response({"ok": True, "result": True})

    def _api_set_my_commands(self, body: dict[str, Any], request: RecordedRequest) -> Any:
        del request
        with self.state_cond:
            self.registered_commands.append(
                {
                    "commands": body.get("commands"),
                    "scope": body.get("scope"),
                    "language_code": body.get("language_code"),
                }
            )
            self.state_cond.notify_all()
        return json_response({"ok": True, "result": True})

    def _api_create_forum_topic(self, body: dict[str, Any], request: RecordedRequest) -> Any:
        del request
        if not self.threaded_mode_enabled:
            return json_response(
                {
                    "ok": False,
                    "error_code": 400,
                    "description": "Bad Request: the chat is not a forum or threaded mode is not enabled",
                },
                status=400,
            )
        with self.state_cond:
            self._next_topic_id += 1
            topic_id = self._next_topic_id
            record = {
                "chat_id": body.get("chat_id"),
                "name": body.get("name"),
                "message_thread_id": topic_id,
            }
            self.created_topics.append(record)
            self.state_cond.notify_all()
        return json_response(
            {"ok": True, "result": {"message_thread_id": topic_id, "name": body.get("name")}}
        )

    def _api_send_document(self, body: dict[str, Any], request: RecordedRequest) -> Any:
        return self._record_upload("sendDocument", body, request, "document")

    def _api_send_photo(self, body: dict[str, Any], request: RecordedRequest) -> Any:
        return self._record_upload("sendPhoto", body, request, "photo")

    def _record_upload(
        self,
        method: str,
        body: dict[str, Any],
        request: RecordedRequest,
        media_key: str,
    ) -> Any:
        raw = request.body_bytes
        match = re.search(rb'filename="([^"]+)"', raw)
        filename = match.group(1).decode("utf-8", errors="replace") if match else "upload.bin"
        message_id = self._new_message_id()
        with self.state_cond:
            self.uploads.append(
                {
                    "method": method,
                    "chat_id": body.get("chat_id"),
                    "filename": filename,
                    "bytes": len(raw),
                    "caption": body.get("caption") or "",
                    "message_thread_id": body.get("message_thread_id"),
                }
            )
            self.state_cond.notify_all()
        result: dict[str, Any] = {
            "message_id": message_id,
            "chat": {"id": body.get("chat_id")},
            "date": int(time.time()),
            "caption": body.get("caption") or "",
            media_key: {"file_id": f"upload-{message_id}", "file_name": filename},
        }
        return json_response({"ok": True, "result": result})

    def _api_get_file(self, body: dict[str, Any], request: RecordedRequest) -> Any:
        del request
        file_id = str(body.get("file_id") or "")
        info = self.files.get(file_id)
        if info is None:
            return json_response(
                {"ok": False, "error_code": 400, "description": "Bad Request: file not found"},
                status=400,
            )
        return json_response(
            {
                "ok": True,
                "result": {
                    "file_id": file_id,
                    "file_unique_id": f"u-{file_id}",
                    "file_path": info["path"],
                    "file_size": len(info["data"]),
                },
            }
        )


def _snake(name: str) -> str:
    out: list[str] = []
    for index, ch in enumerate(name):
        if ch.isupper() and index > 0:
            out.append("_")
        out.append(ch.lower())
    return "".join(out)

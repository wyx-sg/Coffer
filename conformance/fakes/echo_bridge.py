#!/usr/bin/env python3
"""Minimal echo bridge for generic ExternalChannelBridge NDJSON protocol tests.

Each stdin line is an outbound message; it is logged (when $ECHO_BRIDGE_LOG is
set) and echoed back on stdout as an inbound event.
"""

import json
import os
import sys

log_path = os.environ.get("ECHO_BRIDGE_LOG", "")
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    try:
        outbound = json.loads(line)
    except json.JSONDecodeError:
        continue
    if log_path:
        with open(log_path, "a", encoding="utf-8") as handle:
            handle.write(json.dumps(outbound) + "\n")
    inbound = {
        "channel": outbound.get("channel", "echo"),
        "thread_id": outbound.get("thread_id", ""),
        "sender_id": "echo",
        "text": f"echo: {outbound.get('text', '')}",
    }
    print(json.dumps(inbound), flush=True)

#!/usr/bin/env python3
"""往本机 SuperTool 发一条真实的局域网消息，用于验证系统通知。

不是 mock：走完整的 TCP 握手（Hello 帧）+ ChatMessage 帧，和另一台 SuperTool
真实发消息时送到对端的东西一模一样。所以只要通知不弹，就说明宿主侧的监听/通知
路径有问题，而不是「测试方式不对」。

用法：
    python3 scripts/pan-agent/send_lan_message.py "测试内容"

需要参数：目标端口（默认 18145）、本机 device_id（默认从 sqlite 读）。
"""

import json
import socket
import sqlite3
import sys
import time
import uuid
from pathlib import Path

HOST = "127.0.0.1"
PROTOCOL_VERSION = 1


def own_device_id() -> str:
    """本机设备 id。用于区分「自己发的」——必须跟对端不同，否则会被正确忽略。"""
    db = Path.home() / ".supertool" / "lanchat.sqlite3"
    if db.exists():
        try:
            con = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
            row = con.execute("select device_id from profile").fetchone()
            con.close()
            if row:
                return row[0]
        except sqlite3.Error as err:
            print(f"[warn] 读 profile 失败：{err}", file=sys.stderr)
    return ""


def main() -> int:
    content = sys.argv[1] if len(sys.argv) > 1 else "通知测试：能看到这条就说明生效了"
    port = int(sys.argv[2]) if len(sys.argv) > 2 else 18145

    mine = own_device_id()
    # 发送方必须是一个**不是本机**的 device_id，否则消息会被当成「自己发的」跳过。
    sender_id = "fake-device-for-test"
    if sender_id == mine:
        print("[error] 发送方 id 与本机相同，会被忽略", file=sys.stderr)
        return 1

    hello = {
        "type": "Hello",
        "payload": {
            "device_id": sender_id,
            "nickname": "通知测试机",
            "avatar": None,
            "nickname_locked": False,
            "protocol_version": PROTOCOL_VERSION,
            "listen_port": 0,
            "client_kind": "desktop",
            "supports_chat": True,
            "build_version": "test",
            "build_timestamp": 0,
            "platform_os": "linux",
            "public_key": None,
        },
    }
    now = int(time.time() * 1000)
    chat = {
        "type": "ChatMessage",
        "payload": {
            "message_id": str(uuid.uuid4()),
            "conversation_id": "lan-room",
            "sender_device_id": sender_id,
            "content": content,
            # 必须是 text：file/voice 会被换成固定文案，测不出正文是否正确。
            "message_type": "text",
            "file_meta": None,
            "encrypted": False,
            "nonce": None,
            "key_version": None,
            "created_at": now,
        },
    }

    sock = socket.create_connection((HOST, port), timeout=5)
    try:
        # 对端先发它的 Hello，我们读掉；然后发我们的 Hello 完成握手。
        sock.settimeout(5)
        buf = b""
        while b"\n" not in buf:
            chunk = sock.recv(65536)
            if not chunk:
                print("[error] 对端在握手前关闭了连接", file=sys.stderr)
                return 1
            buf += chunk
        first = buf.split(b"\n", 1)[0]
        peer_hello = json.loads(first)
        peer_payload = peer_hello.get("payload", {})
        print(f"[ok] 对端：{peer_payload.get('nickname')} ({peer_payload.get('device_id')})")

        sock.sendall((json.dumps(hello, ensure_ascii=False) + "\n").encode())
        time.sleep(0.3)
        sock.sendall((json.dumps(chat, ensure_ascii=False) + "\n").encode())
        print(f"[sent] 已发送消息：{content!r}")

        # 等一下 Ack：收到说明对端确实保存并处理了这条消息（emit 就在保存之后）。
        sock.settimeout(3)
        try:
            rest = sock.recv(65536)
            if rest:
                for line in rest.split(b"\n"):
                    if not line.strip():
                        continue
                    try:
                        frame = json.loads(line)
                    except json.JSONDecodeError:
                        continue
                    if frame.get("type") == "Ack":
                        print(f"[ack] 对端已确认：{frame.get('payload', {}).get('message_id')}")
                        return 0
        except socket.timeout:
            print("[warn] 没等到 Ack（消息可能仍已处理）", file=sys.stderr)
        return 0
    finally:
        sock.close()


if __name__ == "__main__":
    sys.exit(main())

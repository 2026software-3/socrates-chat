"""測試用的假服務：Cloudflare API、公開網址、app 的 /ready、SMTP。

狀態放在 --state 目錄的檔案，測試腳本直接讀寫：
  origin            custom origin 目前的值
  <name>.running    容器是否在執行（由假的 docker 建立與刪除）
  cf-down           存在時 Cloudflare API 回 500
  cf-patch-lost     存在時 PATCH 有生效但回 500（模擬回應遺失）
  net-down          存在時 VM 的網路檢查與公開網址直接斷線
  mail/             收到的信
"""

import argparse
import itertools
import json
import socketserver
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HOST = "failover-test.example"
TOKENS = {"Bearer token-a": True, "Bearer token-b": False}  # 值：能不能寫入


def make_handler(state: Path, role: str):
    def running(name: str) -> bool:
        return (state / f"{name}.running").exists()

    def origin_serves() -> str | None:
        origin = (state / "origin").read_text().strip()
        side = "vm" if origin == "standby.example" else "primary"
        alive = running(f"{side}-app-1") and running(f"{side}-cloudflared-1")
        return side if alive else None

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_args) -> None:
            pass

        def reply(self, code: int, body: object) -> None:
            data = json.dumps(body).encode()
            self.send_response(code)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def handle_api(self) -> None:
            writable = TOKENS.get(self.headers.get("Authorization", ""))
            if writable is None or (self.command == "PATCH" and not writable):
                self.reply(403, {"success": False, "errors": [{"code": 10000, "message": "auth"}]})
                return
            if (state / "cf-down").exists():
                self.reply(500, {"success": False, "errors": [{"code": 1, "message": "down"}]})
                return
            if self.command == "PATCH":
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                (state / "origin").write_text(body["custom_origin_server"])
                if (state / "cf-patch-lost").exists():
                    self.reply(500, {"success": False, "errors": []})
                    return
            row = {"id": "id1", "hostname": HOST}
            if value := (state / "origin").read_text().strip():
                row["custom_origin_server"] = value
            result = row if self.command == "PATCH" else [row]
            self.reply(200, {"success": True, "errors": [], "result": result})

        def do_GET(self) -> None:
            if role in ("public", "net") and (state / "net-down").exists():
                self.connection.close()
            elif role == "api":
                self.handle_api()
            elif role == "net":
                self.reply(200, {})
            elif role == "public":
                side = origin_serves()
                self.reply(200 if side else 530, {"side": side})
            else:
                self.reply(200 if running(f"{role}-app-1") else 503, {})

        do_PATCH = do_GET

    return Handler


def make_smtp(state: Path):
    numbers = itertools.count(1)

    class Handler(socketserver.StreamRequestHandler):
        def handle(self) -> None:
            self.wfile.write(b"220 test\r\n")
            while line := self.rfile.readline():
                verb = line[:4].upper()
                if verb == b"DATA":
                    self.wfile.write(b"354 go\r\n")
                    body = b""
                    while (part := self.rfile.readline()) not in (b".\r\n", b""):
                        body += part
                    (state / "mail" / f"{next(numbers):03}.eml").write_bytes(body)
                self.wfile.write(b"221 bye\r\n" if verb == b"QUIT" else b"250 ok\r\n")
                if verb == b"QUIT":
                    return

    return Handler


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--state", type=Path, required=True)
    state = parser.parse_args().state
    (state / "mail").mkdir(exist_ok=True)
    ports = {}
    for role in ("api", "net", "public", "primary", "vm"):
        server = ThreadingHTTPServer(("127.0.0.1", 0), make_handler(state, role))
        ports[role] = server.server_port
        threading.Thread(target=server.serve_forever, daemon=True).start()
    smtp = socketserver.ThreadingTCPServer(("127.0.0.1", 0), make_smtp(state))
    ports["smtp"] = smtp.server_address[1]
    pending = state / "ports.tmp"
    pending.write_text("".join(f"PORT_{k.upper()}={v}\n" for k, v in ports.items()))
    pending.rename(state / "ports")
    smtp.serve_forever()


if __name__ == "__main__":
    main()

"""預覽原型用的伺服器。

每次都讓瀏覽器確認有沒有新檔，改版後不會混到舊的程式；
很多檔案同時載入時，連線會排隊，不會漏掉（內建的 http.server 只能排 5 個）。
"""

import sys
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


class Server(ThreadingHTTPServer):
    request_queue_size = 256


class Handler(SimpleHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    timeout = 30

    def end_headers(self):
        self.send_header("Cache-Control", "no-cache")
        super().end_headers()


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 4173
    root = Path(__file__).resolve().parent
    server = Server(("127.0.0.1", port), partial(Handler, directory=root))
    print(f"http://localhost:{port}/")
    server.serve_forever()

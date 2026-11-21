#!/usr/bin/env python3
"""Static server for the Mentaculus browser shell (web/): correct MIME for
.wasm (instantiateStreaming requires it) and no-cache headers (the dev loop
reloads assets per ADR-0051's dev-mode posture)."""

import http.server
import sys
from functools import partial

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 8123


class Handler(http.server.SimpleHTTPRequestHandler):
    extensions_map = {
        **http.server.SimpleHTTPRequestHandler.extensions_map,
        ".wasm": "application/wasm",
        ".js": "text/javascript",
        ".mjs": "text/javascript",
    }

    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()


if __name__ == "__main__":
    addr = ("127.0.0.1", PORT)
    print(f"serving web/ at http://localhost:{PORT}/ (SharedWorker needs http, not file://)")
    http.server.ThreadingHTTPServer(addr, partial(Handler, directory="web")).serve_forever()

#!/usr/bin/env python3
"""Static server for the Mentaculus browser shell (web/): correct MIME for
.wasm (instantiateStreaming requires it) and no-cache headers (the dev loop
reloads assets per ADR-0051's dev-mode posture)."""

import http.server
import os
import sys
from functools import partial

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 8123
# bind host: loopback by default; pass e.g. 0.0.0.0 to serve beyond localhost
# (a published sandbox port reaches the service only if it listens on eth0)
HOST = sys.argv[2] if len(sys.argv) > 2 else "127.0.0.1"


class Handler(http.server.SimpleHTTPRequestHandler):
    extensions_map = {
        **http.server.SimpleHTTPRequestHandler.extensions_map,
        ".wasm": "application/wasm",
        ".js": "text/javascript",
        ".mjs": "text/javascript",
    }

    # The boot sources (ADR-0088): the worker fetches docs/glossary.mnt and
    # docs/demo.mnt from the serving origin at every session creation, so
    # this server maps them onto the repo's docs/ directory — the live
    # files, never a build-time copy.
    BOOT_SOURCES = {
        "/docs/glossary.mnt": "docs/glossary.mnt",
        "/docs/demo.mnt": "docs/demo.mnt",
    }

    def translate_path(self, path):
        clean = path.split("?", 1)[0].split("#", 1)[0]
        source = self.BOOT_SOURCES.get(clean)
        if source:
            return os.path.abspath(os.path.join(os.path.dirname(__file__), "..", source))
        return super().translate_path(path)

    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()


if __name__ == "__main__":
    addr = (HOST, PORT)
    print(f"serving web/ at http://{HOST}:{PORT}/ (SharedWorker needs http, not file://)")
    http.server.ThreadingHTTPServer(addr, partial(Handler, directory="web")).serve_forever()

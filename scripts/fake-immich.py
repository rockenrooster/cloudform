"""A stand-in for the parts of Immich's API that CloudForm's album import uses (scripts/e2e-smoke.sh).

    python fake-immich.py PORT SPEC.json

SPEC.json: {"key": "...", "albums": [{"id", "albumName", "thumb", "assets": [
    {"id", "originalPath", "originalFileName", "size", "visibility"?}]}]}
GET /api/albums lists the albums; POST /api/search/metadata pages through an album's assets two at a
time (nextPage), and leaves archived ones out unless asked for them, like Immich.
"""

import json
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT, SPEC = int(sys.argv[1]), json.load(open(sys.argv[2], encoding="utf-8"))
PAGE = 2


def asset(a):
    return {
        "id": a["id"],
        "originalPath": a["originalPath"],
        "originalFileName": a["originalFileName"],
        "exifInfo": {"fileSizeInByte": a["size"]},
        "type": "IMAGE",
        "visibility": a.get("visibility", "timeline"),
    }


class Handler(BaseHTTPRequestHandler):
    def reply(self, code, body):
        data = json.dumps(body).encode()
        self.send_response(code)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def authorized(self):
        if self.headers.get("x-api-key") == SPEC["key"]:
            return True
        self.reply(401, {"message": "Invalid API key", "statusCode": 401})
        return False

    def do_GET(self):
        if self.path != "/api/albums":
            return self.reply(404, {"message": "Not found"})
        if self.authorized():
            self.reply(200, [
                {"id": a["id"], "albumName": a["albumName"], "assetCount": len(a["assets"]),
                 "albumThumbnailAssetId": a.get("thumb"), "shared": False}
                for a in SPEC["albums"]
            ])

    def do_POST(self):
        if self.path != "/api/search/metadata":
            return self.reply(404, {"message": "Not found"})
        if not self.authorized():
            return
        q = json.loads(self.rfile.read(int(self.headers.get("content-length", 0))) or b"{}")
        want = q.get("visibility", "timeline")
        found = [asset(x) for a in SPEC["albums"] if a["id"] in q.get("albumIds", [])
                 for x in a["assets"] if x.get("visibility", "timeline") == want]
        page = int(q.get("page", 1))
        items = found[(page - 1) * PAGE:page * PAGE]
        more = page * PAGE < len(found)
        self.reply(200, {
            "albums": {"total": 0, "count": 0, "items": [], "facets": [], "nextPage": None},
            "assets": {"total": len(found), "count": len(items), "items": items, "facets": [],
                       "nextPage": str(page + 1) if more else None},
        })

    def log_message(self, *args):
        pass


ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()

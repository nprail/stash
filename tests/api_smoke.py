#!/usr/bin/env python3
"""End-to-end API test for Stash. Run against a server serving a *disposable* fixture directory:

    python3 tests/api_smoke.py http://127.0.0.1:8099 /path/to/fixtures admin 'correct-horse-9'

Never point this at a directory you care about: it creates, moves and deletes files.
"""
import sys, os, json, time, hmac, hashlib, threading, zipfile, io, struct, base64, http.client, http.server, urllib.parse, shutil

BASE, ROOT_DIR, ADMIN, PW = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
H = urllib.parse.urlparse(BASE)
DRIVE = os.path.basename(ROOT_DIR.rstrip('/'))
passed = failed = 0


def check(name, cond, extra=""):
    global passed, failed
    if cond:
        passed += 1; print(f"  ok   {name}")
    else:
        failed += 1; print(f"  FAIL {name} {extra}")


_clients = 0


class Client:
    def __init__(self, token=None):
        global _clients
        _clients += 1
        # each client gets its own address (when the server trusts X-Forwarded-For) so the per-address sign-in limits
        # only bite in the test that exercises them, not because the whole suite signs in from one machine
        self.ip = f"10.{(_clients >> 8) & 255}.{_clients & 255}.7"
        self.cookies = {}; self.csrf = None; self.token = token

    def req(self, method, path, body=None, headers=None, raw=None, ret_headers=False):
        c = http.client.HTTPConnection(H.hostname, H.port, timeout=60)
        hdr = dict(headers or {})
        if os.environ.get("STASH_E2E_TRUSTED_PROXY"): hdr.setdefault("X-Forwarded-For", self.ip)
        if self.cookies: hdr["Cookie"] = "; ".join(f"{k}={v}" for k, v in self.cookies.items())
        if self.token: hdr["Authorization"] = "Bearer " + self.token
        if self.csrf and method not in ("GET", "HEAD"): hdr.setdefault("X-CSRF-Token", self.csrf)
        data = raw
        if body is not None:
            data = json.dumps(body).encode(); hdr.setdefault("Content-Type", "application/json")
        c.request(method, path, body=data, headers=hdr)
        r = c.getresponse(); b = r.read()
        for sc in r.headers.get_all("Set-Cookie") or []:
            kv = sc.split(";")[0]; k, _, v = kv.partition("=")
            if "Max-Age=0" in sc: self.cookies.pop(k, None)
            else: self.cookies[k] = v
        try: j = json.loads(b) if b and r.headers.get("content-type", "").startswith("application/json") else None
        except Exception: j = None
        out = (r.status, j, b)
        return out + (r.headers,) if ret_headers else out

    def login(self, name, pw, totp=None):
        s, j, _ = self.req("POST", "/api/v1/auth/login", {"name": name, "password": pw, **({"totp": totp} if totp else {})})
        if s == 200:
            s2, me, _ = self.req("GET", "/api/v1/auth/me"); self.csrf = me["csrf"]
        return s, j


def q(**kw): return urllib.parse.urlencode(kw)


def wait(pred, timeout=15, step=0.3):
    t = time.time()
    while time.time() - t < timeout:
        try:
            if pred(): return True
        except Exception: pass
        time.sleep(step)
    return False


print("== auth, CSRF, rate limiting")
anon = Client()
s, j, _ = anon.req("GET", "/api/v1/files?path=/"); check("anonymous is rejected", s == 401)
a = Client()
s, j = a.login(ADMIN, PW); check("admin login", s == 200, j)
s, j, _ = a.req("POST", "/api/v1/files/mkdir", {"path": f"/{DRIVE}/csrf-test"}, headers={"X-CSRF-Token": "bad"}); check("bad CSRF token rejected", s == 403)
s, j, _ = a.req("GET", "/api/v1/auth/me"); check("me returns admin", j["user"]["role"] == "admin" and j["csrf"])
bad = Client(); codes = [bad.login("nobody", "wrongpassword")[0] for _ in range(10)]
check("login is rate limited", 429 in codes, codes)

print("== browse, pagination, range, thumbs")
s, j, _ = a.req("GET", "/api/v1/files?path=/"); check("drives listed", s == 200 and any(i["name"] == DRIVE for i in j["items"]))
seen, cur, pages = set(), None, 0
while True:
    s, j, _ = a.req("GET", f"/api/v1/files?{q(path=f'/{DRIVE}/Bulk', limit=400, **({'cursor': cur} if cur else {}))}")
    for i in j["items"]: seen.add(i["name"])
    pages += 1; cur = j["next_cursor"]
    if not cur: break
check("keyset pagination returns all 1500 once", len(seen) == 1500 and pages == 4, (len(seen), pages))
s, j, _ = a.req("GET", f"/api/v1/files?{q(path=f'/{DRIVE}', sort='size', order='desc')}")
files = [i for i in j["items"] if not i["is_dir"]]
check("sorted by size desc, folders first", j["items"][0]["is_dir"] and files == sorted(files, key=lambda x: -x["size"]))
s, j, _ = a.req("GET", f"/api/v1/files?{q(path=f'/{DRIVE}/Home', q='note')}"); check("name filter (substring, case-insensitive)", sorted(i["name"] for i in j["items"]) == ["Inspection-notes.docx", "notes.md"], j)
s, j, _ = a.req("GET", f"/api/v1/files?{q(path=f'/{DRIVE}/Photos', type='image')}"); check("type filter", all(i["ext"] == "jpg" for i in j["items"] if not i["is_dir"]) and len(j["items"]) == 2, j)
s, _, body, h = a.req("GET", f"/api/v1/files/content?{q(path=f'/{DRIVE}/Photos/clip.mp4')}", headers={"Range": "bytes=0-99"}, ret_headers=True)
check("range request → 206", s == 206 and len(body) == 100 and h["Content-Range"].startswith("bytes 0-99/"), (s, h.get("Content-Range")))
s, _, body, h = a.req("GET", f"/api/v1/files/content?{q(path=f'/{DRIVE}/Photos/clip.mp4')}", headers={"Range": "bytes=-50"}, ret_headers=True); check("suffix range", s == 206 and len(body) == 50)
etag = h["ETag"]; s, _, _, h2 = a.req("GET", f"/api/v1/files/content?{q(path=f'/{DRIVE}/Home/notes.md')}", ret_headers=True)
s, _, _ = a.req("GET", f"/api/v1/files/content?{q(path=f'/{DRIVE}/Home/notes.md')}", headers={"If-None-Match": h2["ETag"]}); check("ETag → 304", s == 304)
s, _, body, h = a.req("GET", f"/api/v1/files/thumb?{q(path=f'/{DRIVE}/kitchen-reno.jpg', w=128)}", ret_headers=True)
check("image thumbnail", s == 200 and h["Content-Type"] == "image/jpeg" and body[:2] == b"\xff\xd8" and len(body) < 20000, (s, len(body)))
s, _, body, h = a.req("GET", f"/api/v1/files/thumb?{q(path=f'/{DRIVE}/Photos/clip.mp4', w=128)}", ret_headers=True); check("video poster frame (ffmpeg)", s == 200 and body[:2] == b"\xff\xd8", s)
s, j, _ = a.req("GET", f"/api/v1/files/text?{q(path=f'/{DRIVE}/Contracts/Hartley-roof-quote.pdf')}"); check("pdf text preview", "14,200" in json.dumps(j), j)
s, j, _ = a.req("GET", f"/api/v1/files/text?{q(path=f'/{DRIVE}/Home/Inspection-notes.docx')}"); check("docx text preview", "chimney" in json.dumps(j))
s, j, _ = a.req("GET", f"/api/v1/files/info?{q(path=f'/{DRIVE}/Home/notes.md', hash=1)}")
check("info with lazy sha256", j["hash"] == hashlib.sha256(open(f"{ROOT_DIR}/Home/notes.md", "rb").read()).hexdigest(), j)
s, j, _ = a.req("GET", "/api/v1/recent?limit=5"); check("recent files", s == 200 and len(j["items"]) == 5)

print("== path safety")
for bad in [f"/{DRIVE}/../../etc/passwd", f"/{DRIVE}/Home/..%2f..%2f..%2fetc/passwd", "/nonexistent-drive/x"]:
    s, _, _ = a.req("GET", f"/api/v1/files/content?{q(path=bad)}"); check(f"traversal blocked: {bad[:40]}", s in (400, 403, 404), s)
os.symlink("/etc", f"{ROOT_DIR}/escape-link") if not os.path.exists(f"{ROOT_DIR}/escape-link") else None
a.req("POST", "/api/v1/index/rescan"); time.sleep(1.5)
s, j, _ = a.req("GET", f"/api/v1/files?{q(path=f'/{DRIVE}')}"); check("symlink outside root is not indexed", "escape-link" not in [i["name"] for i in j["items"]])
s, _, _ = a.req("GET", f"/api/v1/files/content?{q(path=f'/{DRIVE}/escape-link/hosts')}"); check("symlink escape cannot be read", s in (403, 404), s)
os.remove(f"{ROOT_DIR}/escape-link")
s, _, _ = a.req("GET", f"/api/v1/files/content?{q(path=f'/{DRIVE}/.stash-trash/x')}"); check("reserved .stash-trash path rejected", s == 403, s)

print("== resumable upload, put, mkdir, rename, move, copy")
s, j, _ = a.req("POST", "/api/v1/files/mkdir", {"path": f"/{DRIVE}/Uploads"}); check("mkdir", s == 200, j)
payload = os.urandom(5 * 1024 * 1024 + 123)
s, j, _ = a.req("POST", "/api/v1/uploads", {"path": f"/{DRIVE}/Uploads/deep/er/big.bin", "size": len(payload)}); uid = j["id"]; check("upload create", s == 200 and j["offset"] == 0, j)
s, j, _ = a.req("PATCH", f"/api/v1/uploads/{uid}", raw=payload[:2_000_000], headers={"Upload-Offset": "0", "Content-Type": "application/offset+octet-stream"}); check("chunk 1", s == 200 and j["offset"] == 2_000_000 and not j["done"], j)
s, j, _ = a.req("PATCH", f"/api/v1/uploads/{uid}", raw=payload[2_000_000:2_000_100], headers={"Upload-Offset": "0"}); check("wrong offset → 409 with current offset", s == 409 and j["offset"] == 2_000_000, (s, j))
s, j, _ = a.req("GET", f"/api/v1/uploads/{uid}"); check("resume: server reports offset", j["offset"] == 2_000_000)
s, j, _ = a.req("PATCH", f"/api/v1/uploads/{uid}", raw=payload[2_000_000:], headers={"Upload-Offset": "2000000"}); check("final chunk completes + creates folders", s == 200 and j["done"] and j["path"].endswith("deep/er/big.bin"), j)
check("uploaded bytes identical on disk", open(f"{ROOT_DIR}/Uploads/deep/er/big.bin", "rb").read() == payload)
s, j, _ = a.req("POST", "/api/v1/uploads", {"path": f"/{DRIVE}/Uploads/deep/er/big.bin", "size": 3}); u2 = j["id"]
s, j, _ = a.req("PATCH", f"/api/v1/uploads/{u2}", raw=b"abc", headers={"Upload-Offset": "0"}); check("name collision → auto-renamed, no overwrite", j["path"].endswith("big (1).bin"), j)
s, j, _ = a.req("PUT", f"/api/v1/files/content?{q(path=f'/{DRIVE}/Uploads/small.txt')}", raw=b"hello stash"); check("PUT small file (atomic)", s == 200 and open(f"{ROOT_DIR}/Uploads/small.txt").read() == "hello stash", j)
s, j, _ = a.req("GET", f"/api/v1/files?{q(path=f'/{DRIVE}/Uploads')}"); check("index updated immediately after write", "small.txt" in [i["name"] for i in j["items"]])
leftovers = [f for f in os.listdir(f"{ROOT_DIR}/Uploads") if f.startswith(".stash-tmp")]; check("no temp files left behind", not leftovers, leftovers)
s, j, _ = a.req("POST", "/api/v1/files/rename", {"path": f"/{DRIVE}/Uploads/small.txt", "name": "renamed.txt"}); check("rename", s == 200 and os.path.exists(f"{ROOT_DIR}/Uploads/renamed.txt"))
s, j, _ = a.req("POST", "/api/v1/files/rename", {"path": f"/{DRIVE}/Uploads/renamed.txt", "name": "../evil.txt"}); check("rename with slash rejected", s == 400)
s, j, _ = a.req("POST", "/api/v1/files/mkdir", {"path": f"/{DRIVE}/Archive"})
s, j, _ = a.req("POST", "/api/v1/files/move", {"paths": [f"/{DRIVE}/Uploads/renamed.txt"], "dest": f"/{DRIVE}/Archive"}); check("move", j["done"] and os.path.exists(f"{ROOT_DIR}/Archive/renamed.txt"), j)
s, j, _ = a.req("POST", "/api/v1/files/copy", {"paths": [f"/{DRIVE}/Archive/renamed.txt"], "dest": f"/{DRIVE}/Archive"}); check("copy into same folder gets unique name", j["done"] and j["done"][0].endswith("renamed (copy).txt"), j)
s, j, _ = a.req("POST", "/api/v1/files/move", {"paths": [f"/{DRIVE}/Archive"], "dest": f"/{DRIVE}/Archive"}); check("folder into itself refused", j["errors"], j)
s, j, _ = a.req("POST", "/api/v1/files/move", {"paths": [f"/{DRIVE}/Home/notes.md"], "dest": f"/{DRIVE}/Archive/renamed.txt"}); check("move into a file refused", s == 400 or j.get("errors"), (s, j))

print("== trash + restore")
s, j, _ = a.req("POST", "/api/v1/files/delete", {"paths": [f"/{DRIVE}/Archive/renamed (copy).txt"]}); check("delete → trash", j["done"] and not os.path.exists(f"{ROOT_DIR}/Archive/renamed (copy).txt"))
check("trashed file lives in .stash-trash", any(os.scandir(f"{ROOT_DIR}/.stash-trash")))
s, j, _ = a.req("GET", "/api/v1/trash"); tid = [i["id"] for i in j["items"] if i["name"] == "renamed (copy).txt"]; check("trash lists item with original path", tid and j["items"][0]["original_path"].endswith("Archive/renamed (copy).txt"), j)
s, j, _ = a.req("GET", f"/api/v1/files?{q(path=f'/{DRIVE}/Archive')}"); check("trash hidden from listings", all(not i["name"].startswith(".stash") for i in j["items"]))
s, j, _ = a.req("POST", "/api/v1/trash/restore", {"ids": tid}); check("restore", j["restored"] and os.path.exists(f"{ROOT_DIR}/Archive/renamed (copy).txt"), j)
a.req("POST", "/api/v1/files/delete", {"paths": [f"/{DRIVE}/Archive/renamed (copy).txt"]})
s, j, _ = a.req("GET", "/api/v1/trash"); tid = [i["id"] for i in j["items"]]
s, j, _ = a.req("DELETE", f"/api/v1/trash/{tid[0]}"); check("permanent delete from trash", s == 200)
s, j, _ = a.req("POST", "/api/v1/trash/empty"); check("empty trash", s == 200)

print("== watcher + move detection (out-of-band changes)")
open(f"{ROOT_DIR}/Archive/external.txt", "w").write("dropped in by a script")
check("watcher indexes external file", wait(lambda: "external.txt" in [i["name"] for i in a.req("GET", f"/api/v1/files?{q(path=f'/{DRIVE}/Archive')}")[1]["items"]]))
s, j, _ = a.req("POST", "/api/v1/shares", {"path": f"/{DRIVE}/Archive/external.txt"}); shtok = j["token"]
s, info1, _ = a.req("GET", f"/api/v1/files/info?{q(path=f'/{DRIVE}/Archive/external.txt')}"); fid = info1["id"]
os.rename(f"{ROOT_DIR}/Archive/external.txt", f"{ROOT_DIR}/Archive/moved-externally.txt")
check("external rename picked up", wait(lambda: a.req("GET", f"/api/v1/files/info?{q(path=f'/{DRIVE}/Archive/moved-externally.txt')}")[0] == 200))
s, info2, _ = a.req("GET", f"/api/v1/files/info?{q(path=f'/{DRIVE}/Archive/moved-externally.txt')}")
check("rename detected as move (same file id, not delete+create)", info2["id"] == fid, (fid, info2.get("id")))
s, j, _ = anon.req("GET", f"/api/v1/public/shares/{shtok}"); check("share survives external rename", s == 200 and j["name"] == "moved-externally.txt", j)
os.makedirs(f"{ROOT_DIR}/Archive/sub/inner", exist_ok=True); open(f"{ROOT_DIR}/Archive/sub/inner/f.txt", "w").write("x")
wait(lambda: a.req("GET", f"/api/v1/files/info?{q(path=f'/{DRIVE}/Archive/sub/inner/f.txt')}")[0] == 200)
os.rename(f"{ROOT_DIR}/Archive/sub", f"{ROOT_DIR}/Archive/sub-renamed")
check("folder rename: children re-pathed", wait(lambda: a.req("GET", f"/api/v1/files/info?{q(path=f'/{DRIVE}/Archive/sub-renamed/inner/f.txt')}")[0] == 200))
s, j, _ = a.req("GET", f"/api/v1/files/info?{q(path=f'/{DRIVE}/Archive/sub/inner/f.txt')}"); check("old path gone", s == 404)
os.remove(f"{ROOT_DIR}/Archive/moved-externally.txt")
check("external delete picked up", wait(lambda: a.req("GET", f"/api/v1/files/info?{q(path=f'/{DRIVE}/Archive/moved-externally.txt')}")[0] == 404))

print("== search, ignore rules, .stash-noai")
# neural embedding is slower than the hashed fallback: let the initial index drain before asserting on search
wait(lambda: (lambda st: st[0] == 200 and st[1].get("queue") == 0 and st[1].get("model", {}).get("state") in ("ready", "builtin"))(a.req("GET", "/api/v1/index/status")[:2]), timeout=240, step=1)
# ── OCR (only when tesseract is installed; the server reports it) ──
if a.req("GET", "/api/v1/index/status")[1].get("ocr"):
    wait(lambda: any(h["name"] == "receipt.png" for h in a.req("GET", f"/api/v1/search?{q(q='ocrcanary', mode='content')}")[1]["hits"]), timeout=120, step=1)
    s, j, _ = a.req("GET", f"/api/v1/search?{q(q='ocrcanary', mode='content')}")
    by = {h["name"]: h for h in j["hits"]}
    check("OCR: text in a picture is found by content search", "receipt.png" in by and by["receipt.png"]["loc"] == "Image (OCR)", j["hits"])
    wait(lambda: any(h["name"] == "scan.pdf" for h in a.req("GET", f"/api/v1/search?{q(q='ocrcanary', mode='content')}")[1]["hits"]), timeout=120, step=1)
    s, j, _ = a.req("GET", f"/api/v1/search?{q(q='ocrcanary', mode='content')}")
    by = {h["name"]: h for h in j["hits"]}
    check("OCR: a scanned PDF (no text layer) is read page by page", "scan.pdf" in by and by["scan.pdf"]["loc"] == "Page 1 (OCR)", j["hits"])
    check("OCR: plain-colour photos add no junk text", not any(h["name"].endswith(".jpg") for h in j["hits"]))
    s, j, _ = a.req("GET", f"/api/v1/search?{q(q='Hartley plumbing', mode='content', type='image')}"); check("OCR: results carry the image type filter", any(h["name"] == "receipt.png" for h in j["hits"]), j["hits"])
else:
    print("  (tesseract not installed: skipping OCR checks)")
s, j, _ = a.req("GET", f"/api/v1/search?{q(q='roof quote', mode='content')}"); check("content search finds PDF text w/ snippet + location",
    any(h["name"] == "Hartley-roof-quote.pdf" and h["loc"] == "Page 1" and any(x["h"] for x in h["snippet"]) for h in j["hits"]), [h["name"] for h in j["hits"]])
s, j, _ = a.req("GET", f"/api/v1/search?{q(q='hartly', mode='names')}"); check("typo-tolerant filename search", j["hits"] and j["hits"][0]["name"].startswith("Hartley"), [h["name"] for h in j["hits"]])
s, j, _ = a.req("GET", f"/api/v1/search?{q(q='ro', mode='names', limit=50)}"); check("short (<3 char) name search works", s == 200 and len(j["hits"]) > 0)
s, j, _ = a.req("GET", f"/api/v1/search?{q(q='quotes', mode='hybrid', type='spreadsheet')}"); check("type filter in search", j["hits"] and all(h["ext"] in ("xlsx", "csv") for h in j["hits"]), j)
s, j, _ = a.req("GET", f"/api/v1/search?{q(q='hartley', mode='names', folder=f'/{DRIVE}/Home')}"); check("folder filter in search", all("/Home" in h["path"] for h in j["hits"]))
s, j, _ = a.req("GET", f"/api/v1/search?{q(q='the', mode='content', after='2099-01-01')}"); check("date filter", j["hits"] == [])
s, j, _ = a.req("GET", f"/api/v1/search?{q(q='hidden', mode='names')}"); check(".stashignore respected", not any("ignored-dir" in h["path"] for h in j["hits"]))
s, j, _ = a.req("GET", f"/api/v1/search?{q(q='scratch', mode='names')}"); check("*.tmp ignored", not any(h["name"] == "scratch.tmp" for h in j["hits"]))
s, j, _ = a.req("GET", "/api/v1/index/status"); check("index status: embedded chunks + model info", j["embedded"] > 0 and j["model"]["name"] and j["queue"] == 0, j)

print("== users, grants, ACLs")
s, j, _ = a.req("POST", "/api/v1/users", {"name": "bob", "password": "bobs-password-1", "role": "user"}); bob_id = j["id"]; check("create user", s == 200, j)
s, j, _ = a.req("PUT", f"/api/v1/users/{bob_id}/grants", [{"drive": DRIVE, "path": "/Home", "level": "read"}, {"drive": DRIVE, "path": "/Uploads", "level": "write"}]); check("set grants", s == 200, j)
b = Client(); s, j = b.login("bob", "bobs-password-1"); check("bob login", s == 200)
s, j, _ = b.req("GET", "/api/v1/files?path=/"); check("bob sees the drive (traverse)", [i["name"] for i in j["items"]] == [DRIVE])
s, j, _ = b.req("GET", f"/api/v1/files?{q(path=f'/{DRIVE}')}"); check("bob sees only Home + Uploads at the root", sorted(i["name"] for i in j["items"]) == ["Home", "Uploads"], [i["name"] for i in j["items"]])
s, j, _ = b.req("GET", f"/api/v1/files?{q(path=f'/{DRIVE}/Contracts')}"); check("bob cannot list Contracts", s == 404, s)
s, j, _ = b.req("GET", f"/api/v1/files/content?{q(path=f'/{DRIVE}/Contracts/Hartley-roof-quote.pdf')}"); check("bob cannot read Contracts file", s == 404, s)
s, j, _ = b.req("GET", f"/api/v1/files/content?{q(path=f'/{DRIVE}/Home/notes.md')}"); check("bob can read Home", s == 200)
s, j, _ = b.req("POST", "/api/v1/files/mkdir", {"path": f"/{DRIVE}/Home/nope"}); check("bob cannot write in read-only Home", s == 403, s)
s, j, _ = b.req("POST", "/api/v1/files/mkdir", {"path": f"/{DRIVE}/Uploads/bobs"}); check("bob can write in Uploads", s == 200, j)
s, j, _ = b.req("GET", f"/api/v1/search?{q(q='roof quote', mode='hybrid')}"); check("search results are ACL-filtered", j["hits"] and all("/Contracts" not in h["path"] and "/Taxes" not in h["path"] for h in j["hits"]), [h["path"] for h in j["hits"]])
s, j, _ = b.req("GET", "/api/v1/users"); check("bob cannot list users", s == 403)
s, j, _ = b.req("GET", "/api/v1/admin/audit"); check("bob cannot read audit", s == 403)
s, j, _ = b.req("GET", "/api/v1/recent?limit=200"); check("recent is ACL-filtered", all("/Home/" in i["path"] or "/Uploads/" in i["path"] for i in j["items"]))
s, j, _ = b.req("GET", "/api/v1/trash"); check("bob's trash view is scoped", s == 200)
# explicit none overrides inherited read
s, j, _ = a.req("PUT", f"/api/v1/users/{bob_id}/grants", [{"drive": DRIVE, "path": "/", "level": "read"}, {"drive": DRIVE, "path": "/Taxes", "level": "none"}])
s, j, _ = b.req("GET", f"/api/v1/files?{q(path=f'/{DRIVE}/Taxes')}"); check("explicit 'none' grant hides a subtree", s in (403, 404), s)
s, j, _ = b.req("GET", f"/api/v1/files?{q(path=f'/{DRIVE}/Contracts')}"); check("inherited read from drive root", s == 200)
s, j, _ = a.req("PATCH", f"/api/v1/users/{bob_id}", {"disabled": True}); s, j = Client().login("bob", "bobs-password-1"); check("disabled user cannot log in", s == 401)
a.req("PATCH", f"/api/v1/users/{bob_id}", {"disabled": False})

print("== API tokens + MCP")
s, j, _ = a.req("POST", "/api/v1/tokens", {"name": "claude", "scopes": ["read"], "path_prefixes": [f"/{DRIVE}/Home"]}); tok = j["token"]; tok_id = j["id"]; check("token created (shown once)", tok.startswith("stash_"))
s, j, _ = a.req("GET", "/api/v1/tokens"); check("token list never leaks the secret", "token" not in json.dumps(j) or tok not in json.dumps(j))
t = Client(token=tok)
s, j, _ = t.req("GET", f"/api/v1/files?{q(path=f'/{DRIVE}/Home')}"); check("token can read inside its prefix", s == 200)
s, j, _ = t.req("GET", f"/api/v1/files?{q(path=f'/{DRIVE}/Contracts')}"); check("token blocked outside its prefix", s in (403, 404), s)
s, j, _ = t.req("POST", "/api/v1/files/mkdir", {"path": f"/{DRIVE}/Home/x"}); check("read token cannot write", s == 403, s)
s, j, _ = t.req("GET", "/api/v1/tokens"); check("token works w/o CSRF", s == 200)
s, j, _ = t.req("POST", "/mcp", {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}); check("MCP initialize", j["result"]["serverInfo"]["name"] == "stash", j)
s, j, _ = t.req("POST", "/mcp", {"jsonrpc": "2.0", "id": 2, "method": "tools/list"}); names = [x["name"] for x in j["result"]["tools"]]; check("MCP tools", set(names) >= {"search_files", "ask", "list_directory", "read_file", "get_file_info", "create_share_link"}, names)
s, j, _ = t.req("POST", "/mcp", {"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "search_files", "arguments": {"query": "gutters"}}}); txt = j["result"]["content"][0]["text"]; check("MCP search_files (scoped)", "notes.md" in txt and "Contracts" not in txt, txt[:200])
s, j, _ = t.req("POST", "/mcp", {"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "read_file", "arguments": {"path": f"/{DRIVE}/Home/Inspection-notes.docx"}}}); check("MCP read_file extracts docx", "chimney" in j["result"]["content"][0]["text"])
s, j, _ = t.req("POST", "/mcp", {"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "read_file", "arguments": {"path": f"/{DRIVE}/Contracts/Hartley-roof-quote.pdf"}}}); check("MCP read_file respects path restriction", j["result"]["isError"], j)
s, j, _ = t.req("POST", "/mcp", {"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {"name": "create_share_link", "arguments": {"path": f"/{DRIVE}/Home/notes.md"}}}); check("MCP write tool gated by scope", j["result"]["isError"], j)
s, j, _ = t.req("POST", "/mcp", {"jsonrpc": "2.0", "id": 7, "method": "resources/read", "params": {"uri": f"stash://{DRIVE}/Home/notes.md"}}); check("MCP resources/read stash://", "gutters" in json.dumps(j))
s, j, _ = anon.req("POST", "/mcp", {"jsonrpc": "2.0", "id": 8, "method": "ping"}); check("MCP requires token", s == 401)
s, j, _ = a.req("POST", "/mcp", {"jsonrpc": "2.0", "id": 9, "method": "ping"}); check("MCP rejects cookie sessions", s == 401, s)
s, j, _ = a.req("DELETE", f"/api/v1/tokens/{tok_id}"); s, j, _ = t.req("GET", "/api/v1/tokens"); check("revoked token stops working", s == 401)

print("== share links")
s, j, _ = a.req("POST", "/api/v1/shares", {"path": f"/{DRIVE}/Contracts", "password": "letmein-123", "max_downloads": 3}); tk = j["token"]; check("share created with 22-char token", len(tk) >= 22 and s == 200, j)
s, j, _ = anon.req("GET", f"/api/v1/public/shares/{tk}"); check("password-protected share reveals nothing before auth", j == {"requires_password": True, "authed": False, "mode": "view"}, j)
s, j, _ = anon.req("GET", f"/api/v1/public/shares/{tk}/list"); check("list blocked before auth", s == 401)
s, j, _ = anon.req("POST", f"/api/v1/public/shares/{tk}/auth", {"password": "wrong"}); check("wrong share password", s == 401)
s, j, _ = anon.req("POST", f"/api/v1/public/shares/{tk}/auth", {"password": "letmein-123"}); check("right share password sets cookie", s == 200 and any(k.startswith("stash_share_") for k in anon.cookies))
s, j, _ = anon.req("GET", f"/api/v1/public/shares/{tk}"); check("share info after auth", j["authed"] and j["is_dir"] and j["name"] == "Contracts", j)
s, j, _ = anon.req("GET", f"/api/v1/public/shares/{tk}/list"); check("list shared folder (no dotfiles)", sorted(i["name"] for i in j["items"]) == ["Hartley-roof-quote.pdf", "Ridgeline-roofing-bid.pdf", "Summit-roofing-estimate.pdf"], j)
s, j, _ = anon.req("GET", f"/api/v1/public/shares/{tk}/list?{q(path='/../Taxes')}"); check("share cannot escape its folder", s in (400, 403, 404), s)
s, j, _ = anon.req("GET", f"/api/v1/public/shares/{tk}/content?{q(path='/Hartley-roof-quote.pdf')}"); check("with a limit set, a preview counts too (the client's `download` flag decides nothing)", s == 200)
for i in range(2):
    s, _, body = anon.req("GET", f"/api/v1/public/shares/{tk}/content?{q(path='/Hartley-roof-quote.pdf', download=1)}"); check(f"download #{i+1}", s == 200 and body[:4] == b"%PDF")
s, j, _ = anon.req("GET", f"/api/v1/public/shares/{tk}/content?{q(path='/Hartley-roof-quote.pdf', download=1)}"); check("download limit enforced → 410", s == 410, s)
s, j, _ = a.req("GET", f"/api/v1/shares?{q(path=f'/{DRIVE}/Contracts')}"); check("share list shows views/downloads", j["items"] and j["items"][0]["downloads"] == 3 and j["items"][0]["views"] >= 1 and j["items"][0]["has_password"], j)
s, j, _ = a.req("DELETE", f"/api/v1/shares/{j['items'][0]['id']}"); s, j, _ = Client().req("GET", f"/api/v1/public/shares/{tk}"); check("revoked share → 404", s == 404)
s, j, _ = a.req("POST", "/api/v1/shares", {"path": f"/{DRIVE}/Archive", "expires_at": int(time.time()) - 10}); s, j, _ = Client().req("GET", f"/api/v1/public/shares/{j['token']}"); check("expired share → 410", s == 410, s)
s, j, _ = a.req("POST", "/api/v1/shares", {"path": f"/{DRIVE}/Uploads", "mode": "upload"}); dk = j["token"]; dc = Client()
s, j, _ = dc.req("GET", f"/api/v1/public/shares/{dk}"); check("dropbox share info", j["mode"] == "upload")
s, j, _ = dc.req("GET", f"/api/v1/public/shares/{dk}/list"); check("dropbox cannot list", s == 403)
s, j, _ = dc.req("PUT", f"/api/v1/public/shares/{dk}/upload?{q(name='from-guest.txt')}", raw=b"guest upload"); check("dropbox accepts upload", s == 200 and open(f"{ROOT_DIR}/Uploads/from-guest.txt").read() == "guest upload", j)
s, j, _ = dc.req("PUT", f"/api/v1/public/shares/{dk}/upload?{q(name='from-guest.txt')}", raw=b"second"); check("dropbox never overwrites", j["name"] != "from-guest.txt")
s, j, _ = dc.req("PUT", f"/api/v1/public/shares/{dk}/upload?{q(name='../../evil.txt')}", raw=b"x"); check("dropbox rejects traversal names", s == 400)
s, j, _ = dc.req("GET", f"/api/v1/public/shares/{dk}/content?{q(path='/from-guest.txt')}"); check("dropbox cannot download", s == 403)
s, j, _ = a.req("POST", "/api/v1/shares", {"path": f"/{DRIVE}/Home/notes.md", "mode": "upload"}); check("upload-only link on a file refused", s == 400)
s, j, _ = a.req("POST", "/api/v1/shares", {"path": f"/{DRIVE}/Photos"}); zt = j["token"]
s, _, body = Client().req("GET", f"/api/v1/public/shares/{zt}/zip"); z = zipfile.ZipFile(io.BytesIO(body)); check("public folder zip", {"Photos/beach.jpg", "Photos/sunset.jpg", "Photos/clip.mp4"} <= set(z.namelist()) and z.testzip() is None, z.namelist())

print("== zip download (ZIP64 stream)")
s, _, body, h = a.req("GET", f"/api/v1/files/zip?{q(path=f'/{DRIVE}/Home')}&{q(path=f'/{DRIVE}/Receipts')}", ret_headers=True)
z = zipfile.ZipFile(io.BytesIO(body)); names = z.namelist()
check("multi-path zip is valid", z.testzip() is None and "Home/notes.md" in names and "Receipts/2026-11-28-hardware.txt" in names, names[:5])
check("zip contents match disk", z.read("Home/notes.md") == open(f"{ROOT_DIR}/Home/notes.md", "rb").read())
check("zip has attachment filename", "attachment" in h["Content-Disposition"])

print("== webhooks (HMAC, filters, retries)")
got = []
class Recv(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"])); got.append((self.headers, body)); self.send_response(200); self.end_headers()
    def log_message(self, *a): pass
srv = http.server.HTTPServer(("127.0.0.1", 0), Recv); threading.Thread(target=srv.serve_forever, daemon=True).start()
port = srv.server_address[1]
s, j, _ = a.req("POST", "/api/v1/webhooks", {"url": f"http://127.0.0.1:{port}/hook", "events": ["file.created", "file.moved", "file.deleted"], "path_prefix": f"/{DRIVE}/Archive", "glob": "**/*.scan"}); hid, secret = j["id"], j["secret"]; check("webhook created", s == 200 and secret.startswith("whsec_"), j)
open(f"{ROOT_DIR}/Archive/ignored-by-glob.txt", "w").write("x"); open(f"{ROOT_DIR}/Uploads/wrong-prefix.scan", "w").write("x")
open(f"{ROOT_DIR}/Archive/invoice.scan", "w").write("scan data")
check("filtered event delivered (out-of-band file)", wait(lambda: len(got) >= 1, 20), len(got))
time.sleep(2)
hdrs, body = got[0]; ev = json.loads(body)
check("event payload", ev["event"] == "file.created" and ev["path"] == f"/{DRIVE}/Archive/invoice.scan" and ev["size"] == 9, ev)
check("only matching events delivered (glob + prefix)", len(got) == 1, [json.loads(b)["path"] for _, b in got])
check("HMAC-SHA256 signature valid", hdrs["X-Stash-Signature"] == "sha256=" + hmac.new(secret.encode(), body, hashlib.sha256).hexdigest())
s, j, _ = a.req("GET", f"/api/v1/webhooks/{hid}/deliveries"); check("delivery log", j["items"] and j["items"][0]["status"] == "delivered")
s, j, _ = a.req("POST", f"/api/v1/webhooks/{hid}/test"); check("ping test delivered", wait(lambda: any(json.loads(b)["event"] == "ping" for _, b in got), 10))
s, j, _ = a.req("POST", "/api/v1/webhooks", {"url": "http://127.0.0.1:1/dead", "events": ["ping"]}); dead = j["id"]; a.req("POST", f"/api/v1/webhooks/{dead}/test")
check("failing endpoint gets retried w/ backoff", wait(lambda: a.req("GET", f"/api/v1/webhooks/{dead}/deliveries")[1]["items"][0]["attempts"] >= 1, 15))
s, j, _ = a.req("GET", "/api/v1/webhooks"); st = {w["id"]: w["status"] for w in j["items"]}; check("webhook health statuses", st[hid] == "healthy" and st[dead] == "failing", st)
a.req("DELETE", f"/api/v1/webhooks/{dead}"); a.req("DELETE", f"/api/v1/webhooks/{hid}")

print("== TOTP 2FA")
s, j, _ = a.req("POST", "/api/v1/users", {"name": "carol", "password": "carols-password-1"}); c = Client(); c.login("carol", "carols-password-1")
s, j, _ = c.req("POST", "/api/v1/auth/totp/setup"); sec = j["secret"]
def totp(secret, t=None):
    t = int((t or time.time()) // 30); alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"
    bits = "".join(f"{alphabet.index(ch):05b}" for ch in secret); key = bytes(int(bits[i:i+8], 2) for i in range(0, len(bits) - len(bits) % 8, 8))
    d = hmac.new(key, struct.pack(">Q", t), hashlib.sha1).digest(); o = d[19] & 15
    return f"{(struct.unpack('>I', d[o:o+4])[0] & 0x7fffffff) % 1000000:06d}"
s, j, _ = c.req("POST", "/api/v1/auth/totp/enable", {"code": "000000"}); check("wrong TOTP code rejected", s == 400)
s, j, _ = c.req("POST", "/api/v1/auth/totp/enable", {"code": totp(sec)}); check("TOTP enabled", s == 200, j)
s, j = Client().login("carol", "carols-password-1"); check("login now requires 2FA", s == 401 and j["error"] == "totp_required")
s, j = Client().login("carol", "carols-password-1", "000000"); check("bad 2FA code rejected", s == 401)
s, j = Client().login("carol", "carols-password-1", totp(sec)); check("good 2FA code accepted", s == 200)
s, j, _ = a.req("GET", "/api/v1/users"); carol_id = next(u["id"] for u in j["users"] if u["name"] == "carol")
check("user list shows who has 2FA", next(u for u in j["users"] if u["id"] == carol_id)["totp_enabled"] is True)
b2 = Client(); b2.login("bob", "bobs-password-1")
s, _, _ = b2.req("PATCH", f"/api/v1/users/{carol_id}", {"reset_totp": True}); check("non-admin cannot reset 2FA", s == 403, s)
s, j = Client().login("carol", "carols-password-1"); check("2FA still required after a refused reset", s == 401 and j["error"] == "totp_required")
c2 = Client(); c2.login("carol", "carols-password-1", totp(sec))
s, _, _ = a.req("PATCH", f"/api/v1/users/{carol_id}", {"reset_totp": True}); check("admin resets a user's 2FA", s == 200)
s, _, _ = c2.req("GET", "/api/v1/auth/me"); check("reset signs the user out everywhere", s == 401)
c3 = Client(); s, j = c3.login("carol", "carols-password-1"); check("login works without a code after reset", s == 200)
s, j, _ = c3.req("GET", "/api/v1/auth/me"); check("2FA reported off after reset", j["user"]["totp_enabled"] is False)
s, j, _ = c3.req("POST", "/api/v1/auth/totp/setup"); check("user can enrol 2FA again after a reset", s == 200 and "secret" in j)
s, _, _ = c3.req("POST", "/api/v1/auth/totp/enable", {"code": totp(j["secret"])}); check("re-enrolled", s == 200)
s, j, _ = c3.req("POST", "/api/v1/auth/totp/setup"); check("setup refused while 2FA is on (a session alone cannot swap the secret)", s == 409, (s, j))
s, j = Client().login("carol", "carols-password-1"); check("2FA is still required after the refused setup", s == 401 and j["error"] == "totp_required")
s, _, _ = c3.req("POST", "/api/v1/auth/totp/disable", {"password": "carols-password-1"}); check("owner can still switch 2FA off with their password", s == 200)

print("== passkeys (a software authenticator stands in for the browser)")
try:
    from cryptography.hazmat.primitives.asymmetric import ec
    from cryptography.hazmat.primitives import hashes
    HAVE_CRYPTO = True
except Exception:
    HAVE_CRYPTO = False
    print("  skip  python 'cryptography' is not installed")

def b64u(b): return base64.urlsafe_b64encode(b).rstrip(b"=").decode()
def unb64u(t): return base64.urlsafe_b64decode(t + "=" * (-len(t) % 4))
def cbor(v):
    def head(m, n):
        if n < 24: return bytes([m << 5 | n])
        if n < 256: return bytes([m << 5 | 24, n])
        return bytes([m << 5 | 25]) + struct.pack(">H", n)
    if isinstance(v, int): return head(0, v) if v >= 0 else head(1, -1 - v)
    if isinstance(v, bytes): return head(2, len(v)) + v
    if isinstance(v, str): b = v.encode(); return head(3, len(b)) + b
    if isinstance(v, dict): return head(5, len(v)) + b"".join(cbor(k) + cbor(x) for k, x in v.items())
    raise TypeError(v)

if HAVE_CRYPTO:
    ORIGIN = f"{H.scheme}://{H.netloc}"
    class Authn:
        def __init__(self): self.key = ec.generate_private_key(ec.SECP256R1()); self.cred = os.urandom(32); self.counter = 0
        def create(self, opts, flags=0x45, origin=ORIGIN):
            pk = opts["publicKey"]; n = self.key.public_key().public_numbers()
            cose = cbor({1: 2, 3: -7, -1: 1, -2: n.x.to_bytes(32, "big"), -3: n.y.to_bytes(32, "big")})
            cd = json.dumps({"type": "webauthn.create", "challenge": pk["challenge"], "origin": origin}).encode()
            ad = hashlib.sha256(pk["rp"]["id"].encode()).digest() + bytes([flags]) + struct.pack(">I", 0) + bytes(16) + struct.pack(">H", len(self.cred)) + self.cred + cose
            return {"challenge_id": opts["challenge_id"], "id": b64u(self.cred), "name": "Test key",
                    "response": {"clientDataJSON": b64u(cd), "attestationObject": b64u(cbor({"fmt": "none", "attStmt": {}, "authData": ad})), "transports": ["internal"]}}
        def get(self, opts, flags=0x05, counter=None, handle=None, origin=ORIGIN, sign_with=None, **extra):
            pk = opts["publicKey"]
            self.counter = self.counter + 1 if counter is None else counter
            cd = json.dumps({"type": "webauthn.get", "challenge": pk["challenge"], "origin": origin}).encode()
            ad = hashlib.sha256(pk["rpId"].encode()).digest() + bytes([flags]) + struct.pack(">I", self.counter)
            sig = (sign_with or self.key).sign(ad + hashlib.sha256(cd).digest(), ec.ECDSA(hashes.SHA256()))
            r = {"clientDataJSON": b64u(cd), "authenticatorData": b64u(ad), "signature": b64u(sig)}
            if handle is not None: r["userHandle"] = b64u(handle)
            return {"challenge_id": opts["challenge_id"], "id": b64u(self.cred), "response": r, **extra}

    PWD = "carols-password-1"
    dev = Authn()
    c4 = Client(); c4.login("carol", PWD)
    s, j, _ = c4.req("GET", "/api/v1/auth/passkeys"); check("no passkeys to begin with", s == 200 and j["items"] == [])
    s, _, _ = c4.req("POST", "/api/v1/auth/passkeys/register/begin", {"password": "wrong-password"}); check("adding a passkey asks for the password again", s == 403, s)
    s, opts, _ = c4.req("POST", "/api/v1/auth/passkeys/register/begin", {"password": PWD})
    pk = opts.get("publicKey", {})
    check("creation options ask for a discoverable, user-verified ES256 passkey", s == 200 and pk["rp"]["id"] == H.hostname and pk["authenticatorSelection"]["residentKey"] == "required"
          and pk["authenticatorSelection"]["userVerification"] == "required" and pk["pubKeyCredParams"][0]["alg"] == -7 and pk["attestation"] == "none", opts)
    s, j, _ = Client().req("POST", "/api/v1/auth/passkeys/register/finish", dev.create(opts)); check("registering needs a signed-in session", s in (401, 403), s)
    bad = dev.create(opts, flags=0x41)  # no user verification
    s, j, _ = c4.req("POST", "/api/v1/auth/passkeys/register/finish", bad); check("a passkey that did not verify the person is refused", s == 400, (s, j))
    s, opts, _ = c4.req("POST", "/api/v1/auth/passkeys/register/begin", {"password": PWD})
    s, j, _ = c4.req("POST", "/api/v1/auth/passkeys/register/finish", dev.create(opts, origin="https://evil.example")); check("a request from another site is refused", s == 400, (s, j))
    s, opts, _ = c4.req("POST", "/api/v1/auth/passkeys/register/begin", {"password": PWD})
    s, j, _ = c4.req("POST", "/api/v1/auth/passkeys/register/finish", dev.create(opts)); check("passkey registered", s == 200 and j["name"] == "Test key", (s, j))
    s, j, _ = c4.req("POST", "/api/v1/auth/passkeys/register/finish", dev.create(opts)); check("a registration cannot be replayed", s == 400, (s, j))
    s, j, _ = c4.req("GET", "/api/v1/auth/passkeys"); pkid = j["items"][0]["id"]; check("passkey listed", len(j["items"]) == 1 and "pubkey" not in json.dumps(j))
    s, j, _ = c4.req("GET", "/api/v1/auth/me"); check("me reports the passkey count", j["user"]["passkeys"] == 1)
    s, opts, _ = c4.req("POST", "/api/v1/auth/passkeys/register/begin", {"password": PWD}); check("already-registered passkeys are excluded from new registrations", opts["publicKey"]["excludeCredentials"][0]["id"] == b64u(dev.cred))
    s, j, _ = c4.req("PATCH", f"/api/v1/auth/passkeys/{pkid}", {"name": "YubiKey"}); check("rename", s == 200)

    # second factor: password first, then the passkey
    s, j = Client().login("carol", PWD)
    check("a password alone no longer signs in once a passkey exists", s == 401 and j["error"] == "second_factor_required" and j["passkey"] is True and j["totp"] is False and j["ticket"], j)
    ticket = j["ticket"]
    s, opts, _ = Client().req("POST", "/api/v1/auth/passkeys/login/begin", {"ticket": "bogus"}); check("an unknown ticket is refused", s == 401, s)
    s, opts, _ = Client().req("POST", "/api/v1/auth/passkeys/login/begin", {"ticket": ticket})
    check("second-factor options list only this user's passkeys", s == 200 and [x["id"] for x in opts["publicKey"]["allowCredentials"]] == [b64u(dev.cred)], opts)
    cl = Client()
    s, j, _ = cl.req("POST", "/api/v1/auth/passkeys/login/finish", dev.get(opts, flags=0x01)); check("a passkey that did not verify the person is refused at sign-in", s == 400, (s, j))
    s, opts, _ = Client().req("POST", "/api/v1/auth/passkeys/login/begin", {"ticket": ticket})
    s, j, _ = cl.req("POST", "/api/v1/auth/passkeys/login/finish", dev.get(opts, sign_with=ec.generate_private_key(ec.SECP256R1()))); check("a signature from another key is refused", s == 401, (s, j))
    s, opts, _ = Client().req("POST", "/api/v1/auth/passkeys/login/begin", {"ticket": ticket})
    s, j, _ = cl.req("POST", "/api/v1/auth/passkeys/login/finish", dev.get(opts, ticket=ticket)); check("password + passkey signs in", s == 200 and "stash_session" in cl.cookies, (s, j))
    s, j, _ = cl.req("GET", "/api/v1/auth/me"); check("...as the right user", j["user"]["name"] == "carol")
    s, j, _ = Client().req("POST", "/api/v1/auth/passkeys/login/begin", {"ticket": ticket}); check("a ticket works once", s == 401, s)

    # passkey as the only factor
    s, opts, _ = Client().req("POST", "/api/v1/auth/passkeys/login/begin", {})
    check("passwordless options ask the device which passkey to use", s == 200 and opts["publicKey"]["allowCredentials"] == [] and opts["publicKey"]["userVerification"] == "required", opts)
    cl = Client(); fin = dev.get(opts, handle=carol_id.to_bytes(8, "big"))
    s, j, _ = cl.req("POST", "/api/v1/auth/passkeys/login/finish", fin); check("a passkey alone signs in", s == 200 and "stash_session" in cl.cookies, (s, j))
    s, j, _ = cl.req("GET", "/api/v1/auth/me"); check("...as the owner of that passkey", j["user"]["name"] == "carol")
    s, j, _ = Client().req("POST", "/api/v1/auth/passkeys/login/finish", fin); check("an assertion cannot be replayed", s == 400, (s, j))
    s, opts, _ = Client().req("POST", "/api/v1/auth/passkeys/login/begin", {})
    s, j, _ = Client().req("POST", "/api/v1/auth/passkeys/login/finish", dev.get(opts, handle=(carol_id + 1).to_bytes(8, "big"))); check("a user handle that disagrees with our record is refused", s == 401, (s, j))
    s, opts, _ = Client().req("POST", "/api/v1/auth/passkeys/login/begin", {})
    s, j, _ = Client().req("POST", "/api/v1/auth/passkeys/login/finish", dev.get(opts, counter=1)); check("a signature counter that goes backwards is refused (cloned key)", s == 401, (s, j))
    s, opts, _ = Client().req("POST", "/api/v1/auth/passkeys/login/begin", {})
    s, j, _ = Client().req("POST", "/api/v1/auth/passkeys/login/finish", dev.get(opts, tokens=True, counter=50)); check("a passkey sign-in can return tokens for apps", s == 200 and j.get("access_token") and j.get("refresh_token"), (s, j))
    s, opts, _ = Client().req("POST", "/api/v1/auth/passkeys/login/begin", {})
    s, j, _ = Client().req("POST", "/api/v1/auth/passkeys/login/finish", {**dev.get(opts, counter=60), "id": b64u(os.urandom(32))}); check("an unknown passkey is refused", s == 401, (s, j))

    # removing
    s, _, _ = c4.req("DELETE", f"/api/v1/auth/passkeys/{pkid}", {"password": "nope-nope-1"}); check("removing a passkey asks for the password", s == 403, s)
    s, _, _ = c4.req("DELETE", f"/api/v1/auth/passkeys/{pkid}", {"password": PWD}); check("passkey removed", s == 200)
    s, j = Client().login("carol", PWD); check("password alone works again once the last passkey is gone", s == 200)

    # with both a passkey and TOTP, either works as the second factor; an admin reset clears both
    s, opts, _ = c4.req("POST", "/api/v1/auth/passkeys/register/begin", {"password": PWD}); dev2 = Authn()
    s, _, _ = c4.req("POST", "/api/v1/auth/passkeys/register/finish", dev2.create(opts)); check("second passkey registered", s == 200)
    s, j, _ = c4.req("POST", "/api/v1/auth/totp/setup"); sec2 = j["secret"]; c4.req("POST", "/api/v1/auth/totp/enable", {"code": totp(sec2)})
    s, j = Client().login("carol", PWD); check("both factors are offered", s == 401 and j["totp"] is True and j["passkey"] is True, j)
    s, j = Client().login("carol", PWD, totp(sec2)); check("a TOTP code still works when a passkey exists", s == 200)
    s, j, _ = a.req("GET", "/api/v1/users"); check("user list shows passkey counts", next(u for u in j["users"] if u["id"] == carol_id)["passkeys"] == 1)
    s, _, _ = a.req("PATCH", f"/api/v1/users/{carol_id}", {"reset_totp": True}); check("admin 2FA reset", s == 200)
    s, j = Client().login("carol", PWD); check("a 2FA reset also removes passkeys, so the password works again", s == 200)
    s, j, _ = a.req("GET", "/api/v1/users"); check("no passkeys left after the reset", next(u for u in j["users"] if u["id"] == carol_id)["passkeys"] == 0)

print("== refresh tokens")
s, _, _ = a.req("POST", "/api/v1/users", {"name": "dora", "password": "doras-password-1"})
cl = Client(); s, tp, _ = cl.req("POST", "/api/v1/auth/login", {"name": "dora", "password": "doras-password-1", "tokens": True})
check("signing in with tokens: true returns an access and refresh token", s == 200 and tp["token_type"] == "Bearer" and tp["expires_in"] == 900 and tp["refresh_token"].startswith("srt_") and tp["access_token"].startswith("sat_") and "stash_session" not in cl.cookies, tp)
t1 = Client(token=tp["access_token"]); s, j, _ = t1.req("GET", "/api/v1/auth/me"); check("the access token authenticates as the user", s == 200 and j["user"]["name"] == "dora")
s, j, _ = t1.req("GET", f"/api/v1/files?{q(path='/')}"); check("...and reaches the API like a session", s == 200, s)
s, _, _ = t1.req("POST", "/api/v1/auth/password", {"current": "doras-password-1", "new": "doras-password-2"}); check("account changes still need a real session, not a token", s == 403, s)
s, tp2, _ = Client().req("POST", "/api/v1/auth/refresh", {"refresh_token": tp["refresh_token"]})
check("refreshing returns a new pair", s == 200 and tp2["refresh_token"] != tp["refresh_token"] and tp2["access_token"] != tp["access_token"], tp2)
s, _, _ = t1.req("GET", "/api/v1/auth/me"); check("the old access token stops working once rotated", s == 401, s)
s, _, _ = Client(token=tp2["access_token"]).req("GET", "/api/v1/auth/me"); check("the new access token works", s == 200)
s, _, _ = Client().req("POST", "/api/v1/auth/refresh", {"refresh_token": "srt_" + "0" * 64}); check("a made-up refresh token is refused", s == 401, s)
s, tp3, _ = Client().req("POST", "/api/v1/auth/refresh", {"refresh_token": tp2["refresh_token"]}); check("rotation can continue", s == 200)
s, j, _ = Client().req("POST", "/api/v1/auth/refresh", {"refresh_token": tp2["refresh_token"]}); check("replaying a used refresh token is refused", s == 401, (s, j))
s, _, _ = Client().req("POST", "/api/v1/auth/refresh", {"refresh_token": tp3["refresh_token"]}); check("...and ends the whole sign-in (the thief's and the owner's copy both die)", s == 401, s)
s, _, _ = Client(token=tp3["access_token"]).req("GET", "/api/v1/auth/me"); check("...including its access token", s == 401, s)
s, j, _ = a.req("GET", "/api/v1/admin/audit?limit=200"); check("replay is audited", any(x["action"] == "token.reuse" for x in j["items"]))
cl = Client(); s, tp, _ = cl.req("POST", "/api/v1/auth/login", {"name": "dora", "password": "doras-password-1", "tokens": True})
s, _, _ = Client().req("POST", "/api/v1/auth/revoke", {"refresh_token": tp["refresh_token"]}); check("revoke ends a token sign-in", s == 200)
s, _, _ = Client().req("POST", "/api/v1/auth/refresh", {"refresh_token": tp["refresh_token"]}); check("revoked refresh token is dead", s == 401)
s, _, _ = Client(token=tp["access_token"]).req("GET", "/api/v1/auth/me"); check("revoked access token is dead", s == 401)
cl = Client(); s, tp, _ = cl.req("POST", "/api/v1/auth/login", {"name": "dora", "password": "doras-password-1", "tokens": True})
dora_id = next(u["id"] for u in a.req("GET", "/api/v1/users")[1]["users"] if u["name"] == "dora")
a.req("PATCH", f"/api/v1/users/{dora_id}", {"password": "doras-password-2"})
s, _, _ = Client().req("POST", "/api/v1/auth/refresh", {"refresh_token": tp["refresh_token"]}); check("an admin password reset ends token sign-ins", s == 401, s)
cl = Client(); s, tp, _ = cl.req("POST", "/api/v1/auth/login", {"name": "dora", "password": "doras-password-2", "tokens": True})
a.req("PATCH", f"/api/v1/users/{dora_id}", {"disabled": True})
s, _, _ = Client(token=tp["access_token"]).req("GET", "/api/v1/auth/me"); check("disabling a user kills their access tokens", s == 401, s)
s, _, _ = Client().req("POST", "/api/v1/auth/refresh", {"refresh_token": tp["refresh_token"]}); check("...and their refresh tokens", s == 401, s)

print("== native app sign-in via the browser (PKCE)")
def pkce():
    v = b64u(os.urandom(32)); return v, b64u(hashlib.sha256(v.encode()).digest())
ver, chal = pkce()
s, _, _ = Client().req("POST", "/api/v1/auth/app-code", {"challenge": chal}); check("minting a code needs a signed-in browser session", s in (401, 403), s)
s, _, _ = a.req("POST", "/api/v1/auth/app-code", {"challenge": "short"}); check("a malformed challenge is refused", s == 400, s)
s, j, _ = a.req("POST", "/api/v1/auth/app-code", {"challenge": chal}); code = j.get("code"); check("a signed-in session gets a one-time code", s == 200 and code, (s, j))
s, j, _ = Client().req("POST", "/api/v1/auth/app-token", {"code": code, "code_verifier": b64u(os.urandom(32))}); check("the wrong verifier is refused", s == 401, (s, j))
s, j, _ = Client().req("POST", "/api/v1/auth/app-token", {"code": code, "code_verifier": ver}); check("...and that attempt burned the code", s == 401, (s, j))
s, j, _ = a.req("POST", "/api/v1/auth/app-code", {"challenge": chal}); code = j["code"]
s, tp, _ = Client().req("POST", "/api/v1/auth/app-token", {"code": code, "code_verifier": ver}); check("the right verifier redeems it for tokens", s == 200 and tp["access_token"] and tp["refresh_token"], (s, tp))
s, j, _ = Client(token=tp["access_token"]).req("GET", "/api/v1/auth/me"); check("...which sign in as the account", s == 200 and j["user"]["name"] == ADMIN)
s, j, _ = Client().req("POST", "/api/v1/auth/app-token", {"code": code, "code_verifier": ver}); check("a code works once", s == 401, (s, j))
s, _, _ = Client(token=tp["access_token"]).req("POST", "/api/v1/auth/app-code", {"challenge": chal}); check("a token cannot mint further codes", s == 403, s)

print("== sharing with other users")
def put(client, path, data=b"x"):
    parts = path.strip("/").split("/")
    for i in range(2, len(parts)): client.req("POST", "/api/v1/files/mkdir", {"path": "/" + "/".join(parts[:i])})
    return client.req("PUT", f"/api/v1/files/content?{q(path=path)}", raw=data)
put(a, f"/{DRIVE}/Collab/Plan/notes.txt", b"plan v1"); put(a, f"/{DRIVE}/Collab/Plan/more.txt", b"more"); put(a, f"/{DRIVE}/Collab/Other/o.txt", b"other")
mk = lambda n: (lambda r: (r[1]["id"], Client()))(a.req("POST", "/api/v1/users", {"name": n, "password": n + "s-password-1"}))
olga_id, o = mk("olga"); pete_id, pe = mk("pete"); ro_id, ro = mk("rita")
for c_, n_ in ((o, "olga"), (pe, "pete"), (ro, "rita")): c_.login(n_, n_ + "s-password-1")
a.req("PUT", f"/api/v1/users/{olga_id}/grants", [{"drive": DRIVE, "path": "/Collab", "level": "write"}])
a.req("PUT", f"/api/v1/users/{ro_id}/grants", [{"drive": DRIVE, "path": "/Collab", "level": "read"}])
PLAN = f"/{DRIVE}/Collab/Plan"
s, _, _ = pe.req("GET", f"/api/v1/files?{q(path=PLAN)}"); check("before sharing, pete cannot see the folder", s in (403, 404), s)
s, j, _ = pe.req("GET", "/api/v1/directory/users"); names = [u["name"] for u in j["users"]]; check("people can be picked from the directory (not including yourself)", "olga" in names and "pete" not in names, names)
s, _, _ = o.req("POST", "/api/v1/shares/users", {"path": f"/{DRIVE}/Taxes", "user": "pete", "level": "read"}); check("you cannot share what you cannot access", s in (403, 404), s)
s, _, _ = o.req("POST", "/api/v1/shares/users", {"path": PLAN, "user": "olga", "level": "read"}); check("you cannot share with yourself", s == 400, s)
s, _, _ = o.req("POST", "/api/v1/shares/users", {"path": PLAN, "user": "admin", "level": "read"}); check("sharing with an administrator is pointless and refused", s == 400, s)
s, _, _ = o.req("POST", "/api/v1/shares/users", {"path": PLAN, "user": "nobody-here", "level": "read"}); check("an unknown person is refused", s == 404, s)
s, _, _ = o.req("POST", "/api/v1/shares/users", {"path": PLAN, "user": "pete", "level": "admin"}); check("only read or write exist", s == 400, s)
s, _, _ = ro.req("POST", "/api/v1/shares/users", {"path": PLAN, "user": "pete", "level": "write"}); check("read-only people cannot hand out write access", s == 403, s)
s, j, _ = o.req("POST", "/api/v1/shares/users", {"path": PLAN, "user": "pete", "level": "read"}); sid = j.get("id"); check("olga shares a folder with pete (read)", s == 200 and sid, (s, j))
s, j, _ = pe.req("GET", f"/api/v1/files?{q(path=PLAN)}"); check("pete can now see it", s == 200 and sorted(i["name"] for i in j["items"]) == ["more.txt", "notes.txt"], (s, j))
s, _, body = pe.req("GET", f"/api/v1/files/content?{q(path=PLAN + '/notes.txt')}"); check("...and read a file in it", s == 200 and body == b"plan v1", s)
s, _, _ = pe.req("GET", f"/api/v1/files?{q(path=f'/{DRIVE}/Collab/Other')}"); check("...but not its siblings", s in (403, 404), s)
s, j, _ = pe.req("GET", f"/api/v1/files?{q(path=f'/{DRIVE}/Collab')}"); check("the parent is only a stepping stone to it", s == 200 and j["traverse_only"] is True and [i["name"] for i in j["items"]] == ["Plan"], (s, j))
s, _, _ = put(pe, PLAN + "/notes.txt", b"pete's edit"); check("read access cannot write", s == 403, s)
s, j, _ = pe.req("GET", "/api/v1/search?" + q(q="plan")); check("search respects the share", s == 200, s)
s, j, _ = pe.req("GET", "/api/v1/shares/users"); w = j["with_me"]; check("it shows up under shared with me", len(w) == 1 and w[0]["path"] == PLAN and w[0]["owner"]["name"] == "olga" and w[0]["effective"] == "read" and w[0]["is_dir"] is True, j)
s, j, _ = o.req("GET", "/api/v1/shares/users"); check("...and under shared by olga", [x["user"]["name"] for x in j["by_me"]] == ["pete"], j)
s, _, _ = pe.req("POST", "/api/v1/shares/users", {"path": PLAN, "user": "rita", "level": "read"}); check("shares do not chain: pete cannot pass it on", s == 403, s)
s, _, _ = pe.req("PATCH", f"/api/v1/shares/users/{sid}", {"level": "write"}); check("a recipient cannot raise their own access", s == 404, s)
s, _, _ = o.req("PATCH", f"/api/v1/shares/users/{sid}", {"level": "write"}); check("the owner can raise it to write", s == 200, s)
s, _, _ = put(pe, PLAN + "/notes.txt", b"pete's edit"); check("pete can now write", s == 200, s)
s, _, body = o.req("GET", f"/api/v1/files/content?{q(path=PLAN + '/notes.txt')}"); check("and olga sees the change", body == b"pete's edit", body)
s, _, _ = o.req("POST", "/api/v1/shares/users", {"path": PLAN, "user": "pete", "level": "read"}); s2, j, _ = pe.req("GET", "/api/v1/shares/users")
check("sharing again updates the same share instead of adding another", s == 200 and len(j["with_me"]) == 1 and j["with_me"][0]["level"] == "read", j)
a.req("PUT", f"/api/v1/users/{olga_id}/grants", [{"drive": DRIVE, "path": "/Collab/Other", "level": "write"}])
s, _, _ = pe.req("GET", f"/api/v1/files?{q(path=PLAN)}"); check("when the sharer loses the access, the share stops working", s in (403, 404), s)
s, j, _ = pe.req("GET", "/api/v1/shares/users"); check("...and disappears from shared with me", j["with_me"] == [], j)
a.req("PUT", f"/api/v1/users/{olga_id}/grants", [{"drive": DRIVE, "path": "/Collab", "level": "read"}])
s, j, _ = pe.req("GET", f"/api/v1/files?{q(path=PLAN)}"); check("a share is capped at what the sharer still has", s == 200, s)
s, _, _ = o.req("PATCH", f"/api/v1/shares/users/{sid}", {"level": "write"}); check("...and cannot be raised above it", s == 403, s)
a.req("PUT", f"/api/v1/users/{olga_id}/grants", [{"drive": DRIVE, "path": "/Collab", "level": "write"}])
a.req("PATCH", f"/api/v1/users/{olga_id}", {"disabled": True}); s, _, _ = pe.req("GET", f"/api/v1/files?{q(path=PLAN)}"); check("a disabled sharer's shares stop", s in (403, 404), s)
a.req("PATCH", f"/api/v1/users/{olga_id}", {"disabled": False})
o.login("olga", "olgas-password-1")  # disabling ends her sessions
s, _, _ = pe.req("GET", f"/api/v1/files?{q(path=PLAN)}"); check("...and resume when they are re-enabled", s == 200, s)
a.req("PUT", f"/api/v1/users/{pete_id}/grants", [{"drive": DRIVE, "path": "/Collab/Plan", "level": "none"}])
s, _, _ = pe.req("GET", f"/api/v1/files?{q(path=PLAN)}"); check("an admin's explicit deny on the same path beats a share", s in (403, 404), s)
a.req("PUT", f"/api/v1/users/{pete_id}/grants", [])
s, _, _ = ro.req("DELETE", f"/api/v1/shares/users/{sid}"); check("an unrelated user cannot remove it", s == 404, s)
s, _, _ = pe.req("DELETE", f"/api/v1/shares/users/{sid}"); check("the recipient can leave a share", s == 200, s)
s, _, _ = pe.req("GET", f"/api/v1/files?{q(path=PLAN)}"); check("...which ends their access", s in (403, 404), s)
s, j, _ = o.req("POST", "/api/v1/shares/users", {"path": PLAN + "/notes.txt", "user": "pete", "level": "read"}); sid2 = j["id"]
s, _, body = pe.req("GET", f"/api/v1/files/content?{q(path=PLAN + '/notes.txt')}"); check("a single file can be shared", s == 200 and body, s)
s, _, _ = pe.req("GET", f"/api/v1/files/content?{q(path=PLAN + '/more.txt')}"); check("...without exposing its neighbours", s in (403, 404), s)
s, _, _ = o.req("DELETE", f"/api/v1/shares/users/{sid2}"); s, _, _ = pe.req("GET", f"/api/v1/files/content?{q(path=PLAN + '/notes.txt')}"); check("the owner can stop sharing", s in (403, 404), s)
s, j, _ = a.req("GET", "/api/v1/admin/audit?limit=300"); check("sharing is audited", any(x["action"] == "share.user" for x in j["items"]))

print("== document editor (txt, markdown, docx)")
import xml.etree.ElementTree as ET
D = f"/{DRIVE}/Docs"
a.req("POST", "/api/v1/files/mkdir", {"path": D})
def dopen(c, path): return c.req("GET", "/api/v1/docs/open?" + q(path=path))
def dsave(c, path, html, **kw): return c.req("PUT", "/api/v1/docs/save?" + q(path=path), {"html": html, **kw})
for ext in ("txt", "md", "docx"):
    s, j, _ = a.req("POST", "/api/v1/docs/new", {"path": f"{D}/blank.{ext}"}); check(f"create a blank .{ext}", s == 200 and j["etag"], (s, j))
s, _, _ = a.req("POST", "/api/v1/docs/new", {"path": f"{D}/blank.txt"}); check("creating over an existing file is refused", s == 409, s)
s, _, _ = a.req("POST", "/api/v1/docs/new", {"path": f"{D}/x.exe"}); check("only supported types can be created", s == 400, s)
s, _, _ = a.req("POST", "/api/v1/docs/new", {"path": f"{D}/nope/deep.txt"}); check("...in a folder that exists", s == 404, s)
check("a blank txt is a zero-byte file", os.path.getsize(f"{ROOT_DIR}/Docs/blank.txt") == 0)
z = zipfile.ZipFile(f"{ROOT_DIR}/Docs/blank.docx"); bad = []
for n in z.namelist():
    try: ET.fromstring(z.read(n))
    except Exception as e: bad.append((n, str(e)))
check("a new docx is a well-formed Word package", not bad and "word/document.xml" in z.namelist() and z.namelist()[0] == "[Content_Types].xml", bad)

# plain text
os.makedirs(f"{ROOT_DIR}/Docs", exist_ok=True)
open(f"{ROOT_DIR}/Docs/note.txt", "w").write("first line\n\nthird line\n")
s, j, _ = dopen(a, f"{D}/note.txt"); et = j["etag"]
check("open txt: one paragraph per line", s == 200 and j["format"] == "txt" and j["html"] == "<p>first line</p><p></p><p>third line</p>" and j["writable"] is True, j)
s, j, _ = dsave(a, f"{D}/note.txt", "<h1>Title</h1><p>some <strong>bold</strong> text</p><ul><li><p>a</p></li></ul>", etag=et); check("save txt", s == 200, (s, j))
check("formatting is flattened to plain lines", open(f"{ROOT_DIR}/Docs/note.txt").read() == "Title\nsome bold text\n- a\n", repr(open(f"{ROOT_DIR}/Docs/note.txt").read()))
s, j, _ = dsave(a, f"{D}/note.txt", "<p>again</p>", etag=et); check("a stale etag is refused instead of overwriting", s == 409 and j["error"] == "conflict", (s, j))
check("...and the file was left alone", open(f"{ROOT_DIR}/Docs/note.txt").read().startswith("Title"))
s, j, _ = dsave(a, f"{D}/note.txt", "<p>again</p>"); check("a save with no etag is refused too", s == 409, s)
s, j, _ = dsave(a, f"{D}/note.txt", "<p>forced</p>", etag=et, force=True); check("force overwrites", s == 200 and open(f"{ROOT_DIR}/Docs/note.txt").read() == "forced\n", (s, j))
s, j, _ = dsave(a, f"{D}/note.txt", "<p>copy</p>", etag="x", copy=True); check("save as a copy leaves the original", s == 200 and j["copy"] and j["name"] == "note (edited).txt" and open(f"{ROOT_DIR}/Docs/note.txt").read() == "forced\n", (s, j))
s, j, _ = a.req("GET", "/api/v1/files?" + q(path=D)); check("the new file is listed straight away", "note (edited).txt" in [i["name"] for i in j["items"]], [i["name"] for i in j["items"]])

# markdown
md = "# Plan\n\nSome **bold** and *italic* text.\n\n- one\n- two\n"
open(f"{ROOT_DIR}/Docs/plan.md", "w").write(md)
s, j, _ = dopen(a, f"{D}/plan.md"); et = j["etag"]
check("open md as editor html", s == 200 and j["html"] == "<h1>Plan</h1><p>Some <strong>bold</strong> and <em>italic</em> text.</p><ul><li><p>one</p></li><li><p>two</p></li></ul>" and not j["lossy"], j)
s, j, _ = dsave(a, f"{D}/plan.md", j["html"], etag=et); check("save md", s == 200, (s, j))
check("an untouched markdown document is written back identically", open(f"{ROOT_DIR}/Docs/plan.md").read() == md, repr(open(f"{ROOT_DIR}/Docs/plan.md").read()))
s, j, _ = dsave(a, f"{D}/plan.md", "<h2>New</h2><p><a href=\"https://e.com\">x</a> <a href=\"javascript:alert(1)\">bad</a> <script>alert(1)</script><img src=x onerror=alert(1)></p>", etag=j["etag"])
t = open(f"{ROOT_DIR}/Docs/plan.md").read(); check("scripts, handlers, images and javascript: links never reach the file", "script" not in t and "onerror" not in t and "javascript" not in t and "[x](https://e.com)" in t, t)

# docx
html = "<h1>Report</h1><p>Intro with <strong>bold</strong>, <em>italic</em> and a <a href=\"https://example.com\">link</a>.</p><ol><li><p>first</p></li><li><p>second</p></li></ol><table><tbody><tr><td><p>a</p></td><td><p>b</p></td></tr></tbody></table>"
s, j, _ = dopen(a, f"{D}/blank.docx"); et = j["etag"]
s, j, _ = dsave(a, f"{D}/blank.docx", html, etag=et); check("save docx", s == 200 and j["size"] > 1000, (s, j))
z = zipfile.ZipFile(f"{ROOT_DIR}/Docs/blank.docx"); bad = []
for n in z.namelist():
    try: ET.fromstring(z.read(n))
    except Exception as e: bad.append((n, str(e)))
doc_xml = z.read("word/document.xml").decode()
check("the docx is well-formed with real headings, lists, a table and a hyperlink", not bad and "Heading1" in doc_xml and "<w:numPr>" in doc_xml and "<w:tbl>" in doc_xml and "<w:hyperlink" in doc_xml and "https://example.com" in z.read("word/_rels/document.xml.rels").decode(), bad)
s, j, _ = dopen(a, f"{D}/blank.docx"); check("and it reopens as the same document", j["html"] == html and not j["lossy"], j["html"])
# a docx with things the editor cannot keep is flagged
buf = io.BytesIO(); zf = zipfile.ZipFile(buf, "w")
zf.writestr("word/document.xml", '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>hello</w:t></w:r><w:r><w:drawing/></w:r></w:p></w:body></w:document>'); zf.writestr("word/media/image1.png", b"x"); zf.close()
open(f"{ROOT_DIR}/Docs/foreign.docx", "wb").write(buf.getvalue())
s, j, _ = dopen(a, f"{D}/foreign.docx"); check("a docx with images is flagged as lossy", s == 200 and j["lossy"] and any("images" in w for w in j["warnings"]) and "hello" in j["html"], j)
open(f"{ROOT_DIR}/Docs/broken.docx", "wb").write(b"definitely not a zip")
s, _, _ = dopen(a, f"{D}/broken.docx"); check("a corrupt docx is a clean error", s == 400, s)
s, _, _ = dopen(a, f"{D}/blank.exe"); check("unsupported types are refused", s in (400, 404), s)

# permissions and sharing
a.req("PUT", f"/api/v1/users/{ro_id}/grants", [{"drive": DRIVE, "path": "/Docs", "level": "read"}])
s, j, _ = dopen(ro, f"{D}/plan.md"); check("a read-only user can open a document but is told it is not writable", s == 200 and j["writable"] is False, (s, j))
s, _, _ = dsave(ro, f"{D}/plan.md", "<p>x</p>", force=True); check("...and cannot save it", s == 403, s)
s, _, _ = ro.req("POST", "/api/v1/docs/new", {"path": f"{D}/mine.txt"}); check("...or create one there", s == 403, s)
a.req("PUT", f"/api/v1/users/{ro_id}/grants", [])
s, j, _ = o.req("POST", "/api/v1/shares/users", {"path": f"{D}/plan.md", "user": "rita", "level": "write"}); check("(olga cannot share Docs, which she has no access to)", s in (403, 404), s)
a.req("PUT", f"/api/v1/users/{olga_id}/grants", [{"drive": DRIVE, "path": "/Docs", "level": "write"}])
s, j, _ = o.req("POST", "/api/v1/shares/users", {"path": f"{D}/plan.md", "user": "rita", "level": "write"}); rid = j["id"]
s, j, _ = dopen(ro, f"{D}/plan.md"); check("a document shared with write access is editable by the recipient", s == 200 and j["writable"] is True, (s, j))
s, _, _ = dsave(ro, f"{D}/plan.md", "<p>edited by rita</p>", etag=j["etag"]); check("...and they can save it", s == 200 and open(f"{ROOT_DIR}/Docs/plan.md").read() == "edited by rita\n")
s, _, _ = o.req("PATCH", f"/api/v1/shares/users/{rid}", {"level": "read"}); s, j, _ = dopen(ro, f"{D}/plan.md"); check("downgrading the share makes it read-only again", j["writable"] is False, j)

print("== reverse proxy: client address")
if os.environ.get("STASH_E2E_TRUSTED_PROXY"):
    s, j, _ = Client().req("POST", "/api/v1/auth/login", {"name": "nobody-proxy", "password": "wrongwrong"}, headers={"X-Forwarded-For": "198.51.100.23"})
    s, j, _ = a.req("GET", "/api/v1/admin/audit?limit=200")
    check("audit log records the forwarded client address from a trusted proxy", any(x["action"] == "login.failed" and x["ip"] == "198.51.100.23" for x in j["items"]), [x["ip"] for x in j["items"]][:5])
    s, j, _ = Client().req("POST", "/api/v1/auth/login", {"name": "nobody-proxy2", "password": "wrongwrong"}, headers={"X-Forwarded-For": "203.0.113.5, 198.51.100.77"})
    s, j, _ = a.req("GET", "/api/v1/admin/audit?limit=200")
    check("a client-supplied fake address cannot override the proxy's", any(x["action"] == "login.failed" and x["ip"] == "198.51.100.77" for x in j["items"]) and not any(x["ip"] == "203.0.113.5" for x in j["items"]))
else:
    print("  (skipped: server not started with STASH_TRUSTED_PROXIES; tests/run_e2e.sh does this)")

print("== Ask (RAG) with a mock OpenAI-compatible provider")
llm_prompts = []
class LLM(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"]))); llm_prompts.append(body)
        self.send_response(200); self.send_header("Content-Type", "text/event-stream"); self.end_headers()
        for tok in ["The lowest quote was ", "$14,200 from Hartley Roofing ", "[1]."]:
            self.wfile.write(f"data: {json.dumps({'choices': [{'delta': {'content': tok}}]})}\n\n".encode()); self.wfile.flush()
        self.wfile.write(b"data: [DONE]\n\n")
    def log_message(self, *a): pass
lsrv = http.server.HTTPServer(("127.0.0.1", 0), LLM); threading.Thread(target=lsrv.serve_forever, daemon=True).start()
s, j, _ = a.req("GET", "/api/v1/auth/me"); check("Ask hidden when no provider configured", j["ai"]["enabled"] is False)
s, j, _ = a.req("POST", "/api/v1/ask", {"q": "lowest roof quote?"}); check("ask refused without provider", s == 400)
s, j, _ = a.req("PUT", "/api/v1/admin/settings", {"provider": "openai_compat", "endpoint": f"http://127.0.0.1:{lsrv.server_address[1]}", "model": "mock", "local_only": True, "load_threshold": 100}); check("configure provider", s == 200, j)
s, j, _ = a.req("GET", "/api/v1/auth/me"); check("Ask enabled; local-only indicator", j["ai"]["enabled"] and not j["ai"]["leaves_network"] and j["ai"]["local_only"], j["ai"])
s, _, body = a.req("POST", "/api/v1/ask", {"q": "What was the lowest roof quote?"}); txt = body.decode()
check("SSE: sources, deltas, done", "event: sources" in txt and "event: delta" in txt and "event: done" in txt, txt[:300])
check("SSE streamed answer w/ citation", "14,200" in txt and "[1]" in txt)
src = json.loads(txt.split("event: sources\ndata: ")[1].split("\n")[0]); check("sources cite the Hartley PDF", any(x["name"] == "Hartley-roof-quote.pdf" for x in src["sources"]), [x["name"] for x in src["sources"]])
check("provider received numbered sources in prompt", "Sources:" in llm_prompts[-1]["messages"][-1]["content"] and "[1]" in llm_prompts[-1]["messages"][-1]["content"])
s, _, body = a.req("POST", "/api/v1/ask", {"q": "what are the launch codes swordfish"}); check(".stash-noai files never reach the LLM context", "secret-plan.md" not in body.decode() and not any("swordfish" in m["content"] for m in llm_prompts[-1]["messages"]) if body.decode().count("event: sources") else True)
n = len(llm_prompts); s, _, body = b.req("POST", "/api/v1/ask", {"q": "What was the lowest roof quote?"}) if False else (0, 0, b"")
s, j, _ = a.req("PUT", f"/api/v1/users/{bob_id}/grants", [{"drive": DRIVE, "path": "/Home", "level": "read"}]); bb = Client(); bb.login("bob", "bobs-password-1")
s, _, body = bb.req("POST", "/api/v1/ask", {"q": "What was the lowest roof quote?"}); check("ACLs enforced at retrieval (bob never gets Contracts)", "Hartley-roof-quote.pdf" not in body.decode() and "Contracts" not in llm_prompts[-1]["messages"][-1]["content"])
s, j, _ = a.req("PUT", "/api/v1/admin/settings", {"provider": "anthropic", "endpoint": "", "local_only": True}); s, j, _ = a.req("POST", "/api/v1/ask", {"q": "x"}); check("local-only hard-blocks cloud providers", s == 403, (s, j))
s, j, _ = a.req("GET", "/api/v1/auth/me"); check("UI sees provider as blocked", j["ai"]["blocked"] is True)
s, j, _ = a.req("PUT", "/api/v1/admin/settings", {"provider": "openai_compat", "endpoint": "https://api.openai.com", "local_only": False, "api_key": "sk-test"}); s, j, _ = a.req("GET", "/api/v1/auth/me"); check("cloud provider flagged as leaving the network", j["ai"]["leaves_network"] is True, j["ai"])
s, j, _ = a.req("GET", "/api/v1/admin/settings"); check("API key never returned", "sk-test" not in json.dumps(j) and j["ai"]["has_api_key"])
a.req("PUT", "/api/v1/admin/settings", {"provider": "none", "clear_api_key": True, "local_only": True})

print("== access-control regressions (code review)")
put(a, f"/{DRIVE}/Shared/Open/a.txt", b"open data"); put(a, f"/{DRIVE}/Shared/Secret/s.txt", b"top secret")
s, j, _ = a.req("POST", "/api/v1/users", {"name": "erin", "password": "erins-password-1"}); erin_id = j["id"]
s, j, _ = a.req("PUT", f"/api/v1/users/{erin_id}/grants", [{"drive": DRIVE, "path": "/Shared", "level": "read"}, {"drive": DRIVE, "path": "/Shared/Secret", "level": "none"}, {"drive": DRIVE, "path": "/Uploads", "level": "write"}, {"drive": DRIVE, "path": "/Home", "level": "read"}])
e = Client(); s, j = e.login("erin", "erins-password-1"); check("erin (read Shared, none on Shared/Secret) logs in", s == 200)
s, j, _ = e.req("GET", f"/api/v1/files/content?{q(path=f'/{DRIVE}/Shared/Secret/s.txt')}"); check("erin cannot read the denied file directly", s in (403, 404), s)
s, _, body = e.req("GET", f"/api/v1/files/zip?{q(path=f'/{DRIVE}/Shared')}"); zn = zipfile.ZipFile(io.BytesIO(body)).namelist()
check("zip of a readable folder leaves out its denied subfolder", "Shared/Open/a.txt" in zn and not any("Secret" in n for n in zn), zn)
s, j, _ = e.req("POST", "/api/v1/files/copy", {"paths": [f"/{DRIVE}/Shared"], "dest": f"/{DRIVE}/Uploads"})
check("copying a folder does not copy its denied subfolder", j["done"] and os.path.exists(f"{ROOT_DIR}/Uploads/Shared/Open/a.txt") and not os.path.exists(f"{ROOT_DIR}/Uploads/Shared/Secret"), j)
s, j, _ = e.req("POST", "/api/v1/shares", {"path": f"/{DRIVE}/Shared"}); sk = j["token"]; pc = Client()
s, j, _ = pc.req("GET", f"/api/v1/public/shares/{sk}/list"); check("public link hides the creator's denied subfolder", [i["name"] for i in j["items"]] == ["Open"], j)
s, j, _ = pc.req("GET", f"/api/v1/public/shares/{sk}/content?{q(path='/Secret/s.txt', download=1)}"); check("public link cannot fetch it by path either", s in (403, 404), s)
s, _, body = pc.req("GET", f"/api/v1/public/shares/{sk}/zip"); zn = zipfile.ZipFile(io.BytesIO(body)).namelist(); check("public zip leaves it out", "Shared/Open/a.txt" in zn and not any("Secret" in n for n in zn), zn)
s, j, _ = a.req("GET", f"/api/v1/shares?{q(path=f'/{DRIVE}/Shared')}"); check("admin sees everyone's links on a path", any(i["token"] == sk for i in j["items"]))
s, j, _ = a.req("PUT", f"/api/v1/users/{erin_id}/grants", [{"drive": DRIVE, "path": "/Home", "level": "read"}]); s, j, _ = pc.req("GET", f"/api/v1/public/shares/{sk}/list")
check("a link stops working once its creator loses access to the folder", s == 404, s)

print("== share management regressions (code review)")
s, j, _ = e.req("POST", "/api/v1/shares", {"path": f"/{DRIVE}/Home"}); htok = j["token"]
s, j, _ = e.req("GET", f"/api/v1/shares?{q(path=f'/{DRIVE}/Home')}"); hid = next(i["id"] for i in j["items"] if i["token"] == htok)
s, j, _ = e.req("PATCH", f"/api/v1/shares/{hid}", {"mode": "upload"}); check("a read-only user cannot turn their link into an upload dropbox", s == 403, (s, j))
s, j, _ = Client().req("PUT", f"/api/v1/public/shares/{htok}/upload?{q(name='pwn.txt')}", raw=b"x"); check("...so anonymous uploads stay refused", s == 403 and not os.path.exists(f"{ROOT_DIR}/Home/pwn.txt"), s)
s, j, _ = a.req("POST", "/api/v1/shares", {"path": f"/{DRIVE}/Home", "mode": "view"}); admin_home_tok = j["token"]
s, j, _ = e.req("GET", f"/api/v1/shares?{q(path=f'/{DRIVE}/Home')}"); check("listing a folder's links shows only your own, never others' tokens", admin_home_tok not in json.dumps(j) and all(i["created_by"] == "erin" for i in j["items"]), j)
s, j, _ = a.req("GET", f"/api/v1/shares?{q(path=f'/{DRIVE}/Home')}"); admin_home_id = next(i["id"] for i in j["items"] if i["token"] == admin_home_tok)
s, j, _ = a.req("POST", "/api/v1/tokens", {"name": "ro", "scopes": ["read"]}); rt = Client(token=j["token"])
s, j, _ = rt.req("DELETE", f"/api/v1/shares/{admin_home_id}"); check("a read-scoped token cannot revoke links", s == 403, (s, j))
s, j, _ = Client().req("GET", f"/api/v1/public/shares/{admin_home_tok}"); check("...and the link is still live", s == 200)
# download limits cannot be dodged by the client's choice of flags
put(a, f"/{DRIVE}/Archive/limited.txt", b"0123456789")
s, j, _ = a.req("POST", "/api/v1/shares", {"path": f"/{DRIVE}/Archive/limited.txt", "max_downloads": 1}); lt = j["token"]; lc = Client()
s, _, body = lc.req("GET", f"/api/v1/public/shares/{lt}/content?{q(path='/')}"); check("limited link: first fetch (no download flag) is served", s == 200 and body == b"0123456789", s)
s, _, body = lc.req("GET", f"/api/v1/public/shares/{lt}/content?{q(path='/')}", headers={"Range": "bytes=1-"}); check("limited link: the next fetch (odd Range, no flag) is refused", s == 410, s)
s, j, _ = a.req("POST", "/api/v1/shares", {"path": f"/{DRIVE}/Photos", "max_downloads": 1}); pt = j["token"]
Client().req("GET", f"/api/v1/public/shares/{pt}/content?{q(path='/beach.jpg')}")
s, _, _ = Client().req("GET", f"/api/v1/public/shares/{pt}/list"); check("a used-up link stops listing too", s == 410, s)
s, _, _ = Client().req("GET", f"/api/v1/public/shares/{pt}/thumb?{q(path='/beach.jpg')}"); check("...and stops serving thumbnails", s == 410, s)
s, j, _ = a.req("POST", "/api/v1/users", {"name": "dave", "password": "daves-password-1"}); dave_id = j["id"]
a.req("PUT", f"/api/v1/users/{dave_id}/grants", [{"drive": DRIVE, "path": "/Home", "level": "read"}])
d = Client(); d.login("dave", "daves-password-1"); s, j, _ = d.req("POST", "/api/v1/shares", {"path": f"/{DRIVE}/Home"}); dtok = j["token"]
s, _, _ = Client().req("GET", f"/api/v1/public/shares/{dtok}"); check("dave's link works", s == 200)
s, _, _ = a.req("DELETE", f"/api/v1/users/{dave_id}"); s, _, _ = Client().req("GET", f"/api/v1/public/shares/{dtok}"); check("deleting a user takes their public links down with them", s == 404, s)

print("== path handling regressions (code review)")
os.makedirs(f"{ROOT_DIR}/Receipts", exist_ok=True); open(f"{ROOT_DIR}/Receipts/link-target.txt", "w").write("precious")
os.symlink(f"{ROOT_DIR}/Receipts/link-target.txt", f"{ROOT_DIR}/Archive/lnk-del"); os.symlink(f"{ROOT_DIR}/Receipts/link-target.txt", f"{ROOT_DIR}/Archive/lnk-ren"); os.symlink(f"{ROOT_DIR}/Receipts/link-target.txt", f"{ROOT_DIR}/Archive/lnk-mv")
s, j, _ = a.req("POST", "/api/v1/files/delete", {"paths": [f"/{DRIVE}/Archive/lnk-del"]})
check("deleting a symlink trashes the link, not its target", j["done"] and not os.path.lexists(f"{ROOT_DIR}/Archive/lnk-del") and open(f"{ROOT_DIR}/Receipts/link-target.txt").read() == "precious", j)
s, j, _ = a.req("POST", "/api/v1/files/rename", {"path": f"/{DRIVE}/Archive/lnk-ren", "name": "lnk-renamed"})
check("renaming a symlink renames the link, not its target", s == 200 and os.path.islink(f"{ROOT_DIR}/Archive/lnk-renamed") and os.path.exists(f"{ROOT_DIR}/Receipts/link-target.txt"), (s, j))
s, j, _ = a.req("POST", "/api/v1/files/move", {"paths": [f"/{DRIVE}/Archive/lnk-mv"], "dest": f"/{DRIVE}/Uploads"})
check("moving a symlink moves the link, not its target", j["done"] and os.path.islink(f"{ROOT_DIR}/Uploads/lnk-mv") and os.path.exists(f"{ROOT_DIR}/Receipts/link-target.txt"), j)
s, j, _ = a.req("POST", "/api/v1/files/mkdir", {"path": f"/{DRIVE}/Café"}); put(a, f"/{DRIVE}/Café/inner/deep.txt", b"x")
s, j, _ = a.req("POST", "/api/v1/files/rename", {"path": f"/{DRIVE}/Café", "name": "Cafe2"}); check("rename a folder with a non-ASCII name", s == 200, j)
s, j, _ = a.req("GET", f"/api/v1/files/info?{q(path=f'/{DRIVE}/Cafe2/inner/deep.txt')}"); check("its children are re-pathed correctly in the index (no byte/char mix-up)", s == 200, (s, j))
s, j, _ = a.req("GET", f"/api/v1/files?{q(path=f'/{DRIVE}/Cafe2/inner')}"); check("and listing it works at once", [i["name"] for i in j["items"]] == ["deep.txt"], j)
for ext, kind in (("atom", "application/atom+xml"), ("mathml", "xml"), ("zzzunknown", "unknown")):
    fn = f"evil.{ext}"; open(f"{ROOT_DIR}/Home/{fn}", "w").write("<x/>"); wait(lambda: a.req("GET", f"/api/v1/files/info?{q(path=f'/{DRIVE}/Home/{fn}')}")[0] == 200)
    s, _, _, h = a.req("GET", f"/api/v1/files/content?{q(path=f'/{DRIVE}/Home/{fn}')}", ret_headers=True); check(f"inline .{ext} ({kind}) is sandboxed", "sandbox" in h.get("Content-Security-Policy", ""), dict(h))
    os.remove(f"{ROOT_DIR}/Home/{fn}")
s, _, _, h = a.req("GET", f"/api/v1/files/content?{q(path=f'/{DRIVE}/Contracts/Hartley-roof-quote.pdf')}", ret_headers=True); check("plain media (PDF) stays unsandboxed so viewers work", "sandbox" not in h.get("Content-Security-Policy", ""))
s, _, _, h = a.req("GET", f"/api/v1/files/content?{q(path=f'/{DRIVE}/Photos/beach.jpg')}", ret_headers=True); check("images stay unsandboxed", "sandbox" not in h.get("Content-Security-Policy", "") and h["X-Content-Type-Options"] == "nosniff")

print("== index control, OpenAPI, audit, headers")
s, j, _ = a.req("POST", "/api/v1/index/pause"); s, st, _ = a.req("GET", "/api/v1/index/status"); check("pause", st["state"] == "paused")
a.req("POST", "/api/v1/index/resume"); s, st, _ = a.req("GET", "/api/v1/index/status"); check("resume", st["state"] != "paused")
s, j, _ = a.req("POST", "/api/v1/index/rescan"); check("rescan accepted", s in (200, 409))
s, j, _ = anon.req("GET", "/api/openapi.json"); check("OpenAPI 3.1 served", j["openapi"].startswith("3.1") and "/files" in j["paths"] and "/search" in j["paths"] and "Entry" in j["components"]["schemas"])
s, _, body, h = anon.req("GET", "/api/docs", ret_headers=True); check("/api/docs served", s == 200 and b"Stash API" in body)
s, _, body, h = anon.req("GET", "/health", ret_headers=True); check("security headers", h["X-Content-Type-Options"] == "nosniff" and "default-src 'self'" in h["Content-Security-Policy"] and h["X-Frame-Options"] == "SAMEORIGIN", dict(h))
s, j, _ = anon.req("GET", "/api/v1/nope"); check("unknown API route is JSON 404", s == 404 and j and j["error"] == "not_found")
s, _, body, h = anon.req("GET", "/files/anything", ret_headers=True); check("SPA fallback serves index.html", s == 200 and b"<div id=\"root\">" in body or b"root" in body, s)
s, j, _ = a.req("GET", "/api/v1/admin/audit?limit=200"); acts = {x["action"] for x in j["items"]}; check("audit log covers key actions", {"login", "login.failed", "share.create", "share.access", "token.create", "file.delete", "file.upload", "user.totp_reset"} <= acts, sorted(acts))
s, _, body, h = a.req("GET", f"/api/v1/files/content?{q(path=f'/{DRIVE}/Home/notes.md')}", ret_headers=True); check("text served as utf-8", "charset=utf-8" in h["Content-Type"])
open(f"{ROOT_DIR}/Home/evil.html", "w").write("<script>alert(1)</script>"); wait(lambda: a.req("GET", f"/api/v1/files/info?{q(path=f'/{DRIVE}/Home/evil.html')}")[0] == 200)
s, _, body, h = a.req("GET", f"/api/v1/files/content?{q(path=f'/{DRIVE}/Home/evil.html')}", ret_headers=True); check("user HTML is served sandboxed (CSP sandbox)", "sandbox" in h["Content-Security-Policy"])
os.remove(f"{ROOT_DIR}/Home/evil.html")

print(f"\n{passed} passed, {failed} failed")
sys.exit(1 if failed else 0)

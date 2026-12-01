#!/usr/bin/env python3
"""Crawl a built docs site under its real base path and fail on any broken link, image or asset.

    python3 scripts/check-site.py [site-dir]        (default: ./site)

The base path (e.g. /stash/) is read from the "url" in docmd.config.json, so the check exercises the
site exactly as GitHub Pages will serve it.
"""
import http.server, json, os, re, shutil, sys, tempfile, threading, urllib.parse, urllib.request

site = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "site")
cfg = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "docmd.config.json")))
prefix = urllib.parse.urlparse(cfg.get("url", "")).path.strip("/")

root = tempfile.mkdtemp()
shutil.copytree(site, os.path.join(root, prefix) if prefix else root, dirs_exist_ok=True)


class Handler(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *a, **k): super().__init__(*a, directory=root, **k)
    def log_message(self, *a): pass


srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{srv.server_port}/" + (prefix + "/" if prefix else "")

seen, bad, queue, pages = set(), [], [base], 0
while queue:
    url = queue.pop()
    if url in seen: continue
    seen.add(url)
    try:
        resp = urllib.request.urlopen(url)
        body, ctype = resp.read(), resp.headers.get("content-type", "")
    except Exception as e:
        bad.append((url.replace(base, "/"), str(e))); continue
    if "html" not in ctype: continue
    pages += 1
    for ref in re.findall(r'(?:href|src)="([^"]+)"', body.decode("utf8", "ignore")):
        if ref.startswith(("http://", "https://", "mailto:", "#", "data:", "javascript:")): continue
        target = urllib.parse.urljoin(url, ref.split("#")[0])
        if target.startswith(base) and target not in seen: queue.append(target)

shutil.rmtree(root, ignore_errors=True)
print(f"checked {pages} pages and {len(seen)} URLs under {base.split('/', 3)[3] or '/'}")
if bad:
    print("BROKEN:"); [print(f"  {u}  ({e})") for u, e in bad]; sys.exit(1)
print("no broken links, images or assets")

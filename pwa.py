#!/usr/bin/env python3
"""Makes the home-screen app (Dec 17): dist-pwa/ = one-file Observer + manifest, offline worker, icons.
Put the folder on any HTTPS address; on iPhone: Safari > Share > Add to Home Screen. Notes stay on the phone."""
import pathlib, shutil, hashlib, json
from PIL import Image, ImageDraw
root = pathlib.Path(__file__).parent
out = root / 'dist-pwa'
shutil.rmtree(out, ignore_errors=True); out.mkdir()
html = (root / 'dist' / 'observer-rust.html').read_text()
ver = hashlib.sha1(html.encode()).hexdigest()[:10]
head = ('<title>Observer</title>\n<link rel="manifest" href="manifest.webmanifest">\n'
        '<meta name="apple-mobile-web-app-capable" content="yes">\n<meta name="mobile-web-app-capable" content="yes">\n'
        '<meta name="apple-mobile-web-app-status-bar-style" content="default">\n<meta name="apple-mobile-web-app-title" content="Observer">\n'
        '<link rel="apple-touch-icon" href="icon-180.png">')
html = html.replace('<title>Observer prototype</title>', head, 1)
html = html.replace('</body>', '<script>if ("serviceWorker" in navigator) navigator.serviceWorker.register("sw.js").catch(() => {});</script>\n</body>', 1)
(out / 'index.html').write_text(html)
(out / 'manifest.webmanifest').write_text(json.dumps({
    "name": "Observer", "short_name": "Observer", "description": "Observer by Somuh: loose thoughts, connected. Your notes stay on your device.", "start_url": "./", "scope": "./", "display": "standalone",
    "background_color": "#fefefd", "theme_color": "#fefefd",
    "icons": [{"src": "icon-192.png", "sizes": "192x192", "type": "image/png"}, {"src": "icon-512.png", "sizes": "512x512", "type": "image/png", "purpose": "any maskable"}]}, indent=1))
(out / 'sw.js').write_text(f'''// Observer works offline: everything it needs is these few files, kept on the phone.
const V = "observer-{ver}", FILES = ["./", "index.html", "manifest.webmanifest", "icon-180.png", "icon-192.png", "icon-512.png"];
self.addEventListener("install", (e) => {{ e.waitUntil(caches.open(V).then((c) => c.addAll(FILES))); self.skipWaiting(); }});
self.addEventListener("activate", (e) => {{ e.waitUntil(caches.keys().then((ks) => Promise.all(ks.filter((k) => k !== V).map((k) => caches.delete(k))))); self.clients.claim(); }});
// Newest copy when online, the kept copy when not.
self.addEventListener("fetch", (e) => {{
  if (e.request.method !== "GET" || new URL(e.request.url).origin !== location.origin) return;
  e.respondWith(fetch(e.request).then((r) => {{ const c = r.clone(); caches.open(V).then((k) => k.put(e.request, c)); return r; }}).catch(() => caches.match(e.request).then((m) => m || caches.match("index.html"))));
}});
''')
# Icon: a warm, quiet hexagon (the wheel) on the app's white.
import math
for size in (180, 192, 512):
    s = size * 4
    im = Image.new('RGB', (s, s), '#fefefd'); d = ImageDraw.Draw(im)
    c, r = s / 2, s * 0.30
    pts = [(c + r * math.cos(math.radians(60 * i - 90)), c + r * math.sin(math.radians(60 * i - 90))) for i in range(6)]
    d.polygon(pts, outline='#8a6210', width=int(s * 0.035))
    rr = s * 0.055; d.ellipse([c - rr, c - rr, c + rr, c + rr], fill='#8a6210')
    im.resize((size, size), Image.LANCZOS).save(out / f'icon-{size}.png')
print(out, [p.name for p in out.iterdir()])

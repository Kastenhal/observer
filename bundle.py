#!/usr/bin/env python3
"""Packs dist/ into one HTML file (style, Rust glue and the WebAssembly inlined), for the phone test link."""
import base64, pathlib, re, sys
d = pathlib.Path(__file__).parent / 'dist'
out = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else d / 'observer-rust.html')
html = (d / 'index.html').read_text()
css = (d / 'style.css').read_text()
glue = (d / 'observer_web.js').read_text()
glue = re.sub(r'^export function ', 'function ', glue, flags=re.M)
glue = re.sub(r'^export \{[^}]*\};?\s*$', '', glue, flags=re.M)
wasm = base64.b64encode((d / 'observer_web_bg.wasm').read_bytes()).decode()
search = ('<meta name="claude:search" content="A blank canvas for loose thoughts. Press and hold anywhere to open a '
          'six-slot hexagon wheel: new node, spaces, find, undo. Observer links ideas by the people, places and things they mention. A radial menu '
          'prototype for a note-taking app by Somuh, built in Rust and WebAssembly.">')
html = html.replace('<title>Observer</title>', '<title>Observer prototype</title>\n' + search)
html = html.replace('<link rel="stylesheet" href="style.css">', '<style>\n' + css + '\n</style>')
boot = ('<script type="module">\n' + glue +
        '\nconst b64 = "' + wasm + '";\n'
        # Native base64 decoding where the browser has it (Safari 18.2+, Chrome 140+), a plain loop otherwise
        # (Uint8Array.from with a callback per byte took tens of milliseconds at every launch).
        'const bytes = Uint8Array.fromBase64 ? Uint8Array.fromBase64(b64) : (() => { const s = atob(b64), n = s.length, u = new Uint8Array(n); for (let i = 0; i < n; i++) u[i] = s.charCodeAt(i); return u; })();\n'
        '__wbg_init({ module_or_path: bytes });\n</script>')
html = re.sub(r'<script type="module">.*?</script>', lambda m: boot, html, flags=re.S)
out.write_text(html)
print(out, out.stat().st_size)

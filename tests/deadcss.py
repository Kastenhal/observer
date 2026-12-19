#!/usr/bin/env python3
"""Lists CSS in web/style.css that can never match: selectors naming a class or id the app never
writes (observer-web/src, web/index.html), and custom properties nobody reads. Prints nothing when
the stylesheet is clean. Report only: remove what it lists by hand."""
import pathlib, re, sys

root = pathlib.Path(__file__).resolve().parent.parent
css = re.sub(r'/\*.*?\*/', '', (root / 'web/style.css').read_text(), flags=re.S)
src = ''.join(p.read_text() for p in sorted((root / 'crates/observer-web/src').glob('*.rs'))) + (root / 'web/index.html').read_text()
# Data attributes the app sets, with the only values it ever gives them (lib.rs apply_look).
ATTR = {'data-material': 'glass', 'data-glass': 'regular', 'data-glass-controls': 'on', 'data-past': 'hide'}

def written(name):
    return re.search(r'(?<![\w-])' + re.escape(name) + r'(?![\w-])', src)

def never_matches(sel):
    bare = re.sub(r':not\([^)]*\)', '', sel)
    if any(not written(n) for n in re.findall(r'[.#]([A-Za-z_][\w-]*)', bare)):
        return True
    return any(a in ATTR and ATTR[a] != v for a, v in re.findall(r'\[(data-[\w-]+)=([\w-]+)\]', sel))

found = []
for head in re.findall(r'([^{}]+)\{', css):
    head = head.strip()
    if head.startswith('@') or re.match(r'^(from|to|\d+%)', head):
        continue
    found += [f'selector never matches: {s.strip()}' for s in head.split(',') if never_matches(s.strip())]
defined = set(re.findall(r'--([\w-]+)\s*:', css))
read = set(re.findall(r'var\(--([\w-]+)', css))
found += [f'custom property never read: --{v}' for v in sorted(defined - read) if not re.search(r'--' + re.escape(v) + r'\b', src)]
found += [f'keyframes never used: {k}' for k in re.findall(r'@keyframes ([\w-]+)', css) if len(re.findall(r'(?<![\w-])' + k + r'(?![\w-])', css)) < 2]
print('\n'.join(found))
sys.exit(1 if found else 0)

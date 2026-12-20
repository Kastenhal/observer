// Smoke test: drives the built app through its main paths and saves a screenshot of each step.
// Run after ./build.sh && python3 bundle.py:   node tests/smoke.mjs dist/observer-rust.html shots/
// Time and randomness are pinned, so two builds that behave the same give the same page at every
// step (compare two folders with: node tests/smoke.mjs --compare shotsA/ shotsB/). Animations can
// leave a pixel of drift, so the page text (.txt) is the strict check and screenshots are for eyes.
import { createRequire } from 'node:module';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
const { chromium } = createRequire(import.meta.url)('playwright');

if (process.argv[2] === '--compare') {
  const [a, b] = process.argv.slice(3);
  let diff = 0;
  for (const f of fs.readdirSync(a).filter((f) => f.endsWith('.txt')).sort()) {
    const same = fs.existsSync(path.join(b, f)) && fs.readFileSync(path.join(a, f)).equals(fs.readFileSync(path.join(b, f)));
    console.log(`${same ? 'same' : 'DIFFERENT'}  ${f}`);
    if (!same) diff++;
  }
  process.exit(diff ? 1 : 0);
}

const [file, out] = process.argv.slice(2);
fs.mkdirSync(out, { recursive: true });
const html = fs.readFileSync(file);
const server = http.createServer((_, res) => { res.writeHead(200, { 'content-type': 'text/html' }); res.end(html); });
await new Promise((r) => server.listen(0, r));
const url = `http://127.0.0.1:${server.address().port}/`;

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1200, height: 800 } });
await page.clock.install({ time: new Date('2026-12-19T12:00:00Z') });
await page.addInitScript(() => {
  let s = 42;
  Math.random = () => ((s = (s * 16807) % 2147483647) - 1) / 2147483646;
});
const errors = [];
page.on('pageerror', (e) => errors.push(String(e)));
const wait = (ms) => page.clock.runFor(ms).then(() => page.waitForTimeout(30));
let n = 0;
const shot = async (name) => {
  await wait(1500);
  await page.waitForTimeout(800); // CSS transitions run on real time, not the pinned clock

  const tag = String(++n).padStart(2, '0') + '-' + name;
  await page.screenshot({ path: path.join(out, tag + '.png') });
  // The DOM too, minus generated ids, so a difference can be read as text.
  const dom = await page.evaluate(() => {
    const b = document.body.cloneNode(true);
    b.querySelectorAll('script').forEach((s) => s.remove());
    return b.innerHTML;
  }).then((h) => h.replace(/\b(id|data-id|data-open)="[^"]*"/g, ''));
  fs.writeFileSync(path.join(out, tag + '.txt'), dom);
};
// Hold still, then flick: down, wait past the hold time, slide, lift (the wheel reads the direction).
const C = { x: 600, y: 400 };
const DIRS = { 1: [0, -60], 2: [52, -30], 3: [52, 30], 4: [0, 60], 5: [-52, 30], 6: [-52, -30] };
const hold = async (p = C) => { await page.mouse.move(p.x, p.y); await page.mouse.down(); await wait(330); };
const flick = async (slot, p = C) => {
  const [dx, dy] = DIRS[slot];
  await page.mouse.move(p.x + dx / 2, p.y + dy / 2);
  await page.mouse.move(p.x + dx, p.y + dy);
  await page.mouse.up();
  await wait(400);
};
const flickAgain = async (slot) => { await page.mouse.move(C.x, C.y); await page.mouse.down(); await flick(slot); };

await page.goto(url);
await shot('start');
// Main wheel, resting open.
await hold(); await page.mouse.up(); await shot('main-wheel');
await page.keyboard.press('Escape'); await wait(300);
// New node: hold, flick up, type, finish.
await hold({ x: 300, y: 300 }); await flick(1, { x: 300, y: 300 }); await shot('writer');
await page.keyboard.type('Coffee with Anna at the harbour. I need to call mum tomorrow. Felt calm after.');
await shot('writer-typed');
await page.keyboard.press('Control+Enter'); await shot('new-node');
// Undo and history wheel, then Undo.
await hold(); await flick(6); await shot('history-wheel');
await flickAgain(6); await shot('after-undo');
// Redo.
await hold(); await flick(6); await flickAgain(2); await shot('after-redo');
// Spaces wheel.
await hold(); await flick(3); await shot('spaces-wheel');
await page.keyboard.press('Escape'); await wait(300);
// Find.
await hold(); await flick(4); await shot('find');
await page.keyboard.type('Anna'); await shot('find-anna');
await page.keyboard.press('Escape'); await wait(300);
// Open a moment and an aspect.
const mo = page.locator('.mo').first();
if (await mo.count()) { await mo.click(); await shot('open-moment'); await page.keyboard.press('Escape'); await wait(300); }
// The first aspect that is on screen (which one depends on the layout and where the view rests).
const onScreen = await page.evaluate(() => [...document.querySelectorAll('.an')].findIndex((e) => {
  const b = e.getBoundingClientRect();
  return b.left >= 0 && b.top >= 0 && b.right <= innerWidth && b.bottom <= innerHeight;
}));
const an = page.locator('.an').nth(Math.max(onScreen, 0));
if (await an.count()) {
  await an.click(); await shot('open-aspect'); await page.keyboard.press('Escape'); await wait(300);
  const b = await an.boundingBox();
  const p = { x: b.x + b.width / 2, y: b.y + b.height / 2 };
  await hold(p); await page.mouse.up(); await shot('aspect-wheel');
  await page.keyboard.press('Escape'); await wait(300);
}
if (await mo.count()) {
  const b = await mo.boundingBox();
  const p = { x: b.x + b.width / 2, y: b.y + b.height / 2 };
  await hold(p); await page.mouse.up(); await shot('node-wheel');
  await page.keyboard.press('Escape'); await wait(300);
}
// Settings > Tidy up.
await hold(); await flick(6); await flickAgain(5); await shot('settings-wheel');
await flickAgain(4); await shot('after-tidy');
// Reload: everything is still there.
await page.reload(); await shot('after-reload');

fs.writeFileSync(path.join(out, 'errors.txt'), errors.join('\n'));
console.log(`${n} steps, ${errors.length} page errors -> ${out}`);
await browser.close();
server.close();

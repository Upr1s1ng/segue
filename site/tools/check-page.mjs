// Uses the built page the way people do, with the headers it gets online: npm run build, then node tools/check-page.mjs [folder for screenshots]
// Draws with the processor only (?soft), so it says nothing about speed on a real graphics chip.
import { createServer } from 'node:http';
import { existsSync, mkdirSync, readFileSync } from 'node:fs';
import { extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright-core';

const dist = fileURLToPath(new URL('../dist', import.meta.url)), shots = process.argv[2];
if (shots) mkdirSync(shots, { recursive: true });
const headers = Object.fromEntries(readFileSync(join(dist, '_headers'), 'utf8').split('\n\n')[0].split('\n').slice(1).map((l) => l.trim().split(/:\s(.*)/s).slice(0, 2)));
delete headers['Strict-Transport-Security'];
const types = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.woff2': 'font/woff2', '.avif': 'image/avif', '.webp': 'image/webp', '.jpg': 'image/jpeg', '.png': 'image/png', '.ico': 'image/x-icon' };
const server = createServer((q, r) => {
  let p = new URL(q.url, 'http://x').pathname;
  if (p.endsWith('/')) p += 'index.html';
  const f = join(dist, p), ok = f.startsWith(dist) && existsSync(f);
  r.writeHead(ok ? 200 : 404, { ...headers, 'Content-Type': types[extname(ok ? f : '.html')] });
  r.end(readFileSync(ok ? f : join(dist, '404.html')));
}).listen(0, '127.0.0.1');
await new Promise((r) => server.once('listening', r));
// SITE=https://… checks the live page instead.
const url = process.env.SITE || `http://127.0.0.1:${server.address().port}/`;

const browser = await chromium.launch({ channel: 'msedge', args: ['--use-angle=d3d11-warp', '--ignore-gpu-blocklist'] });
let bad = 0;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

/** Counts what the page does behind its own back. */
const spy = () => {
  window.spy = { frames: 0, gl: 0, moved: new Set() };
  const raf = window.requestAnimationFrame.bind(window), get = HTMLCanvasElement.prototype.getContext, draw = CanvasRenderingContext2D.prototype.drawImage;
  window.requestAnimationFrame = (f) => { window.spy.frames++; return raf(f); };
  HTMLCanvasElement.prototype.getContext = function (t, o) { const c = get.call(this, t, o); if (/webgl/.test(t) && c && !this.known) { this.known = 1; window.spy.gl++; } return c; };
  CanvasRenderingContext2D.prototype.drawImage = function (from, ...a) { if (!(from instanceof HTMLImageElement) && this.canvas.isConnected) window.spy.moved.add(this.canvas); return draw.call(this, from, ...a); };
};

async function visit(name, options, act, { query = '?soft', before } = {}) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, colorScheme: 'light', ...options });
  // GitHub is answered here, so the check doesn't depend on it.
  await context.route('https://api.github.com/**', (r) => r.fulfill({ headers: { 'access-control-allow-origin': '*' }, json: { tag_name: 'v0.1.1', assets: [{ name: 'Segue-0.1.1-Setup.exe', size: 544063, browser_download_url: 'https://github.com/Upr1s1ng/segue/releases/download/v0.1.1/Segue-0.1.1-Setup.exe' }] } }));
  const page = await context.newPage(), wrong = [], asked = [];
  page.on('console', (m) => { if (m.type() === 'error') wrong.push(m.text()); });
  page.on('pageerror', (e) => wrong.push(String(e)));
  page.on('request', (r) => asked.push(r.url()));
  await page.addInitScript(spy);
  if (before) await page.addInitScript(before);
  const is = (what, ok, more = '') => { if (!ok) bad++; console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}: ${what}${ok || more === '' ? '' : ` (${JSON.stringify(more)})`}`); };
  const shot = (n) => shots && page.screenshot({ path: join(shots, `${name}-${n}.png`) });
  const locked = () => page.evaluate(() => 'locked' in document.documentElement.dataset);
  // First what was asked for has to begin, which takes a while when the processor builds the programs.
  const rest = async () => { await page.waitForFunction(() => scrollY > 0 || document.querySelector('locked' in document.documentElement.dataset ? '#lock' : '#desk').style.opacity === '1', null, { timeout: 20000 }); await page.waitForFunction(async () => { const a = window.spy.frames; await new Promise((r) => setTimeout(r, 1000)); return window.spy.frames === a; }, null, { timeout: 20000 }); };
  try {
    await page.goto(url + query);
    await page.waitForLoadState('networkidle');
    if (!/calm|still/.test(name)) await page.waitForSelector('#sea.on', { timeout: 20000 });
    await act({ page, context, is, shot, locked, rest, asked });
  } catch (e) { is('ran to the end', false, String(e).slice(0, 300)); }
  is('no errors or blocked files', !wrong.length, wrong);
  await context.close();
}

const front = (page) => page.evaluate(() => [Number(getComputedStyle(document.querySelector('#lock')).opacity), Number(getComputedStyle(document.querySelector('#desk')).opacity)]);
const swipe = async (page, x, y, to) => {
  const c = await page.context().newCDPSession(page);
  await c.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] });
  for (let i = 1; i <= 6; i++) await c.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x, y: y + ((to - y) * i) / 6 }] });
  await c.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
};
const two = ['a', 'b'].map((n) => fileURLToPath(new URL(`../src/stills/pair/${n}.avif`, import.meta.url)));

const parts = {
  hero: () => visit('hero', {}, async ({ page, is, shot, locked, rest }) => {
    is('starts locked', await locked());
    await shot('lock');
    await page.keyboard.press('a');
    is('a key unlocks', !(await locked()));
    await wait(500);
    await shot('halfway');
    await rest();
    is('desktop shows, lock screen is gone', String(await front(page)) === '0,1', await front(page));
    is('focus is on the desktop, not on something hidden', await page.evaluate(() => !document.querySelector('#lock').contains(document.activeElement)));
    await shot('desktop');
    await page.click('#relock');
    await rest();
    is('Lock it again locks', (await locked()) && String(await front(page)) === '1,0', await front(page));
    await page.mouse.click(700, 420);
    is('a click unlocks', !(await locked()));
    await rest();
    for (const s of ['chrome', 'paper']) { await page.click(`#styles [data-style=${s}]`); await rest(); await shot(s); }
    is('one style is marked', (await page.locator('#styles [aria-pressed=true]').count()) === 1);
    is('one WebGL canvas', (await page.evaluate(() => window.spy.gl)) === 1);
    const px = await page.evaluate(() => { const c = document.querySelector('#sea'); return c.width * c.height; });
    is('never more than 1600 × 900', px <= 1600 * 900 * 1.01, px);
  }),
  wheel: () => visit('wheel', {}, async ({ page, is, locked, rest }) => {
    await page.mouse.move(700, 300);
    await page.mouse.wheel(0, 300);
    await wait(200);
    is('the wheel unlocks and the page stays', !(await locked()) && (await page.evaluate(() => scrollY)) === 0);
    await rest();
    await page.mouse.wheel(0, 300);
    await wait(500);
    is('then it scrolls', (await page.evaluate(() => scrollY)) > 100);
  }),
  alone: () => visit('alone', {}, async ({ page, is, locked, rest }) => {
    await wait(7000);
    is('unlocks by itself, once', !(await locked()));
    await rest();
    await page.click('#relock');
    await wait(7500);
    is('and then stays as it was left', await locked());
  }),
  phone: () => visit('phone', { viewport: { width: 390, height: 844 }, deviceScaleFactor: 3, isMobile: true, hasTouch: true }, async ({ page, is, shot, locked, rest }) => {
    await shot('lock');
    await swipe(page, 200, 700, 400);
    is('a swipe unlocks', !(await locked()));
    await rest();
    await shot('desktop');
    const px = await page.evaluate(() => { const c = document.querySelector('#sea'); return [c.width, c.height]; });
    is('drawn at 2 × at most', px[0] <= 780, px);
    await page.evaluate(() => document.querySelector('#library').scrollIntoView({ behavior: 'instant' }));
    await wait(600);
    await shot('library');
    await page.locator('.look .pic').nth(1).tap();
    await wait(900);
    is('a tap opens a look', (await page.locator('.look.open').count()) === 1);
    await rest();
    await shot('look');
    for (const id of ['yours', 'download', 'cost', 'undo', 'questions']) { await page.evaluate((i) => document.querySelector(`#${i}`).scrollIntoView({ behavior: 'instant' }), id); await wait(id === 'yours' ? 3000 : 300); await shot(id); }
  }),
  yours: () => visit('yours', {}, async ({ page, context, is, shot, rest, asked }) => {
    await page.keyboard.press(' ');
    await rest();
    await page.evaluate(() => document.querySelector('#yours').scrollIntoView({ behavior: 'instant' }));
    await page.waitForFunction(() => /Auto picked/.test(document.querySelector('#yours-say').textContent), null, { timeout: 15000 });
    await wait(600);
    await rest();
    is('the example plays by itself', (await page.textContent('#screen span')) === 'Lock again');
    await context.setOffline(true);
    const n = asked.length;
    await page.evaluate(() => { document.querySelector('#yours-say').textContent = ''; });
    await page.locator('.slot input').nth(0).setInputFiles(two[1]);
    await page.locator('.slot input').nth(1).setInputFiles(two[0]);
    await page.waitForFunction(() => /Auto picked/.test(document.querySelector('#yours-say').textContent), null, { timeout: 15000 });
    await wait(700);
    await rest();
    is('two own pictures play, offline', (await page.textContent('#screen span')) === 'Lock again');
    await shot('own');
    for (const t of ['melt', 'bleed', 'silk', 'rings', 'depth', 'match']) {
      await page.locator(`input[name=turn][value=${t}]`).check({ force: true });
      await wait(700);
      if (shots) await page.locator('#screen').screenshot({ path: join(shots, `yours-${t}.png`) });
    }
    await rest();
    await page.click('#swap');
    await page.waitForFunction(() => !/Looking/.test(document.querySelector('#yours-say').textContent), null, { timeout: 15000 });
    await page.locator('.slot input').nth(0).setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('no') });
    await wait(200);
    is('a file that is no picture is refused', /isn’t a picture/.test(await page.textContent('#yours-say')));
    const sent = asked.slice(n).filter((u) => !/^(blob|data):/.test(u));
    is('nothing was sent or fetched', !sent.length, sent);
  }),
  library: () => visit('library', { permissions: ['clipboard-read', 'clipboard-write'] }, async ({ page, is, shot, locked, rest }) => {
    await page.keyboard.press(' ');
    await rest();
    await page.evaluate(() => { document.querySelector('#library').scrollIntoView({ behavior: 'instant' }); window.spy.moved.clear(); });
    await wait(300);
    const pics = page.locator('.band').first().locator('.look');
    await pics.nth(2).hover();
    await wait(500);
    // Leaving the lock screen above draws it once more, at rest. From here on only the open one may move.
    await page.evaluate(() => window.spy.moved.clear());
    await wait(1200);
    await shot('open');
    is('pointing opens one and only that one moves', (await page.locator('.look.open').count()) === 1 && (await page.evaluate(() => window.spy.moved.size)) === 1, await page.evaluate(() => [...window.spy.moved].map((c) => c.id || c.closest('.look')?.dataset.name)));
    await rest();
    await pics.nth(2).locator('[data-copy]').click();
    is('the name is copied', (await page.evaluate(() => navigator.clipboard.readText())) === (await pics.nth(2).getAttribute('data-name')));
    await page.mouse.move(700, 100);
    await pics.nth(0).locator('.pic').focus();
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowRight');
    is('arrows move and open', await pics.nth(3).evaluate((e) => e.classList.contains('open') && e.contains(document.activeElement)));
    await page.keyboard.press('Tab');
    is('Tab reaches its buttons', await page.evaluate(() => document.activeElement.matches('[data-copy]')));
    await page.keyboard.press('Tab');
    await page.keyboard.press('Enter');
    await wait(900);
    is('Full screen shows it on the lock screen', (await locked()) && (await page.evaluate(() => scrollY)) === 0);
    await rest();
    await shot('full');
    is('one WebGL canvas', (await page.evaluate(() => window.spy.gl)) === 1);
    is('download points at the installer', /Segue-0\.1\.1-Setup\.exe$/.test(await page.evaluate(async () => { document.querySelector('#download').scrollIntoView({ behavior: 'instant' }); await new Promise((r) => setTimeout(r, 800)); return document.querySelector('[data-get]').href; })));
  }),
  hidden: () => visit('hidden', {}, async ({ page, is }) => {
    await page.keyboard.press(' ');
    await wait(150);
    await page.evaluate(() => { document.querySelector('#privacy').scrollIntoView({ behavior: 'instant' }); });
    await wait(500);
    const n = await page.evaluate(() => window.spy.frames);
    await wait(1000);
    is('stops when scrolled away', (await page.evaluate(() => window.spy.frames)) === n);
  }),
  calm: () => visit('calm', { reducedMotion: 'reduce' }, async ({ page, is, shot, locked }) => {
    await wait(6500);
    is('does not unlock by itself', await locked());
    await page.evaluate(() => window.spy.moved.clear());
    const n = await page.evaluate(() => window.spy.frames);
    await page.keyboard.press(' ');
    await wait(400);
    is('changes at once, without moving', String(await front(page)) === '0,1' && (await page.evaluate(() => window.spy.frames)) - n <= 1, await front(page));
    await shot('desktop');
  }),
  still: () => visit('still', {}, async ({ page, is, shot, locked, rest }) => {
    await wait(500);
    await shot('lock');
    await page.keyboard.press(' ');
    await wait(1200);
    is('unlocks with still pictures', !(await locked()) && String(await front(page)) === '0,1', await front(page));
    await shot('desktop');
    await page.click('#styles [data-style=paper]');
    await wait(900);
    await shot('paper');
    await page.evaluate(() => document.querySelector('#yours').scrollIntoView({ behavior: 'instant' }));
    await page.waitForFunction(() => /Auto picked/.test(document.querySelector('#yours-say').textContent), null, { timeout: 15000 });
    await page.click('#screen');
    await wait(300);
    is('own pictures change places', (await page.textContent('#screen span')) === 'Lock again');
    await shot('yours');
    await rest();
  }, { before: () => { const get = HTMLCanvasElement.prototype.getContext; HTMLCanvasElement.prototype.getContext = function (t, o) { return /webgl/.test(t) ? null : get.call(this, t, o); }; } }),
  widths: () => visit('widths', {}, async ({ page, is, shot, locked }) => {
    if (await locked()) await page.keyboard.press(' ');
    for (const [w, h] of [[320, 568], [360, 740], [640, 360], [768, 1024], [1024, 768], [1280, 640], [1920, 1080], [2560, 1080]]) {
      await page.setViewportSize({ width: w, height: h });
      await wait(700);
      const r = await page.evaluate(() => {
        const wide = document.documentElement.scrollWidth - innerWidth, p = document.querySelector('#panel').getBoundingClientRect(), bar = document.querySelector('.bar').getBoundingClientRect();
        return { wide, panel: p.top >= 0 && p.bottom <= bar.top + 1, bar: Math.round(bar.bottom) <= innerHeight + 1 };
      });
      is(`${w} × ${h} fits`, r.wide <= 0 && r.panel && r.bar, r);
      await shot(`${w}`);
    }
  }),
  dark: () => visit('dark', { colorScheme: 'dark', viewport: { width: 1920, height: 1080 } }, async ({ page, is, shot, rest }) => {
    await page.keyboard.press(' ');
    await rest();
    const ground = () => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
    const a = await ground();
    await page.click('#theme');
    is('the switch changes light and dark', (await ground()) !== a);
    await page.reload();
    is('and is remembered', (await ground()) !== a);
    for (const id of ['yours', 'library', 'cost']) { await page.evaluate((i) => document.querySelector(`#${i}`).scrollIntoView({ behavior: 'instant' }), id); await wait(500); await shot(id); }
  }),
};

const only = process.argv.slice(3), run = Object.entries(parts).filter(([n]) => !only.length || only.includes(n));
// Three at a time: they all draw with the processor.
await Promise.all([0, 1, 2].map(async (i) => { for (let k = i; k < run.length; k += 3) await run[k][1](); }));
await browser.close();
server.close();
console.log(bad ? `${bad} wrong` : 'All fine');
process.exit(bad ? 1 : 0);

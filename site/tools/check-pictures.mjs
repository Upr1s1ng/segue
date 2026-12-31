// Compares two pictures turning into each other here with the app's own frames, blur included. First, in the root:
//   $env:SEGUE_SOFT='1'; $env:PAIRS='out/site-pair/a.png|out/site-pair/b.png'; $env:STRIPS='out/site-pair'
//   $env:TURNS='melt,bleed,silk,rings,depth'; cargo test --profile quick strips -- --ignored
// with a.png and b.png of 1280 x 720 in out/site-pair. Then `npm run dev` and `node tools/check-pictures.mjs`.
import { chromium } from 'playwright-core';
import sharp from 'sharp';
import { readFileSync } from 'node:fs';

const W = 1280, H = 720, MS = [340, 550, 700, 850, 1000, 1150, 1300, 1450, 1650, 1900, 2300, 5500];
const data = (f) => `data:image/png;base64,${readFileSync(`../out/site-pair/${f}.png`).toString('base64')}`;
const browser = await chromium.launch({ channel: 'msedge', args: ['--use-angle=d3d11-warp'] });
const page = await browser.newPage();
page.on('console', (m) => m.type() === 'error' && console.log(m.text().slice(0, 800)));
await page.goto('http://localhost:4331/check/?soft');
await page.waitForFunction(() => document.title === 'ready');
console.log(await page.evaluate(async ([a, b]) => {
  const load = async (src) => {
    const i = new Image();
    i.src = src;
    await i.decode();
    const c = Object.assign(document.createElement('canvas'), { width: i.width, height: i.height });
    const x = c.getContext('2d', { willReadFrequently: true });
    x.drawImage(i, 0, 0);
    return { c, img: { w: i.width, h: i.height, px: x.getImageData(0, 0, i.width, i.height).data } };
  };
  const [A, B] = [await load(a), await load(b)], t = performance.now();
  const m = window.maps(A.img, B.img);
  window.p = { a: A.c, b: B.c, maps: m };
  window.g = window.Gpu.open();
  return `maps in ${Math.round(performance.now() - t)} ms, alike ${m.alike.toFixed(2)}, suggests ${m.turn}`;
}, [data('a'), data('b')]));

const smooth = (a, b, x) => { const t = Math.min(1, Math.max(0, (x - a) / (b - a))); return t ** 3 * (t * (t * 6 - 15) + 10); };
let worst = 0;
for (const turn of ['melt', 'bleed', 'silk', 'rings', 'depth']) {
  const raw = readFileSync(`../out/site-pair/0-${turn}.raw`), row = [];
  for (const [i, ms] of MS.entries()) {
    const dt = Math.max(0, ms - 340), tau = 420, e = Math.exp(-dt / tau), rest = ms > 5000;
    const x = 1 - (1 + dt / tau) * e, v = (dt * e) / tau / tau;
    const look = rest ? { clock: 6, pose: 1, energy: 0, blur: 0 } : { clock: 6 * x, pose: x, energy: Math.min(1, v * Math.E * tau) ** 2, blur: 1 - smooth(0, 480, ms - 350) };
    const b64 = await page.evaluate(async ({ turn, look, W, H }) => {
      const c = Object.assign(document.createElement('canvas'), { width: W, height: H }), p = (window[turn] ??= { ...window.p, turn });
      await window.g.load(p);
      window.g.draw(c, p, look);
      return c.toDataURL('image/png').split(',')[1];
    }, { turn, look, W, H });
    const own = await sharp(Buffer.from(b64, 'base64')).removeAlpha().raw().toBuffer();
    let sum = 0;
    for (let k = 0, at = i * W * H * 4; k < W * H; k++, at += 4) sum += Math.abs(own[k * 3] - raw[at + 2]) + Math.abs(own[k * 3 + 1] - raw[at + 1]) + Math.abs(own[k * 3 + 2] - raw[at]);
    row.push(sum / own.length);
  }
  worst = Math.max(worst, ...row);
  console.log(turn.padEnd(6), row.map((v) => v.toFixed(2)).join(' '));
}
await browser.close();
console.log(worst < 1 ? 'Same pictures as the app' : 'NOT the same');
process.exit(worst < 1 ? 0 : 1);

// Draws every still picture the site needs with the app's shaders, on the processor. Run it with `npm run dev` going,
// after a change to ../src/looks.txt, ../src/scene.hlsl or ../src/styles, and commit the result.
import { chromium } from 'playwright-core';
import sharp from 'sharp';
import { mkdirSync } from 'node:fs';
import { looks } from './hlsl.mjs';

const only = process.argv.slice(2);
const LOCK = { clock: 0, pose: 0, energy: 0, blur: 0 }, DESK = { clock: 6, pose: 1, energy: 0, blur: 0 };
export const slug = (n) => n.toLowerCase().replaceAll(' ', '-');
for (const d of ['looks', 'full']) mkdirSync(`src/stills/${d}`, { recursive: true });

const jobs = [], first = new Set();
for (const l of looks()) {
  jobs.push([l, DESK, 1600, 900, 800, `looks/${slug(l.name)}`]);
  if (first.has(l.style)) continue;
  first.add(l.style);
  // Wider than any screen: cut at the sides it is the frame a narrower screen would get.
  jobs.push([l, LOCK, 2100, 900, 2100, `full/${l.style}-lock`], [l, DESK, 2100, 900, 2100, `full/${l.style}-desk`]);
}
const [harbour] = looks();
jobs.push([harbour, LOCK, 900, 1600, 900, 'full/ribbons-lock-tall']);

const browser = await chromium.launch({ channel: 'msedge', args: ['--use-angle=d3d11-warp'] });
const todo = jobs.filter((j) => !only.length || only.some((o) => j[5].includes(o)));
let bytes = 0;
await Promise.all([0, 1, 2].map(async () => {
  const page = await browser.newPage();
  await page.goto('http://localhost:4331/check/?soft');
  await page.waitForFunction(() => document.title === 'ready');
  await page.evaluate(() => { window.g = window.Gpu.open(); });
  for (let j; (j = todo.shift());) {
    const [l, look, width, height, w, name] = j;
    const b64 = await page.evaluate(async ({ l, look, width, height }) => {
      const c = Object.assign(document.createElement('canvas'), { width, height });
      await window.g.load(l);
      window.g.draw(c, l, look);
      return c.toDataURL('image/png').split(',')[1];
    }, { l, look, width, height });
    const { size } = await sharp(Buffer.from(b64, 'base64')).resize(w).avif({ quality: name.startsWith('full') ? 60 : 52, effort: 5 }).toFile(`src/stills/${name}.avif`);
    bytes += size;
  }
}));
await browser.close();
console.log(`${jobs.length} pictures, ${(bytes / 1e6).toFixed(2)} MB written`);

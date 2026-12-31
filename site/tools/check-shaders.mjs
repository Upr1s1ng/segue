// Compares the page's shaders with frames drawn by the app itself. First, in the repository's root:
//   $env:DRAFT='all'; $env:SIZE='640'; $env:LOOKS='0'; $env:MS='0,700,9000'; $env:OUT='out/site-ref'
//   cargo test --profile quick draft -- --ignored
// Then `npm run dev` and `node tools/check-shaders.mjs`. Everything here is drawn by the processor.
import { chromium } from 'playwright-core';
import sharp from 'sharp';
import { existsSync } from 'node:fs';
import { looks } from './hlsl.mjs';

const url = process.argv[2] ?? 'http://localhost:4331/check/?soft';
const browser = await chromium.launch({ channel: 'msedge', args: ['--use-angle=d3d11-warp'] });
const page = await browser.newPage();
page.on('console', (m) => m.type() === 'error' && console.log(m.text().slice(0, 1500)));
await page.goto(url);
await page.waitForFunction(() => document.title === 'ready');
const names = await page.evaluate(() => window.names);
const bad = await page.evaluate(async () => {
  window.g = window.Gpu.open();
  const r = await Promise.all(window.names.map((n) => window.g.build(n)));
  return window.names.filter((_, i) => !r[i]);
});
console.log(`${names.length} shaders, not working: ${bad.join(' ') || 'none'}`);

// Where the surge is 350 ms in, as engine.rs steps it.
const tau = 420, dt = 360, e = Math.exp(-dt / tau);
const x = (goal) => goal - goal * (1 + dt / tau) * e, v = (goal) => (goal * dt * e) / tau / tau;
const at = {
  '00000': { clock: 0, pose: 0, energy: 0, blur: 0 },
  '00700': { clock: x(6), pose: x(1), energy: Math.min(1, (v(6) * Math.E * tau) / 6) ** 2, blur: 0 },
  '09000': { clock: 6, pose: 1, energy: 0, blur: 0 },
};
const seen = new Set();
let worst = 0;
for (const l of looks()) {
  if (seen.has(l.style)) continue;
  seen.add(l.style);
  if (bad.includes(l.style)) continue;
  const row = [];
  for (const [ms, look] of Object.entries(at)) {
    const file = `../out/site-ref/${l.style}-00-${ms}.png`;
    if (!existsSync(file)) continue;
    const ref = await sharp(file).removeAlpha().raw().toBuffer({ resolveWithObject: true });
    const { width, height } = ref.info;
    const b64 = await page.evaluate(async ({ l, look, width, height }) => {
      const c = Object.assign(document.createElement('canvas'), { width, height });
      await window.g.load(l);
      window.g.draw(c, l, look);
      return c.toDataURL('image/png').split(',')[1];
    }, { l, look, width, height });
    const own = await sharp(Buffer.from(b64, 'base64')).removeAlpha().raw().toBuffer();
    let sum = 0, over = 0;
    for (let i = 0; i < own.length; i++) { const d = Math.abs(own[i] - ref.data[i]); sum += d; if (d > 8) over++; }
    const mean = sum / own.length;
    worst = Math.max(worst, mean);
    row.push(`${mean.toFixed(3)} (${((over / own.length) * 100).toFixed(2)} % off by more than 8)`);
  }
  console.log(l.style.padEnd(9), row.join('   '));
}
await browser.close();
if (bad.length || worst > 0.6) { console.log('NOT the same'); process.exit(1); }
console.log('Same picture as the app');

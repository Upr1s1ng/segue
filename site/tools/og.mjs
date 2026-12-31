// Draws the link preview and the icons: node tools/og.mjs
import { readFileSync, writeFileSync, copyFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright-core';
import sharp from 'sharp';

const at = (p) => fileURLToPath(new URL(`../${p}`, import.meta.url));
const b = await chromium.launch({ channel: 'msedge' });
const page = await b.newPage({ viewport: { width: 1200, height: 630 } });
await page.goto(new URL('../og.html', import.meta.url).href);
await page.evaluate(() => Promise.all([document.fonts.ready, ...[...document.images].map((i) => i.decode())]));
writeFileSync(at('public/og.jpg'), await page.screenshot({ type: 'jpeg', quality: 88 }));
await b.close();

const ico = readFileSync(at('../assets/segue.ico'));
const all = Array.from({ length: ico.readUInt16LE(4) }, (_, i) => { const o = 6 + i * 16; return { size: ico[o] || 256, bytes: ico.readUInt32LE(o + 8), from: ico.readUInt32LE(o + 12) }; });
const big = all.sort((x, y) => y.size - x.size)[0], png = ico.subarray(big.from, big.from + big.bytes);
if (png.readUInt32BE(0) !== 0x89504e47) throw new Error('the largest picture in segue.ico is not a PNG');
await sharp(png).resize(192).png({ compressionLevel: 9 }).toFile(at('public/icon-192.png'));
copyFileSync(at('../assets/segue.ico'), at('public/favicon.ico'));
console.log(all.map((a) => a.size).join(' '), 'written');

// The library: twelve bands of looks. Pointing at one, or moving to it with the keyboard, opens it and plays its unlock.
import { calm, graphics, Scene } from '../gl/stage';

const said = document.querySelector('#said')!;
let open: HTMLElement | null = null;
let timer = 0;
const scenes = new WeakMap<HTMLElement, Scene>();

function play(tile: HTMLElement) {
  if (calm.matches || !graphics()) return;
  let s = scenes.get(tile);
  if (!s) {
    const canvas = document.createElement('canvas');
    canvas.setAttribute('aria-hidden', 'true');
    tile.querySelector('.pic')!.append(canvas);
    scenes.set(tile, (s = new Scene(canvas, { style: tile.dataset.style!, colors: tile.dataset.colors!.split(' ') }, 960 * 540)));
  }
  const go = s;
  // The still picture is the resting desktop. Back to the lock screen first, then the unlock.
  go.play((e, now) => e.lock(now)).then((ok) => { if (ok) timer = window.setTimeout(() => { if (open === tile) go.play((e, now) => e.unlock(now)); }, 620); });
}

function show(tile: HTMLElement | null, wait = 200) {
  if (tile === open) return;
  clearTimeout(timer);
  if (open) {
    open.classList.remove('open');
    scenes.get(open)?.leave();
    const c = open.querySelector('canvas');
    const old = open;
    // What is left is the same picture as the still below, so it can go.
    setTimeout(() => { if (old !== open && c) { c.remove(); scenes.delete(old); } }, 400);
  }
  open = tile;
  if (!tile) return;
  tile.classList.add('open');
  timer = window.setTimeout(() => play(tile), wait);
}

for (const band of document.querySelectorAll<HTMLElement>('.band')) {
  const tiles = [...band.querySelectorAll<HTMLElement>('.look')], keys = tiles.map((t) => t.querySelector<HTMLButtonElement>('.pic')!);
  let hover = 0;
  band.addEventListener('pointerover', (e) => {
    if (e.pointerType !== 'mouse') return;
    const t = (e.target as Element).closest<HTMLElement>('.look');
    clearTimeout(hover);
    if (t) hover = window.setTimeout(() => show(t), 90);
  });
  band.addEventListener('pointerleave', (e) => { if (e.pointerType === 'mouse') { clearTimeout(hover); hover = window.setTimeout(() => { if (open && band.contains(open) && !open.contains(document.activeElement)) show(null); }, 160); } });
  tiles.forEach((t, i) => {
    // One stop per band for the Tab key, arrows inside it.
    keys[i].addEventListener('focus', () => {
      keys.forEach((k, n) => { k.tabIndex = n === i ? 0 : -1; });
      if (keys[i].matches(':focus-visible')) show(t);
    });
    keys[i].addEventListener('click', () => {
      if (open !== t) show(t, 60);
      else { clearTimeout(timer); play(t); }
      if (band.scrollWidth > band.clientWidth) setTimeout(() => t.scrollIntoView({ inline: 'center', block: 'nearest', behavior: calm.matches ? 'auto' : 'smooth' }), 260);
    });
    keys[i].addEventListener('keydown', (e) => {
      const to = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: tiles.length - 1 }[e.key];
      if (to === undefined) return;
      e.preventDefault();
      keys[Math.min(tiles.length - 1, Math.max(0, to))].focus();
    });
    const copy = t.querySelector<HTMLButtonElement>('[data-copy]')!;
    copy.addEventListener('click', async () => {
      const name = t.dataset.name!;
      try { await navigator.clipboard.writeText(name); copy.textContent = 'Copied'; said.textContent = `${name} copied`; }
      catch { getSelection()?.selectAllChildren(t.querySelector('.name')!); copy.textContent = 'Press Ctrl+C'; }
      setTimeout(() => { copy.textContent = 'Copy name'; }, 1800);
    });
    t.querySelector('[data-full]')!.addEventListener('click', () => { show(null); document.dispatchEvent(new CustomEvent('full', { detail: { ...t.dataset } })); });
  });
}

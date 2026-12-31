// The top of the page: a lock screen that unlocks into a desktop.
import { calm, graphics, Scene } from '../gl/stage';
import type { Style } from '../gl/gpu';

const $ = <T extends HTMLElement>(s: string) => document.querySelector<T>(s)!;
const root = document.documentElement;
const hero = $('#top'), lock = $('#lock'), key = $<HTMLButtonElement>('#unlock'), desk = $('#desk'), said = $('#said');
const stills = { lock: $<HTMLImageElement>('#still-lock'), desk: $<HTMLImageElement>('#still-desk') };
const tiles = [...document.querySelectorAll<HTMLButtonElement>('#styles button')];
const paintOf = (d: DOMStringMap): Style => ({ style: d.style!, colors: d.colors!.split(' ') });

/** Someone who only looks should see it once, too. */
const BY_ITSELF = 6000;

let locked = 'locked' in root.dataset;
let ready = false;
let away = 0;
const scene = new Scene($<HTMLCanvasElement>('#sea'), paintOf(tiles[0].dataset), 1600 * 900);

// ---- Clock

const time = new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit' });
const day = new Intl.DateTimeFormat(undefined, { weekday: 'long', day: 'numeric', month: 'long' });
function clock() {
  const now = new Date();
  // As on Windows: no AM or PM on the lock screen.
  const text = time.formatToParts(now).filter((p) => p.type !== 'dayPeriod').map((p) => p.value).join('').trim();
  document.querySelectorAll('[data-time]').forEach((e) => { e.textContent = text; });
  $('[data-day]').textContent = day.format(now);
  setTimeout(clock, 60_000 - (now.getTime() % 60_000) + 20);
}
clock();

// ---- Locked and unlocked

function layers(front: number, back: number) {
  lock.style.opacity = String(front);
  lock.style.setProperty('--up', `${(1 - front) * -28}px`);
  desk.style.opacity = String(back);
  // Both stay painted, one of them see-through and inert. Painting them for the first time during the unlock costs frames.
  lock.style.visibility = desk.style.visibility = 'visible';
}
scene.onframe = () => { if (ready) layers(scene.engine.front, scene.engine.desk); };

function settle() {
  root.toggleAttribute('data-locked', locked);
  lock.inert = !locked;
  desk.inert = locked;
}

/** Without WebGL the two still pictures change places. */
function plain() {
  hero.classList.add('plain');
  hero.classList.toggle('open', !locked);
  layers(locked ? 1 : 0, locked ? 0 : 1);
}

const soon = <T>(p: Promise<T>, ms: number) => Promise.race([p, new Promise<false>((r) => setTimeout(() => r(false), ms))]);

async function unlock(byHand: boolean) {
  if (!locked) return;
  clearTimeout(away);
  locked = false;
  const focused = lock.contains(document.activeElement);
  settle();
  if (focused) $('#panel').focus({ preventScroll: true });
  if (byHand) said.textContent = 'Unlocked';
  if (hero.classList.contains('plain') || !(await soon(start(), 1500)) || !(await scene.play((e, now) => e.unlock(now)))) plain();
}

async function lockUp(paint?: Style) {
  locked = true;
  settle();
  said.textContent = 'Locked';
  key.focus({ preventScroll: true });
  if (hero.classList.contains('plain') || !(await scene.play((e, now) => e.lock(now), paint))) plain();
}

/** Same first frame as the still picture below it, so nobody notices the change. */
let started: Promise<boolean> | null = null;
function start() {
  return (started ??= (async () => {
    if (!graphics()) return false;
    if (locked || !ready) {
      // The scene begins where the page is: on the lock picture, unless the page was opened further down.
      if (!hero.classList.contains('open')) scene.engine.lock(performance.now());
      scene.engine.finish();
    }
    const ok = await scene.show();
    ready = ok;
    if (ok) scene.onframe();
    return ok;
  })());
}

key.addEventListener('click', () => unlock(true));
$('#relock').addEventListener('click', () => lockUp());
addEventListener('keydown', (e) => {
  if (!locked || e.defaultPrevented || e.ctrlKey || e.altKey || e.metaKey || ['Tab', 'Shift', 'Control', 'Alt', 'Meta', 'Escape'].includes(e.key) || /^F\d/.test(e.key)) return;
  const at = document.activeElement;
  if (at && at !== document.body && at !== key) return; // someone is using something else on the page
  if (scrollY > innerHeight / 2) return;
  e.preventDefault();
  unlock(true);
});

// A swipe up, or the wheel, opens it too, and only then does the page scroll.
let from: number | null = null;
hero.addEventListener('wheel', (e) => { if (locked && scrollY < 5) { e.preventDefault(); if (e.deltaY > 0) unlock(true); } }, { passive: false });
hero.addEventListener('touchstart', (e) => { from = locked && scrollY < 5 ? e.touches[0].clientY : null; }, { passive: true });
hero.addEventListener('touchmove', (e) => {
  if (from === null) return;
  const up = from - e.touches[0].clientY;
  if (up > 0 && e.cancelable) e.preventDefault();
  if (up > 36) unlock(true);
}, { passive: false });
hero.addEventListener('touchend', () => { from = null; });

// ---- Styles

function mark(style: string) {
  tiles.forEach((t) => t.setAttribute('aria-pressed', String(t.dataset.style === style)));
}
function pictures(t: DOMStringMap) {
  stills.lock.srcset = '';
  document.querySelectorAll('#top source').forEach((s) => s.remove());
  stills.lock.src = t.lock!;
  stills.desk.src = t.desk!;
}
for (const t of tiles) {
  t.addEventListener('click', async () => {
    mark(t.dataset.style!);
    hero.dataset.tone = t.dataset.tone;
    if (hero.classList.contains('plain') || !(await scene.play((e, now) => e.restyle(now), paintOf(t.dataset)))) { pictures(t.dataset); plain(); }
  });
}

/** From the library: this look, full screen, locked. */
document.addEventListener('full', (e) => {
  const d = (e as CustomEvent<DOMStringMap>).detail;
  if (!graphics()) return;
  mark(d.style!);
  hero.dataset.tone = d.tone;
  scrollTo({ top: 0, behavior: 'instant' });
  // Once the page is back at the top, the scene is on screen again and may move.
  requestAnimationFrame(() => requestAnimationFrame(async () => { if (await start()) lockUp(paintOf(d)); }));
});

// ---- Go

// The browser may have brought someone back to where they were on the page.
if (locked && scrollY > innerHeight / 2) locked = false;
if (!locked) hero.classList.add('open');
settle();
layers(locked ? 1 : 0, locked ? 0 : 1);
const idle = window.requestIdleCallback ?? ((f: () => void) => setTimeout(f, 200));
idle(async () => {
  if (!(await start())) return plain();
  idle(() => {
    if (!locked) return;
    scene.warm();
    // Too faint to see, but enough for the browser to paint the desktop's panel now.
    desk.style.opacity = '.004';
    setTimeout(() => { if (locked) desk.style.opacity = '0'; }, 400);
  });
});

if (locked && !calm.matches) {
  const wait = () => { clearTimeout(away); away = window.setTimeout(() => { if (locked && !document.hidden && scrollY < 5) unlock(false); else if (locked) wait(); }, BY_ITSELF); };
  wait();
}

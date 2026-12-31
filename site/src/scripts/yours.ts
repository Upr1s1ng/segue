// Two pictures of the visitor's own. They are read, cut and compared in this tab; there is no code here that sends anything.
import { calm, graphics, Scene } from '../gl/stage';
import type { Pictures } from '../gl/gpu';
import type { Maps } from '../gl/pair';

const $ = <T extends HTMLElement>(s: string) => document.querySelector<T>(s)!;
const box = $('#yours'), screen_ = $<HTMLButtonElement>('#screen'), say = $('#yours-say');
const slots = [...box.querySelectorAll<HTMLLabelElement>('.slot')];
const turns = [...box.querySelectorAll<HTMLInputElement>('input[name=turn]')];
const W = 1280, H = 720;
const NAMES: Record<string, string> = { melt: 'Melt', bleed: 'Ink', silk: 'Silk', rings: 'Ripple', depth: 'Depth', match: 'Match' };

const cut: (HTMLCanvasElement | null)[] = [null, null];
let maps: Maps | null = null;
let scene: Scene | null = null;
let open = false;
let job = 0;
let worker: Worker | null = null;
let own = false;

/** Cut to the shape of the screen, from the middle, on a plain ground if it is see-through. */
function crop(from: CanvasImageSource, w: number, h: number) {
  const c = document.createElement('canvas');
  c.width = W;
  c.height = H;
  const x = c.getContext('2d', { willReadFrequently: true })!, k = Math.max(W / w, H / h);
  x.fillStyle = '#d8d8d8';
  x.fillRect(0, 0, W, H);
  x.imageSmoothingQuality = 'high';
  x.drawImage(from, (W - w * k) / 2, (H - h * k) / 2, w * k, h * k);
  return c;
}

function preview(i: number) {
  const c = slots[i].querySelector('canvas')!;
  c.width = 320;
  c.height = 180;
  const x = c.getContext('2d')!;
  x.imageSmoothingQuality = 'high';
  x.drawImage(cut[i]!, 0, 0, 320, 180);
  slots[i].classList.add('full');
}

const chosen = () => turns.find((t) => t.checked)?.value ?? 'auto';
/** As in the app: Match only works for two pictures of the same scene. */
const turn = (m: Maps) => (chosen() === 'auto' ? m.turn : chosen() === 'match' && m.turn !== 'match' ? m.plain : chosen());

function tell() {
  if (!maps) return;
  const t = turn(maps);
  say.textContent = chosen() === 'auto' ? `Auto picked ${NAMES[t]} for these two.` : chosen() === 'match' && t !== 'match' ? `Match needs the same scene twice, so this is ${NAMES[t]}.` : '';
}

function label() {
  screen_.querySelector('span')!.textContent = open ? 'Lock again' : 'Unlock';
}

async function compare() {
  const n = ++job, [a, b] = cut;
  maps = null;
  if (!a || !b) return;
  say.textContent = 'Looking at how the two fit together…';
  const read = (c: HTMLCanvasElement) => ({ w: W, h: H, px: c.getContext('2d')!.getImageData(0, 0, W, H).data });
  worker ??= new Worker(new URL('../gl/pair.worker.ts', import.meta.url), { type: 'module' });
  const [A, B] = [read(a), read(b)];
  const m = await new Promise<Maps | null>((done) => {
    const hear = (e: MessageEvent<{ id: number; maps: Maps }>) => {
      if (e.data.id !== n) return;
      worker!.removeEventListener('message', hear);
      done(e.data.maps);
    };
    worker!.addEventListener('message', hear);
    worker!.onerror = () => done(null);
    worker!.postMessage({ id: n, a: A, b: B }, [A.px.buffer, B.px.buffer]);
  });
  if (n !== job) return;
  maps = m;
  if (!m) { say.textContent = 'That didn’t work in this browser. The app can still do it.'; return; }
  tell();
}

const paint = (): Pictures => ({ a: cut[0]!, b: cut[1]!, maps: maps!, turn: turn(maps!) });

/** Without WebGL, or with less motion asked for: the picture itself. */
function still() {
  const c = screen_.querySelector('canvas')!;
  c.width = W;
  c.height = H;
  c.getContext('2d', { alpha: false })!.drawImage(cut[open ? 1 : 0]!, 0, 0);
  c.classList.add('on');
}

async function lock() {
  open = false;
  label();
  if (!maps || !(await stage()?.play((e, now) => e.lock(now), paint()))) still();
}
async function unlock() {
  if (!cut[0] || !cut[1]) return;
  open = true;
  label();
  if (!maps || !(await stage()?.play((e, now) => e.unlock(now), paint()))) still();
}
function stage() {
  if (!graphics() || !maps) return null;
  if (!scene) {
    scene = new Scene(screen_.querySelector('canvas')!, paint(), W * H);
    scene.engine.lock(0);
    scene.engine.finish();
  }
  return scene;
}

async function put(i: number, file: Blob) {
  try {
    const p = await createImageBitmap(file, { imageOrientation: 'from-image' });
    cut[i] = crop(p, p.width, p.height);
    p.close();
    return true;
  } catch {
    say.textContent = 'This browser can’t open that file. JPG, PNG and WebP always work.';
    return false;
  }
}

/** One file goes to the slot it was given to, two fill both. */
async function take(files: File[], i: number) {
  const some = files.filter((f) => f.type.startsWith('image/') || /\.(heic|avif|jpe?g|png|webp)$/i.test(f.name)).slice(0, 2);
  if (!some.length) { if (files.length) say.textContent = 'That isn’t a picture.'; return; }
  const ok = some.length === 2 ? await Promise.all(some.map((f, n) => put(n, f))) : [await put(i, some[0])];
  if (!ok.every(Boolean)) return;
  own = true;
  open = false;
  label();
  preview(0);
  preview(1);
  still();
  await compare();
  if (maps && !calm.matches) setTimeout(unlock, 350);
}

slots.forEach((s, i) => {
  const input = s.querySelector('input')!;
  input.addEventListener('change', () => { take([...(input.files ?? [])], i); input.value = ''; });
});
let over = 0;
box.addEventListener('dragenter', (e) => { e.preventDefault(); over++; box.classList.add('over'); });
box.addEventListener('dragleave', () => { if (--over <= 0) { over = 0; box.classList.remove('over'); } });
box.addEventListener('drop', () => { over = 0; box.classList.remove('over'); });
// A picture dropped beside the slots must not replace the page.
addEventListener('dragover', (e) => e.preventDefault());
addEventListener('drop', (e) => {
  e.preventDefault();
  const slot = (e.target as Element).closest?.('.slot');
  take([...(e.dataTransfer?.files ?? [])], slot ? slots.indexOf(slot as HTMLLabelElement) : open || own ? 1 : 0);
});

screen_.addEventListener('click', () => (open ? lock() : unlock()));
$('#swap').addEventListener('click', async () => {
  if (!cut[0] || !cut[1]) return;
  cut.reverse();
  open = false;
  label();
  preview(0);
  preview(1);
  still();
  await compare();
});
turns.forEach((t) => t.addEventListener('change', async () => {
  tell();
  if (!maps) return;
  // Choosing one plays it, as in Settings.
  open = false;
  if (!(await stage()?.play((e, now) => { e.lock(now); e.finish(); }, paint()))) { still(); return label(); }
  if (!calm.matches) unlock();
  else label();
}));

// The example is fetched and worked out shortly before anyone gets here, and plays once by itself.
new IntersectionObserver(async ([e], o) => {
  if (!e.isIntersecting) return;
  o.disconnect();
  await Promise.all(slots.map(async (s, i) => {
    const img = new Image();
    img.src = s.dataset.example!;
    await img.decode();
    if (!own) cut[i] = crop(img, W, H);
  }));
  if (own) return;
  preview(0);
  preview(1);
  still();
  await compare();
  if (own || calm.matches || !graphics()) return;
  new IntersectionObserver(([e], o) => {
    if (!e.isIntersecting) return;
    o.disconnect();
    if (!own && !open) unlock();
  }, { threshold: 0.75 }).observe(screen_);
}, { rootMargin: '500px' }).observe(box);

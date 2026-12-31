import { looks } from 'virtual:segue-looks';

const all = looks;
const small = import.meta.glob<{ default: ImageMetadata }>('../stills/looks/*.avif', { eager: true });
const full = import.meta.glob<{ default: ImageMetadata }>('../stills/full/*.avif', { eager: true });
const find = (from: typeof small, dir: string, name: string) => {
  const f = from[`../stills/${dir}/${name}.avif`];
  if (!f) throw new Error(`No still picture for ${name}. Run node tools/stills.mjs, see README.md.`);
  return f.default;
};

/** As in library.rs: Dunes fill the picture with their sand, everything else stands on its background. */
const light = (l: { style: string; colors: string[] }) => {
  const c = l.colors[l.style === 'dunes' ? 2 : 0], [r, g, b] = [0, 2, 4].map((i) => parseInt(c.slice(i, i + 2), 16));
  return 0.299 * r + 0.587 * g + 0.114 * b > 127.5;
};

/** GPU milliseconds per frame over a whole unlock, from docs/PERFORMANCE.md, so there is one place to correct them. */
import performance from '../../../docs/PERFORMANCE.md?raw';
const cost = (title: string) => {
  const ms = new RegExp(`\\| ${title} \\| ([\\d.]+) \\|`).exec(performance)?.[1];
  if (!ms) throw new Error(`docs/PERFORMANCE.md has no time for ${title} any more`);
  return Number(ms);
};

export const styles = [...new Set(all.map((l) => l.style))].map((id) => {
  const title = id[0].toUpperCase() + id.slice(1);
  return {
    id,
    title,
    ms: cost(title),
    lock: find(full, 'full', `${id}-lock`).src,
    desk: find(full, 'full', `${id}-desk`).src,
    looks: all.filter((l) => l.style === id).map((l) => {
      const picture = find(small, 'looks', l.name.toLowerCase().replaceAll(' ', '-'));
      return { ...l, light: light(l), picture, still: picture.src };
    }),
  };
});
export const count = all.length;
export const tall = find(full, 'full', 'ribbons-lock-tall').src;

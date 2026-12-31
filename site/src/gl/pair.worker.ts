import { maps, type Img } from './pair';

onmessage = (e: MessageEvent<{ id: number; a: Img; b: Img }>) => {
  const { id, a, b } = e.data, m = maps(a, b);
  postMessage({ id, maps: m }, { transfer: [m.arrive.buffer, m.relief.buffer, m.shift.buffer] });
};

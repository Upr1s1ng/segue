# The Segue website

One page, built with [Astro](https://astro.build) and meant for Cloudflare Pages. Its pictures are not videos: the page draws them with the app's own shaders.

```
npm install
npm run dev
```

## How it works

- `tools/hlsl.mjs` turns `../src/*.hlsl` into WebGL 2 shaders while the site is built. Change a shader or a look in the app and the site follows.
- `src/gl/engine.ts`, `gpu.ts` and `pair.ts` are ports of `engine.rs`, `gfx.rs` and `pair.rs`. If you change the feel of an unlock there, change it here too.
- `src/gl/stage.ts` lets one picture move at a time. All share one WebGL context. Nothing is drawn at rest, off screen or in a hidden tab, and there are caps on size and frame rate.
- Without WebGL, or with reduced motion, the page uses the still pictures in `src/stills`. After changing a look, run `npm run dev -- --port 4331` and `node tools/stills.mjs` beside it.
- The times in the table come from `../docs/PERFORMANCE.md`.
- Your own pictures are read and compared in the browser. No code sends them anywhere.

## Checks

These use Microsoft Edge without a window and draw with the processor.

- `npx astro check`
- `npm run build`, then `node tools/check-page.mjs`: locks, unlocks, drops in pictures and so on, with the headers the page gets online.
- `node tools/check-shaders.mjs` and `node tools/check-pictures.mjs`: compare the page's pictures with frames the app has written to `../out`. Both need the dev server on port 4331.

`node tools/og.mjs` draws the link preview and the icons again.

## Publishing

The site is at <https://segueapp.pages.dev>, a Cloudflare Pages project called `segueapp`. Pushes don't deploy it. In Bash:

```
SITE_URL=https://segueapp.pages.dev npm run build
npx wrangler pages deploy dist --project-name segueapp --branch main
SITE=https://segueapp.pages.dev/ node tools/check-page.mjs
```

`SITE_URL` goes into the canonical link and the link preview.

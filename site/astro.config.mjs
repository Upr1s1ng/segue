import { defineConfig } from 'astro/config';
import { SITE_URL } from './site.config.mjs';
import { segue } from './tools/hlsl.mjs';

if (!SITE_URL) console.warn('\n  SITE_URL is not set: the canonical link and the share picture need it. See site/README.md.\n');

export default defineConfig({
  site: SITE_URL || 'http://localhost:4321',
  trailingSlash: 'always',
  devToolbar: { enabled: false },
  integrations: [{
    name: 'check-page',
    hooks: { 'astro:config:setup': ({ command, injectRoute }) => { if (command === 'dev') injectRoute({ pattern: '/check', entrypoint: './src/check.astro' }); } },
  }],
  vite: {
    plugins: [segue()],
    // Scripts stay in files so the Content-Security-Policy can forbid inline ones.
    build: { assetsInlineLimit: 0 },
    // The app's shaders and its list of looks live one folder up.
    server: { fs: { allow: ['..'] } },
  },
});

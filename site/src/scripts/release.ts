// The newest version and its installer, asked from GitHub once the download is near. Without an answer the button leads
// to the release page, which always works.
interface Release { tag_name: string; assets: { name: string; size: number; browser_download_url: string }[] }
const box = document.querySelector('#download')!;

new IntersectionObserver(async ([e], o) => {
  if (!e.isIntersecting) return;
  o.disconnect();
  try {
    const r = await fetch('https://api.github.com/repos/Upr1s1ng/segue/releases/latest', { referrerPolicy: 'no-referrer', signal: AbortSignal.timeout(8000) });
    if (!r.ok) return;
    const rel: Release = await r.json(), setup = rel.assets.find((a) => /^Segue-[\d.]+-Setup\.exe$/.test(a.name));
    if (!setup?.browser_download_url.startsWith('https://github.com/Upr1s1ng/segue/')) return;
    box.querySelector<HTMLAnchorElement>('[data-get]')!.href = setup.browser_download_url;
    box.querySelector('[data-version]')!.textContent = `Version ${rel.tag_name.replace(/^v/, '')}, ${(setup.size / 1048576).toFixed(1)} MB.`;
  } catch { /* the link still works */ }
}, { rootMargin: '600px' }).observe(box);

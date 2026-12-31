const root = document.documentElement, system = matchMedia('(prefers-color-scheme: dark)');
const button = document.querySelector<HTMLButtonElement>('#theme')!;
const dark = () => (root.dataset.theme ? root.dataset.theme === 'dark' : system.matches);
const tell = () => { button.setAttribute('aria-checked', String(dark())); };

button.addEventListener('click', () => {
  const t = dark() ? 'light' : 'dark';
  // Back on what the system says: follow the system again.
  const own = t !== (system.matches ? 'dark' : 'light');
  if (own) root.dataset.theme = t;
  else delete root.dataset.theme;
  try { if (own) localStorage.setItem('theme', t); else localStorage.removeItem('theme'); } catch { /* it lasts until the page closes */ }
  tell();
});
system.addEventListener('change', tell);
tell();

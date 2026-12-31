// Runs before the page is drawn, so neither the lock screen nor a saved choice of colours appears late.
(function (d) {
  try {
    var t = localStorage.getItem('theme');
    if (t === 'light' || t === 'dark') d.dataset.theme = t;
  } catch (e) {}
  if (!location.hash) d.dataset.locked = '';
})(document.documentElement);

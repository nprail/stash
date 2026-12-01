// runs before first paint (no inline script: CSP is script-src 'self')
try {
  var t = JSON.parse(localStorage.getItem('stash-ui') || '{}').state || {}
  var dark = t.theme === 'dark' || ((!t.theme || t.theme === 'system') && matchMedia('(prefers-color-scheme: dark)').matches)
  document.documentElement.classList.toggle('dark', dark)
} catch (e) {}

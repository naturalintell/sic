// Renders brand/visuals.html to assets/. Needs Playwright: node brand/render.js
// The colours are red #d7261e (#f0483e on dark), ink #141414 and grey #8c8c88. The fonts are STIX Two Text and IBM Plex.
const { chromium } = require('playwright'), path = require('path')
;(async () => {
  const proxy = process.env.HTTPS_PROXY ? { server: process.env.HTTPS_PROXY } : undefined
  const b = await chromium.launch({ proxy })
  const charts = ['numbers', 'proof', 'results', 'match', 'figures', 'tiers']
  for (const t of ['light', 'dark']) {
    const p = await b.newPage({ viewport: { width: 1280, height: 900 }, deviceScaleFactor: 2 })
    await p.goto('file://' + path.join(__dirname, 'visuals.html') + '?t=' + t, { waitUntil: 'networkidle' })
    await p.evaluate(() => document.fonts.ready)
    for (const id of t == 'light' ? ['banner', 'social', ...charts] : charts)
      await p.locator('#' + id).screenshot({ path: path.join(__dirname, '../assets', id + (t == 'dark' ? '-dark' : '') + '.png'), omitBackground: true })
  }
  await b.close()
})()

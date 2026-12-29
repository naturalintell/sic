// Renders brand/visuals.html to assets/, and the frames of the moving banner to OUT_DIR. Needs Playwright.
//   node brand/render.js OUT_DIR && python3 brand/pack.py OUT_DIR
// The colours are red #d7261e (#f0483e on dark), ink #141414 and grey #8c8c88. The fonts are STIX Two Text and IBM Plex.
const { chromium } = require('playwright'), path = require('path'), fs = require('fs')
;(async () => {
  const out = process.argv[2], proxy = process.env.HTTPS_PROXY ? { server: process.env.HTTPS_PROXY } : undefined
  const b = await chromium.launch({ proxy })
  const charts = ['numbers', 'proof', 'results', 'figures', 'tiers', ...[1, 2, 3, 4, 5, 6].map(i => 'case' + i)]
  const open = async (t, scale) => {
    const p = await b.newPage({ viewport: { width: 1280, height: 900 }, deviceScaleFactor: scale })
    await p.goto('file://' + path.join(__dirname, 'visuals.html') + '?t=' + t, { waitUntil: 'networkidle' })
    await p.evaluate(() => document.fonts.ready)
    return p
  }
  await Promise.all(['light', 'dark'].map(async t => {
    const p = await open(t, 2)
    for (const id of t == 'light' ? ['banner', 'social', ...charts] : charts)
      await p.locator('#' + id).screenshot({ path: path.join(__dirname, '../assets', id + (t == 'dark' ? '-dark' : '') + '.png'), omitBackground: true })
  }))
  if (out) {
    fs.mkdirSync(out, { recursive: true })
    const p = await open('light', 1.25), times = [], N = 22
    for (let i = 0; i <= N; i++) {
      await p.evaluate(at => banner(at), i / N)
      await p.locator('#banner').screenshot({ path: path.join(out, String(i).padStart(3, '0') + '.png') })
      times.push(i == 0 ? 1600 : i == N ? 3600 : 60)
    }
    fs.writeFileSync(path.join(out, 'times.json'), JSON.stringify(times))
  }
  await b.close()
})()

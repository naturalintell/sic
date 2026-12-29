// Renders brand/demo.html to PNG frames. Needs Playwright: node brand/demo.js OUT_DIR, then python3 brand/pack.py OUT_DIR
const { chromium } = require('playwright'), path = require('path'), fs = require('fs')
;(async () => {
  const out = process.argv[2], n = 'sic scan examples/'.length, times = []
  fs.mkdirSync(out, { recursive: true })
  const b = await chromium.launch({ proxy: process.env.HTTPS_PROXY ? { server: process.env.HTTPS_PROXY } : undefined })
  const p = await b.newPage({ viewport: { width: 1280, height: 640 }, deviceScaleFactor: 1.25 })
  await p.goto('file://' + path.join(__dirname, 'demo.html'), { waitUntil: 'networkidle' })
  await p.evaluate(() => document.fonts.ready)
  const shot = async (typed, found, ms) => { await p.evaluate(([a, b]) => step(a, b), [typed, found]); await p.screenshot({ path: path.join(out, String(times.length).padStart(3, '0') + '.png') }); times.push(ms) }
  await shot(0, 0, 700)
  for (let i = 2; i <= n; i += 2) await shot(i, 0, i == n ? 500 : 90)
  for (let f = 1; f <= 5; f++) await shot(n, f, 1000)
  await shot(n, 6, 4500)
  fs.writeFileSync(path.join(out, 'times.json'), JSON.stringify(times))
  await b.close()
})()

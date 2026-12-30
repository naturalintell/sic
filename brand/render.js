// Renders brand/visuals.html to assets/, and the frames of the moving banner to OUT_DIR. Needs Playwright.
//   node brand/render.js OUT_DIR [ADDRESS_OF_THE_SITE] && python3 brand/pack.py OUT_DIR
// With an address (https://natural.inc/sic/) it also takes the pictures of the tools. CHANNEL=chrome uses the Chrome you have.
// The colours are navy #12284c, ink #18202c and grey #8c97a6. Red #c4161c marks an error and nothing else.
// The fonts are STIX Two Text and IBM Plex.
const { chromium } = require('playwright'), path = require('path'), fs = require('fs')
;(async () => {
  const out = process.argv[2], site = process.argv[3], proxy = process.env.HTTPS_PROXY ? { server: process.env.HTTPS_PROXY } : undefined
  const b = await chromium.launch({ proxy, channel: process.env.CHANNEL })
  const charts = ['proof', ...[1, 2, 3, 4, 5, 6].map(i => 'case' + i)]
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
    // for the website, at their own size
    const q = await open('light', 1)
    for (const id of ['share', 'touch']) await q.locator('#' + id).screenshot({ path: path.join(out, id + '.png') })
  }
  if (site) await Promise.all([
    ['tool-paper', 'check/', '#checker', '[data-example^="field"]', '.spots image'],
    ['tool-references', 'reference-checker/', '#references-tool', '.sample', 'table.refs'],
    ['tool-grim', 'grim-test/', '#grim-tool', '[data-fill*="5.21"]', '.dots'],
  ].map(async ([name, where, tool, press, ready]) => {
    const p = await b.newPage({ viewport: { width: 760, height: 1200 }, deviceScaleFactor: 2 })
    await p.goto(new URL(where, site).href, { waitUntil: 'networkidle' })
    await p.click(`${tool} ${press}`)
    await p.waitForSelector(`${tool} .report ${ready}`, { timeout: 90000 })
    // the answer alone, without the buttons under it
    await p.addStyleTag({ content: `.bar,.drop,.tries,.private,textarea,.go,.after${tool == '#grim-tool' ? '' : ',.report .note'}${tool == '#references-tool' ? ',.finding,.skipped' : ''}{display:none!important}${tool}{padding:16px 26px 20px!important;margin:0}.verdict,.report:has(.verdict){margin-top:0!important;padding-top:0!important;border-top:0!important}` })
    await p.locator(tool).screenshot({ path: path.join(__dirname, '../assets', name + '.png') })
  }))
  if (out) {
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

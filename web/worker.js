// Keeps sic in a worker, so that a page stays responsive while it runs.
//
// The page sends { id, args, files, online } and gets { id, code, stdout } or { id, error }, and { id, asked } for each
// lookup. Files stay in this worker. Only with `online` are titles and identifiers of references sent, to Crossref,
// DataCite (for arXiv) and doi.org.

import { load } from './sic.js'

const unzip = async (name) => {
  const r = await fetch(new URL(name, import.meta.url))
  if (!r.ok) throw new Error(`${name}: HTTP ${r.status}`)
  const b = new Uint8Array(await r.arrayBuffer())
  if (b[0] !== 0x1f || b[1] !== 0x8b) return b // the server has unpacked it already
  return new Uint8Array(await new Response(new Blob([b]).stream().pipeThrough(new DecompressionStream('gzip'))).arrayBuffer())
}
let program, list
const start = () => (program ??= unzip('sic.wasm.gz').then(load).catch((e) => { program = undefined; throw e }))
const retracted = () => (list ??= unzip('retractions.tsv.gz').catch((e) => { list = undefined; throw e }))

const ask = (url) => {
  const x = new XMLHttpRequest()
  x.open('GET', url, false)
  x.timeout = 45000
  try { x.send() } catch { return { status: 0, body: '' } }
  return { status: x.status, body: x.responseText }
}
const xml = (s) => String(s ?? '').replace(/[&<>]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;' })[c])

// arXiv does not answer web pages, but every arXiv paper also has a DOI at DataCite, which does. This turns DataCite's
// records into the reply that arXiv would give.
//
// DataCite's search sometimes answers "no records" for a paper that it has. So a paper that a search leaves out only
// stays out of the reply, and sic then asks for it alone. Alone, it is missing only if DataCite's own record and doi.org
// both say so. Anything else is a failed lookup.
function arxiv(url) {
  const ids = new URL(url).searchParams.get('id_list').split(','), doi = (id) => '10.48550/arxiv.' + id.replace(/v\d+$/, '').toLowerCase()
  const entry = (id, a) => {
    const who = a.creators?.[0] ?? {}
    return `<entry><id>http://arxiv.org/abs/${xml(id)}</id><title>${xml(a.titles?.[0]?.title)}</title><published>${xml(a.publicationYear)}</published><author><name>${xml(`${who.givenName ?? ''} ${who.familyName ?? who.name ?? ''}`)}</name></author></entry>`
  }
  let body = ''
  if (ids.length === 1) {
    const r = ask('https://api.datacite.org/dois/' + doi(ids[0]))
    if (r.status === 200) body = entry(ids[0], JSON.parse(r.body).data.attributes)
    else if (r.status !== 404) return r
    else if (ask('https://doi.org/api/handles/' + doi(ids[0])).status !== 404) return { status: 503, body: '' }
  } else if (ids.length > 8) {
    // for a few papers, asking for each one is faster than a search
    for (let i = 0; i < ids.length; i += 25) {
      const r = ask(`https://api.datacite.org/dois?ids=${ids.slice(i, i + 25).map((id) => encodeURIComponent(doi(id))).join(',')}&page%5Bsize%5D=25&fields%5Bdois%5D=titles,creators,publicationYear`)
      if (r.status !== 200) continue
      const found = new Map(JSON.parse(r.body).data.map((d) => [d.id.toLowerCase(), d.attributes]))
      for (const id of ids.slice(i, i + 25)) if (found.has(doi(id))) body += entry(id, found.get(doi(id)))
    }
  }
  return { status: 200, body: `<feed>${body}</feed>` }
}

onmessage = async ({ data: { id, args, files = {}, online, warm } }) => {
  try {
    if (warm) return void (await start())
    const [sic, works] = await Promise.all([start(), retracted()])
    let asked = 0
    const get = online && ((url) => { postMessage({ id, asked: ++asked }); return url.startsWith('https://export.arxiv.org/') ? arxiv(url) : ask(url) })
    postMessage({ id, ...sic(args, { ...files, 'cache/sic/lexicons/retractions.tsv': works }, { get }) })
  } catch (e) {
    postMessage({ id, error: String(e?.message ?? e) })
  }
}

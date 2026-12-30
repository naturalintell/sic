// Runs the sic program (sic.wasm, built by web/build.sh) in a browser worker or in Node.
//
//   const sic = await load(bytesOrModule)
//   const { code, stdout } = sic(['scan', 'paper.pdf'], { 'paper.pdf': bytes }, { get })
//
// The program sees a small file system in memory and nothing else. It is WASI preview 1, as Rust's
// wasm32-wasip1 target uses it: only the calls that the program imports are written here.
// `get(url)` answers a lookup with { status, body }; without it, the program has no network.

const OK = 0, BADF = 8, INVAL = 28, NOENT = 44, NOSYS = 52, NOTDIR = 54, ROFS = 69
const DIR = 3, FILE = 4
const enc = new TextEncoder(), dec = new TextDecoder()

class Exit { constructor(code) { this.code = code } }

const clean = (p) => p.split('/').filter((x) => x && x !== '.').join('/')

export async function load(wasm) {
  const module = wasm instanceof WebAssembly.Module ? wasm : await WebAssembly.compile(wasm)
  return (args, files = {}, { get, stdin = '' } = {}) => run(module, args, files, get, stdin)
}

function run(module, args, given, get, stdin) {
  const files = new Map(Object.entries(given).map(([k, v]) => [clean(k), typeof v === 'string' ? enc.encode(v) : v]))
  const dirs = new Set([''])
  for (const k of files.keys()) for (let i = k.indexOf('/'); i > 0; i = k.indexOf('/', i + 1)) dirs.add(k.slice(0, i))
  const inDir = (d) => {
    const at = d ? d + '/' : '', seen = new Map()
    for (const [set, type] of [[files.keys(), FILE], [dirs, DIR]]) for (const k of set) {
      if (!k.startsWith(at) || k === d) continue
      const name = k.slice(at.length)
      if (name && !name.includes('/')) seen.set(name, type)
    }
    return [...seen]
  }
  // A lookup is a read of the file net/<address>: its first line is the status, the rest is the body.
  const lookup = (p) => {
    if (!p.startsWith('net/') || !get) return
    const r = get(decodeURIComponent(p.slice(4)))
    return enc.encode(`${r.status}\n${r.body}`)
  }

  const fds = [{ type: FILE, data: enc.encode(stdin), pos: 0 }, { out: [] }, { out: [] }, { type: DIR, path: '', pre: '/' }]
  const argv = ['sic', ...args].map((s) => enc.encode(s + '\0')), environ = ['XDG_CACHE_HOME=/cache'].map((s) => enc.encode(s + '\0'))
  let memory
  const view = () => new DataView(memory.buffer), bytes = () => new Uint8Array(memory.buffer)
  const str = (p, n) => dec.decode(bytes().slice(p, p + n))
  const vectors = (p, n) => Array.from({ length: n }, (_, i) => [view().getUint32(p + 8 * i, true), view().getUint32(p + 8 * i + 4, true)])
  const strings = (list) => ({
    sizes: (n, size) => { view().setUint32(n, list.length, true); view().setUint32(size, list.reduce((a, b) => a + b.length, 0), true); return OK },
    get: (ptrs, buf) => { for (const s of list) { view().setUint32(ptrs, buf, true); bytes().set(s, buf); ptrs += 4; buf += s.length } return OK },
  })
  const stat = (p, type, size) => {
    const v = view()
    for (let i = 0; i < 64; i += 8) v.setBigUint64(p + i, 0n, true)
    v.setUint8(p + 16, type); v.setBigUint64(p + 24, 1n, true); v.setBigUint64(p + 32, BigInt(size), true)
    return OK
  }
  const at = (fd, p, n) => clean((fds[fd]?.path ? fds[fd].path + '/' : '') + str(p, n))
  const a = strings(argv), e = strings(environ)

  const wasi = {
    args_sizes_get: a.sizes, args_get: a.get, environ_sizes_get: e.sizes, environ_get: e.get,
    clock_time_get: (_id, _precision, out) => { view().setBigUint64(out, BigInt(Math.round(Date.now() * 1e6)), true); return OK },
    random_get: (p, n) => { for (let i = 0; i < n; i += 65536) crypto.getRandomValues(bytes().subarray(p + i, p + Math.min(n, i + 65536))); return OK },
    sched_yield: () => OK,
    proc_exit: (code) => { throw new Exit(code) },
    fd_close: (fd) => (fds[fd] ? (delete fds[fd], OK) : BADF),
    fd_fdstat_get: (fd, p) => {
      if (!fds[fd]) return BADF
      const v = view()
      v.setBigUint64(p, 0n, true); v.setBigUint64(p + 8, ~0n & 0x1fffffffn, true); v.setBigUint64(p + 16, 0x1fffffffn, true)
      v.setUint8(p, fds[fd].type ?? 2)
      return OK
    },
    fd_filestat_get: (fd, p) => (fds[fd] ? stat(p, fds[fd].type ?? 2, fds[fd].data?.length ?? 0) : BADF),
    fd_prestat_get: (fd, p) => { if (!fds[fd]?.pre) return BADF; view().setUint32(p, 0, true); view().setUint32(p + 4, fds[fd].pre.length, true); return OK },
    fd_prestat_dir_name: (fd, p) => { bytes().set(enc.encode(fds[fd].pre), p); return OK },
    fd_read: (fd, iov, n, out) => {
      const f = fds[fd]
      if (!f?.data) return BADF
      let sum = 0
      for (const [p, len] of vectors(iov, n)) {
        const part = f.data.subarray(f.pos, f.pos + len)
        bytes().set(part, p); f.pos += part.length; sum += part.length
        if (part.length < len) break
      }
      view().setUint32(out, sum, true)
      return OK
    },
    fd_write: (fd, iov, n, out) => {
      const f = fds[fd]
      if (!f?.out) return BADF
      let sum = 0
      for (const [p, len] of vectors(iov, n)) { f.out.push(bytes().slice(p, p + len)); sum += len }
      view().setUint32(out, sum, true)
      return OK
    },
    fd_seek: (fd, offset, whence, out) => {
      const f = fds[fd]
      if (!f?.data) return BADF
      const to = Number(offset) + (whence === 1 ? f.pos : whence === 2 ? f.data.length : 0)
      if (to < 0) return INVAL
      f.pos = to; view().setBigUint64(out, BigInt(to), true)
      return OK
    },
    fd_readdir: (fd, buf, len, cookie, out) => {
      const d = fds[fd]
      if (d?.type !== DIR) return NOTDIR
      const list = (d.list ??= inDir(d.path)), end = buf + len
      let p = buf
      for (let i = Number(cookie); i < list.length && p < end; i++) {
        const name = enc.encode(list[i][0]), head = new DataView(new ArrayBuffer(24))
        head.setBigUint64(0, BigInt(i + 1), true); head.setUint32(16, name.length, true); head.setUint8(20, list[i][1])
        for (const part of [new Uint8Array(head.buffer), name]) { bytes().set(part.subarray(0, end - p), p); p += Math.min(part.length, end - p) }
      }
      view().setUint32(out, p - buf, true)
      return OK
    },
    path_create_directory: () => ROFS,
    path_readlink: () => INVAL,
    path_filestat_get: (fd, _flags, p, n, out) => {
      const k = at(fd, p, n)
      return files.has(k) ? stat(out, FILE, files.get(k).length) : dirs.has(k) ? stat(out, DIR, 0) : NOENT
    },
    path_open: (fd, _look, p, n, flags, _rights, _inherit, _fdflags, out) => {
      const k = at(fd, p, n)
      if (flags & 9) return ROFS // create or truncate
      let f
      if (dirs.has(k)) f = { type: DIR, path: k }
      else {
        const data = files.get(k) ?? lookup(k)
        if (!data) return NOENT
        if (flags & 2) return NOTDIR
        f = { type: FILE, data, pos: 0 }
      }
      view().setUint32(out, fds.push(f) - 1, true)
      return OK
    },
  }
  const imports = { wasi_snapshot_preview1: new Proxy(wasi, { get: (t, k) => t[k] ?? (() => NOSYS) }) }
  const instance = new WebAssembly.Instance(module, imports)
  memory = instance.exports.memory
  let code = 0, error
  try { instance.exports._start() } catch (x) { if (x instanceof Exit) code = x.code; else { code = 134; error = x } }
  const text = (f) => { const all = new Uint8Array(f.out.reduce((s, b) => s + b.length, 0)); let i = 0; for (const b of f.out) { all.set(b, i); i += b.length } return dec.decode(all) }
  const stdout = text(fds[1]), stderr = text(fds[2])
  if (error && !stderr) throw error
  return { code, stdout, stderr }
}

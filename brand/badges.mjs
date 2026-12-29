// Draws the README badges into assets/badges/. Needs: npm i badge-maker simple-icons
import { makeBadge } from 'badge-maker'
import * as icons from 'simple-icons'
import { mkdirSync, writeFileSync } from 'node:fs'
const out = new URL('../assets/badges/', import.meta.url)
mkdirSync(out, { recursive: true })
const badges = [
  ['checks', '81', 'checks', '#d7261e'],
  ['fields', '10', 'field playbooks', '#e8590c'],
  ['rust', 'Rust', 'fast', '#b7410e', 'siRust'],
  ['lean', 'Lean 4', 'proved', '#6f42c1'],
  ['mcp', 'MCP', 'server', '#0b7285', 'siModelcontextprotocol'],
  ['claude', 'Claude Code', 'skill', '#c15f3c', 'siClaude'],
  ['private', 'scans', 'run on your machine', '#1971c2'],
  ['license', 'license', 'Apache 2.0', '#2b8a3e'],
  ['prs', 'PRs', 'welcome', '#c2255c', 'siGithub'],
]
for (const [file, label, message, color, icon] of badges) {
  const logo = icon && `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#fff" d="${icons[icon].path}"/></svg>`
  writeFileSync(new URL(file + '.svg', out), makeBadge({ label, message, color, labelColor: '#2b2b2b', style: 'for-the-badge', idSuffix: file, ...(logo && { logoBase64: 'data:image/svg+xml;base64,' + Buffer.from(logo).toString('base64') }) }) + '\n')
}

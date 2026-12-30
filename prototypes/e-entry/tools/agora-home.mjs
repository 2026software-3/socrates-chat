// 產生提案十一登入後的內頁：和 c-interior 相同，只把側欄地圖與地名換成雅典。內頁或地圖改過就重跑：node tools/agora-home.mjs
import { readFileSync, writeFileSync } from 'node:fs'
import { AREAS, BLOCKS, HILL, LABELS, WAY } from '../shared/agora-plan.js'

const at = (p) => new URL(p, import.meta.url)
let s = readFileSync(at('../../c-interior/index.html'), 'utf8')
const cut = (from, to, by) => { const a = s.indexOf(from), b = s.indexOf(to, a); if (a < 0 || b < 0) throw new Error(`找不到：${from}`); s = s.slice(0, a) + by + s.slice(b) }
const swap = (from, to) => { if (!s.includes(from)) throw new Error(`找不到：${from}`); s = s.replaceAll(from, to) }

const nav = { home: 'south', practice: 'tholos', talks: 'zeus', points: 'heroes', companion: 'hephaistos', profile: 'metroon', 't-classes': 'south', 't-topics': 'metroon', 't-books': 'heroes', 't-students': 'basileios', 't-summaries': 'zeus' }
const names = Object.fromEntries(Object.entries(nav).map(([id, b]) => [id, { b, la: AREAS[b].la }]))
const B = Object.fromEntries(Object.entries(AREAS).map(([k, a]) => [k, { poche: a.d, open: '', pin: a.pin }]))
const face = 'font-family="Entry Greek, serif"'

swap('<meta charset="utf-8">', '<meta charset="utf-8">\n<!-- 由 e-entry/tools/agora-home.mjs 產生，不要手改 -->\n<base href="../../c-interior/">')
swap('系統內頁：地圖與刻字', '系統內頁，雅典地圖')
swap('</head>', `<style>@font-face { font-family: 'Entry Greek'; src: url('../e-entry/fonts/gfs-didot-entry.woff2?v=5') format('woff2'); }\n:root { --face-latin: 'Entry Greek', 'IM Fell English SC', serif; }</style>\n</head>`)
swap('const I = window.Interior;', `const I = window.Interior;
  const AGORA = ${JSON.stringify(names)}, NUM = ['Α', 'Β', 'Γ', 'Δ', 'Ε', 'ΣΤ'];
  for (const list of Object.values(I.NAV)) list.forEach((n, i) => Object.assign(n, AGORA[n.id], { n: NUM[i] }));
  addEventListener('click', (e) => { if (e.target.closest('#logout')) { e.stopPropagation(); location.href = '../e-entry/11-agora/'; } }, true);`)
cut('    tabularium: { poche', '  };\n  function dots', Object.entries(B).map(([k, v]) => `    ${k}: ${JSON.stringify(v)},\n`).join(''))
cut('      <g fill="url(#blk)"', '      ${blds}${pin}', `      <g fill="url(#blk)" stroke="var(--ink)" stroke-width=".5">${BLOCKS.map((d) => `<path d="${d}"/>`).join('')}</g>
      <g fill="none" stroke="var(--ink-soft)" stroke-width=".4">${HILL.map((d) => `<path d="${d}"/>`).join('')}</g>
      <path d="${WAY}" fill="none" stroke="var(--ink-soft)" stroke-width=".8" stroke-dasharray="2.5 2"/>
      ${LABELS.map(([t, x, y, size, gap, a]) => `<text transform="translate(${x} ${y}) rotate(${a})" ${face} font-size="${size}" letter-spacing="${gap}" fill="var(--ink-soft)">${t}</text>`).join('')}\n`)
swap('Pianta del Foro', 'ΑΓΟΡΑ'); swap('PASSVS C', '40 公尺'); swap('Schola Socratica · MMXXVI', 'ΣΩΚΡΑΤΟΥΣ ΔΙΑΤΡΙΒΗ'); swap('Schola Socratica', 'ΣΩΚΡΑΤΟΥΣ ΔΙΑΤΡΙΒΗ')
writeFileSync(at('../11-agora/home.html'), s)

// 內頁左上的那張平面圖（Pianta del Foro）：線條、尺寸與內頁側欄相同（c-interior/index.html 的 planSVG）。
// 每棟建築在內頁都是一個頁面；入口先讓人認得它。
export const AREAS = {
  basilica: { n: 'I', name: '尤利亞會堂', zh: '我的教室', pin: [113, 120], d: '<rect x="70" y="104" width="86" height="32"/>' },
  vesta: { n: 'II', name: '灶神殿', zh: '個人練習', pin: [196, 74], d: '<circle cx="196" cy="74" r="11"/>' },
  rostra: { n: 'III', name: '講壇', zh: '我的對話', pin: [53, 56], d: '<path d="M40 52h26v9H40z"/><path d="M40 61q13 7 26 0z"/>' },
  saturn: { n: 'IV', name: '農神殿', zh: '點數與任務', pin: [51, 91], d: '<rect x="42" y="78" width="18" height="26"/><rect x="60" y="84" width="6" height="14"/>' },
  castor: { n: 'V', name: '卡斯托神殿', zh: '我的蘇格拉底', pin: [175, 118], d: '<rect x="164" y="100" width="22" height="36"/><rect x="167" y="94" width="16" height="6"/>' },
  tabularium: { n: 'VI', name: '檔案館', zh: '個人檔案', pin: [20, 55], d: '<rect x="8" y="16" width="24" height="78"/>' },
  curia: { n: '', name: '元老院', zh: '從這裡登入', pin: [92, 24], d: '<rect x="80" y="10" width="24" height="28"/>' },
}
/** 指到建築時的說明：登入後它是哪一頁 */
export const tagText = (k) => (k === 'curia' ? ['元老院', '從這裡登入'] : [AREAS[k].name, `登入後是「${AREAS[k].zh}」`])
/** 內頁那張圖在畫面上的位置：寬、左上角 */
export const HOME_MAP = () => (innerWidth < 760 ? { w: 40, x: 16, y: 13.4 } : { w: 183, x: 16, y: 74 })

const smooth = (p) => { let d = `M${p[0]}`; for (let i = 0; i < p.length - 1; i++) { const a = p[Math.max(0, i - 1)], b = p[i], c = p[i + 1], e = p[Math.min(p.length - 1, i + 2)]; d += `C${b[0] + (c[0] - a[0]) / 6} ${b[1] + (c[1] - a[1]) / 6} ${c[0] - (e[0] - b[0]) / 6} ${c[1] - (e[1] - b[1]) / 6} ${c[0]} ${c[1]}` } return d }
/** route：走過的路；回傳 svg 與更新用的函式 */
export function mountPlan(box, route) {
  box.innerHTML = `<svg viewBox="0 0 220 150" aria-hidden="true"><defs><pattern id="blk" width="3.2" height="3.2" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><path d="M0 0v3.2" stroke="#1F1A16" stroke-width=".55"/></pattern></defs>
<rect x=".5" y=".5" width="219" height="149" fill="none" stroke="rgb(31 26 22 / .28)"/>
<g fill="url(#blk)" stroke="#1F1A16" stroke-width=".5"><path d="M0 0h70v6H38v4H0z"/><path d="M112 0h108v40h-6V12h-60l-8-6h-34z"/><path d="M0 100h4v50H0z"/><path d="M60 140h96v10H60z"/><path d="M200 96h20v54h-30v-10h10z"/><path d="M118 44h30v20h-30z"/></g>
<path d="M32 66 C 70 70, 120 70, 150 68 S 200 62, 220 60" fill="none" stroke="#4A4038" stroke-width=".8" stroke-dasharray="2.5 2"/>
<text x="124" y="80" font-size="6.5" letter-spacing="1.2">VIA SACRA</text><text x="86" y="60" font-size="7" letter-spacing="1.6">FORVM</text>
${Object.entries(AREAS).map(([k, a]) => `<g class="bld" data-b="${k}">${a.d}</g>`).join('')}
<path class="trail" d="${smooth(route)}" pathLength="1"/><g class="pin"><circle r="7"/><text>I</text></g><circle class="me" r="4.4"/></svg>`
  const el = (s) => box.querySelector(s), trail = el('.trail'), me = el('.me'), blds = [...box.querySelectorAll('.bld')]; let hot = ''
  el('.pin').setAttribute('transform', `translate(${AREAS.basilica.pin})`)
  return {
    blds,
    /** at：他在平面圖的位置；walked：走到第幾成；k：正指著哪一棟 */
    set(at, walked, k) { me.setAttribute('cx', at[0].toFixed(1)); me.setAttribute('cy', at[1].toFixed(1)); trail.style.strokeDashoffset = (1 - walked).toFixed(4); if (k !== hot) { hot = k; for (const b of blds) b.classList.toggle('is-hover', b.dataset.b === k) } },
  }
}

// 游標互動：指到哪一棟，那一棟描上紅粉筆，旁邊的小牌說它登入後是哪一頁。觸控就是點一下。提案五、七、十共用。
import { AREAS, tagText } from './plan.js'
/** on()：現在能不能互動；onHot(名稱)：換了一棟時通知（例如點亮地圖） */
export function lookAround({ view, ID, on, tag, onHot }) {
  const names = Object.fromEntries(Object.entries(ID).filter(([k]) => AREAS[k]).map(([k, v]) => [v, k])), U = view.U
  const p = { x: 0, y: 0, inside: false, until: 0 }; let id = 0, want = 0, a = 0, forced = 0, shown = ''
  const scene = (e) => !e.target.closest?.('button, a, .card, .say, .atlas, .key, .login, .top')
  addEventListener('pointermove', (e) => { if (e.pointerType !== 'mouse') return; p.x = e.clientX; p.y = e.clientY; p.inside = scene(e); p.until = 0 }, { passive: true })
  document.addEventListener('pointerleave', () => { p.inside = false })
  addEventListener('click', (e) => { if (e.pointerType === 'mouse' || !scene(e)) return; p.x = e.clientX; p.y = e.clientY; p.inside = true; p.until = performance.now() + 2600 })
  addEventListener('scroll', () => { if (p.until) p.inside = false }, { passive: true })
  return {
    /** 從地圖或清單指過來 */
    force(k) { forced = k ? ID[k] : 0 },
    get hot() { return want ? names[want] : '' },
    get point() { return p },
    step() {
      if (p.until && performance.now() > p.until) { p.inside = false; p.until = 0 }
      want = forced || (on() && p.inside ? view.pick(p.x, p.y) : 0)
      if (want !== id) { a -= 0.16; if (a <= 0) { a = 0; id = want } } else a = Math.min(1, a + 0.12)
      if (!id) a = 0
      U.uHot.value = id; U.uHotA.value = a
      const k = want && !forced ? names[want] : ''; if (k !== shown) { shown = k; if (k) { const [t, s] = tagText(k); tag.innerHTML = `<b>${t}</b><span>${s}</span>` } tag.classList.toggle('on', !!k) } onHot?.(want ? names[want] : '')
      if (shown) { const w = tag.offsetWidth, h = tag.offsetHeight; tag.style.transform = `translate(${Math.max(8, Math.min(innerWidth - w - 8, p.x + 18))}px, ${Math.max(64, p.y - h - 14)}px)` }
    },
  }
}

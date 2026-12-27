// 隨時登入：從當下的畫面直接接一段約一秒的短動畫到登入，不經過捲動的故事；按「返回」或 Esc 原路倒轉，停在剛才的位置。
import gsap from 'gsap'

/** story() 給目前的 { st, tl }；scene(t) 把這個提案的短動畫加進時間軸 t；onBack 在完全退回後執行 */
export function quickLogin({ story, scene, onOpen, onBack }) {
  const root = document.documentElement, $ = (s) => document.querySelector(s), btn = $('.top-login')
  let t = null, isIn = false, login = null
  const focus = () => (matchMedia('(pointer: coarse)').matches ? $('#login-title') : $('#acc')).focus({ preventScroll: true }) // 手機先不叫出鍵盤，動畫才看得完整
  const enter = (instant = false) => {
    const { st } = story()
    if (!isIn && st.progress > 0.945) { focus(); return } // 已經捲到登入
    isIn = true; btn.textContent = '返回'; btn.setAttribute('aria-label', '返回剛才的畫面'); root.classList.add('over'); login.setOpen(true); if (!$('.login').contains(document.activeElement)) focus() // 正在填表單時重排，不搶焦點
    if (t) { t.timeScale(1).play(); return } // 退到一半又按登入
    st.getTween()?.pause(); onOpen?.()
    t = gsap.timeline({ data: 'quick', onReverseComplete: () => { t = null; root.classList.remove('over'); onBack?.(); st.getTween()?.play() } }).to('.story', { autoAlpha: 0, duration: 0.28, ease: 'power1.out' }, 0)
    scene(t)
    if (instant) t.progress(1)
  }
  const back = () => {
    if (!isIn || !t || login.pending || root.classList.contains('gone')) return
    isIn = false; btn.textContent = '登入'; btn.removeAttribute('aria-label'); login.setOpen(false); btn.focus({ preventScroll: true })
    t.timeScale(1.35).reverse()
  }
  addEventListener('keydown', (e) => { if (e.key === 'Escape') back() })
  return {
    bind(l) { login = l },
    enter,
    toggle: () => (isIn ? back() : enter()),
    get active() { return !!t },
    /** 視窗大小改變：先放掉短動畫，重建故事，再直接回到登入 */
    rebuild(fn) { const was = isIn; if (t) { t.kill(); t = null; isIn = false; gsap.set('.story', { clearProps: 'all' }) } fn(); if (was) enter(true); else root.classList.remove('over') },
  }
}

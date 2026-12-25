// 三個提案共用：登入表單行為、頁首、減少動態判斷。內容皆為示意，不會送出任何資料。
// 需要 WebGL 的提案在 <html data-gl> 標明；開不了就走靜態版，主視覺換成預先算好的圖
const root = document.documentElement
const probe = () => { try { const gl = document.createElement('canvas').getContext('webgl2'); gl?.getExtension('WEBGL_lose_context')?.loseContext(); return !!gl } catch { return false } }
const noGL = 'gl' in root.dataset && (new URLSearchParams(location.search).has('nogl') || !probe())
root.classList.toggle('no-gl', noGL)
export let still = noGL || matchMedia('(prefers-reduced-motion: reduce)').matches || new URLSearchParams(location.search).has('still')
export const isSmall = () => innerWidth < 760
if ('scrollRestoration' in history) history.scrollRestoration = 'manual'
document.documentElement.classList.toggle('moving', !still)
document.documentElement.classList.toggle('still', still)

// 3D 載到一半失敗時，整頁換成排好版的靜態版，不留下沒有畫面的動態版
export function useStatic(e) {
  console.warn('3D 載入失敗，改用靜態版', e)
  still = true
  root.classList.add('no-gl', 'still'); root.classList.remove('moving')
}

// 3D 還在載入時就按了登入：先記住，載好馬上進場
let early = false
const note = () => { early = true }
document.querySelector('.top-login')?.addEventListener('click', note)

const FORM = `
<form class="login" novalidate>
  <h2 id="login-title" tabindex="-1">登入</h2>
  <p class="sub">登入後會帶你到自己的首頁。</p>
  <p class="form-error" id="login-error" role="alert"></p>
  <div class="field"><label for="acc">學號或電子郵件</label><input id="acc" name="username" autocomplete="username" autocapitalize="off" spellcheck="false" required><span class="rule"></span></div>
  <div class="field"><label for="pwd">密碼</label><input id="pwd" name="password" type="password" autocomplete="current-password" required><span class="rule"></span></div>
  <p class="hint">忘記密碼？請聯絡教師或管理者重設。</p>
  <button class="btn btn-main" type="submit">登入</button>
  <div class="or" aria-hidden="true">或</div>
  <button class="btn btn-quiet" type="button" data-google>使用 Google 登入</button>
  <p class="hint">本系統不開放自行註冊，帳號由教師或管理者匯入名單後開通。</p>
</form>`

/** 建立登入區。jump(instant) 由各提案實作「直接到登入」；leave(done) 是登入成功後的離場動畫。 */
/** home：登入成功後直接接到內頁原型（第二輪的提案用）。 */
/** quick：隨時從當下的畫面短動畫進登入（第二輪的提案用，見 quick.js）；沒給就用 jump 捲到底。 */
export function setupLogin({ jump, leave, home, quick }) {
  const wrap = document.querySelector('.login-wrap')
  wrap.innerHTML = FORM
  const form = wrap.querySelector('form')
  const err = wrap.querySelector('.form-error')
  const acc = form.querySelector('#acc'), pwd = form.querySelector('#pwd')
  const params = new URLSearchParams(location.search)
  const after = document.querySelector('.after')
  const setOpen = (open) => {
    if (still) return
    if (wrap.inert === !open) return
    wrap.inert = !open
    document.documentElement.classList.toggle('is-login', open)
  }
  if (!still) wrap.inert = true

  const fail = (text, fields = []) => {
    err.textContent = text
    for (const f of [acc, pwd]) { const bad = fields.includes(f); bad ? f.setAttribute('aria-invalid', 'true') : f.removeAttribute('aria-invalid'); bad ? f.setAttribute('aria-describedby', 'login-error') : f.removeAttribute('aria-describedby') }
    fields[0]?.focus()
  }
  const done = () => {
    const finish = () => { if (home) { location.href = home; return } after.hidden = false; after.querySelector('button').focus() }
    document.documentElement.classList.add('gone')
    still || !leave ? finish() : leave(finish)
  }
  let pending = false
  const busy = (btn, then) => {
    if (pending) return // 送出中：不重複送，也不能退回故事（quick.js 會看 pending）
    pending = true; btn.setAttribute('aria-busy', 'true')
    setTimeout(() => { pending = false; btn.removeAttribute('aria-busy'); then() }, still ? 200 : 1000)
  }
  form.addEventListener('submit', (e) => {
    e.preventDefault(); if (pending) return
    if (!acc.value.trim()) return fail('請輸入學號或電子郵件。', [acc])
    if (!pwd.value) return fail('請輸入密碼。', [pwd])
    fail('')
    busy(form.querySelector('.btn-main'), () => (pwd.value === 'wrong' ? fail('學號、電子郵件或密碼錯誤。', [pwd, acc]) : done()))
  })
  form.querySelector('[data-google]').addEventListener('click', (e) => { if (pending) return; fail(''); busy(e.currentTarget, done) })
  after?.querySelector('button').addEventListener('click', () => location.reload())

  document.querySelector('.top-login').removeEventListener('click', note)
  if (early) queueMicrotask(() => document.querySelector('.top-login').click())
  document.querySelector('.top-login').addEventListener('click', () => {
    if (still) { wrap.scrollIntoView(); acc.focus(); return }
    if (quick) { quick.toggle(); return }
    jump(false); setOpen(true); acc.focus({ preventScroll: true })
  })
  // 回訪者與帶錯誤碼回來的人：第一眼就是登入
  if (params.has('login') || params.has('error')) {
    queueMicrotask(() => { // 等呼叫端把時間軸建好
      if (still) wrap.scrollIntoView(); else if (quick) quick.enter(true); else { jump(true); setOpen(true) }
      if (params.has('error')) fail('你取消了授權，尚未登入。')
    })
  }
  const api = { setOpen, wrap, form, get pending() { return pending } }
  quick?.bind(api)
  return api
}

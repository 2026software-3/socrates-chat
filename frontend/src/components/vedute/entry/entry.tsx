import { ArrowDown, Globe } from 'lucide-react'
import { Fragment, useEffect, useEffectEvent, useRef, useState, type ReactNode } from 'react'
import agora from '@/assets/entry/agora.webp'
import { useT } from '@/i18n'
import './entry.css'
import { modeOf } from './layout'
import { places, sites, type Place } from './plan'
import type { Phase, Story } from './story'

const LINES = [
  ['entry.you', 'entry.say1'], ['entry.socrates', 'entry.ask1'], ['entry.you', 'entry.say2'], ['entry.socrates', 'entry.ask2'],
  ['entry.you', 'entry.say3'], ['entry.socrates', 'entry.ask3'], ['entry.you', 'entry.say4'],
] as const

/** 開啟減少動態、沒有 WebGL 2，或只能用 CPU 算圖（一秒畫不到幾格）：改用排好版的靜態版 */
function canMove() {
  if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return false
  try {
    const context = document.createElement('canvas').getContext('webgl2', { failIfMajorPerformanceCaveat: true })
    if (!context) return false
    // 瀏覽器不一定把軟體算圖當成效能不足，所以再看繪圖裝置的名稱
    const info = context.getExtension('WEBGL_debug_renderer_info')
    const renderer = String(context.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : context.RENDERER))
    context.getExtension('WEBGL_lose_context')?.loseContext()
    return !/swiftshader|llvmpipe|softpipe|software|basic render/i.test(renderer)
  } catch {
    return false
  }
}

function Lines({ text }: { text: string }) {
  return text.split('\n').map((line, i) => <Fragment key={i}>{i > 0 && <br />}{line}</Fragment>)
}

const Greek = ({ children }: { children: string }) => <span lang="el" aria-hidden="true" className="entry-greek">{children}</span>

/** 登入區的標題，下面刻上王者柱廊的希臘文 */
export function EntryHeading({ children }: { children: ReactNode }) {
  return <h2 tabIndex={-1} className="entry-heading">{children}<Greek>{sites.basileios.la}</Greek></h2>
}

type EntryProps = {
  /** 開頁就在登入：回訪者，或帶著錯誤回來的人 */
  start: 'story' | 'login'
  /** 正在送出，不能退回故事 */
  busy: boolean
  /** 頁首的語言切換 */
  actions: ReactNode
  /** 登入表單 */
  children: ReactNode
}

/**
 * 產品的入口：捲動時跟著句點走過雅典的阿哥拉，最後停在登入；頁首的按鈕隨時可以直接進登入。
 * 減少動態或沒有 WebGL 時，同一份內容排成一般頁面，表單直接可用。
 */
export function Entry({ start, busy, actions, children }: EntryProps) {
  const t = useT()
  const [still, setStill] = useState(() => !canMove())
  const [first] = useState(start)
  const [mode] = useState(() => modeOf(window.innerWidth, window.innerHeight)) // 之後由 story.ts 隨視窗更新
  const [phase, setPhase] = useState<Phase>(first)
  const [place, setPlace] = useState<Place | null>(null)
  const rootRef = useRef<HTMLDivElement>(null)
  const loginRef = useRef<HTMLElement>(null)
  const storyRef = useRef<Story | null>(null)
  const early = useRef(false) // 動畫還沒載好就按了登入

  const isBusy = useEffectEvent(() => busy)
  const settle = useEffectEvent(() => { if (phase !== 'story') loginRef.current?.scrollIntoView() })

  useEffect(() => {
    if (still) return settle()
    let active = true
    const calm = window.matchMedia('(prefers-reduced-motion: reduce)')
    const settleDown = () => setStill(true) // 看到一半才開啟減少動態
    calm.addEventListener('change', settleDown)
    import('./story').then(({ startStory }) => {
      if (!active) return
      storyRef.current = startStory(rootRef.current!, {
        start: first, onPhase: setPhase, onPlace: setPlace, onFail: () => setStill(true), isBusy: () => isBusy(),
      })
      if (early.current) storyRef.current.toggle()
    }).catch((error: unknown) => {
      console.warn('The moving entry is unavailable', error)
      if (active) setStill(true)
    })
    return () => {
      active = false
      calm.removeEventListener('change', settleDown)
      storyRef.current?.dispose()
      storyRef.current = null
    }
  }, [still, first])

  function toggle() {
    if (still) {
      loginRef.current?.scrollIntoView()
      loginRef.current?.querySelector('input')?.focus({ preventScroll: true })
    } else if (storyRef.current) storyRef.current.toggle()
    else early.current = true
  }

  const atLogin = !still && phase === 'login'
  return (
    <div ref={rootRef} className="entry" data-motion={still ? 'still' : 'moving'} data-phase={still ? undefined : phase} data-mode={mode}>
      <header className="entry-top">
        <h1 className="entry-brand">{t('entry.brand')}<Greek>ΣΩΚΡΑΤΟΥΣ ΔΙΑΤΡΙΒΗ</Greek></h1>
        <div className="entry-actions">
          <div className="entry-lang">{actions}<Globe aria-hidden="true" strokeWidth={1.5} /></div>
          <button type="button" className="entry-toggle" aria-label={t(atLogin ? 'entry.toStory' : 'entry.toLogin')} onClick={toggle}>
            {t(atLogin ? 'entry.back' : 'entry.login')}
          </button>
        </div>
      </header>
      <main data-start={first}>
        <div className="entry-stage">
          <div className="entry-view" aria-hidden="true" />
          {still && <img src={agora} alt="" className="entry-picture" />}
          <div className="entry-story">
            <div className="entry-beat entry-hero">
              <h2><Lines text={t('entry.title')} /></h2>
              <p>{t('entry.lead')}</p>
            </div>
            <section className="entry-talk" aria-label={t('entry.sample')}>
              <ol>
                {LINES.map(([who, line]) => (
                  <li key={line} className="entry-beat entry-say" data-who={who === 'entry.you' ? 'you' : 'socrates'}>
                    <span className="entry-who"><Greek>{who === 'entry.you' ? 'ΜΑΘΗΤΗΣ' : 'ΣΩΚΡΑΤΗΣ'}</Greek> {t(who)}</span>
                    <Lines text={t(line)} />
                  </li>
                ))}
              </ol>
            </section>
            <div className="entry-beat entry-full"><h2><Lines text={t('entry.map')} /></h2></div>
            <button type="button" className="entry-beat entry-cue" aria-label={t('entry.cue')} onClick={() => storyRef.current?.next()}>
              <ArrowDown aria-hidden="true" strokeWidth={1.5} />
            </button>
          </div>
          <ul className="entry-places" aria-label={t('entry.places')}>
            {places.map((name) => (
              <li key={name}><b>{t(`entry.${name}`)}</b><span className="entry-colon">{t('entry.colon')}</span>{t(`entry.${name}.offers`)}</li>
            ))}
          </ul>
          <p className="entry-tag" aria-hidden="true" data-shown={place ? '' : undefined}>
            {place && <><b>{t(`entry.${place}`)}</b><span>{t(`entry.${place}.offers`)}</span></>}
          </p>
        </div>
        <div className="entry-plate" aria-hidden="true" />
        <section ref={loginRef} className="entry-login" inert={!still && phase === 'story'}>{children}</section>
        <div className="entry-track" aria-hidden="true" />
      </main>
    </div>
  )
}

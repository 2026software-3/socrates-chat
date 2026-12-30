import type { ComponentProps, ReactNode } from 'react'
import type { LucideIcon } from 'lucide-react'
import { LangSwitcher } from '@/components/lang-switcher'
import { AgoraBackdrop } from '@/components/vedute/entry/agora-backdrop'
import { useT } from '@/i18n'
import './auth-frame.css'

/** 不需要登入也看得到的頁面共用的頁首：品牌與語言切換 */
export function PublicHeader() {
  const t = useT()
  return (
    <header className="flex h-14 shrink-0 items-center justify-between gap-4 border-b-2 border-ink px-6 md:px-10">
      <span className="type-h3 whitespace-nowrap">{t('entry.brand')}</span>
      <LangSwitcher />
    </header>
  )
}

/** 登入後還不能進系統時的外框：和入口同一座阿哥拉，面板放在左上的天空；手機下方留出蘇格拉底的高度，表單再長也不蓋住他。 */
export function AuthFrame({ children }: { children: ReactNode }) {
  return (
    <div className="flex min-h-svh flex-col bg-paper text-ink">
      <PublicHeader />
      <main className="relative flex flex-1 flex-col items-center px-7 pt-7 pb-56 md:items-start md:p-10">
        <AgoraBackdrop />
        <div aria-hidden="true" className="pointer-events-none absolute inset-3.5 border border-ink-faint" />
        <div className="relative flex w-full max-w-105 flex-col gap-4">{children}</div>
      </main>
    </div>
  )
}

export function AuthCard({ children, ...props }: { children: ReactNode } & ComponentProps<'section'>) {
  return (
    <section className="flex flex-col gap-5 bg-paper px-6 pt-5.5 pb-5" {...props}>
      {children}
    </section>
  )
}

type AuthHeadingProps = {
  id: string
  title: string
  icon: LucideIcon
  /** 圖示刻好後再動一下：turn 翻半圈、rock 來回扳 */
  gesture?: 'turn' | 'rock'
  children: ReactNode
}

/** 每一筆都算成同樣長，刻的時候才會一起畫完 */
function evenStrokes(icon: SVGSVGElement | null) {
  for (const stroke of icon?.children ?? []) stroke.setAttribute('pathLength', '1')
}

/** 標題前的圖示在進頁時一筆刻出來，只播一次；減少動態時直接出現。 */
export function AuthHeading({ id, title, icon: Icon, gesture, children }: AuthHeadingProps) {
  return (
    <div className="flex flex-col gap-3">
      <div className="flex items-start gap-3">
        <Icon ref={evenStrokes} aria-hidden="true" strokeWidth={1.5} data-gesture={gesture} className="auth-icon mt-0.5 size-8 shrink-0" />
        <h1 id={id} className="type-h1 min-w-0">{title}</h1>
      </div>
      <p className="type-body text-pretty">{children}</p>
    </div>
  )
}

/** 面板的動作列：主要按鈕與次要連結並排，放不下時換行；西文按鈕太長時文字在按鈕內折行。 */
export function AuthActions({ children }: { children: ReactNode }) {
  return <div className="flex flex-wrap items-center gap-x-4.5 gap-y-2.5 *:max-w-full *:whitespace-normal">{children}</div>
}

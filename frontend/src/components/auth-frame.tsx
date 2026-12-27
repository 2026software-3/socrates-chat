import type { ComponentProps, ReactNode } from 'react'
import agora from '@/assets/entry/agora.webp'
import { LangSwitcher } from '@/components/lang-switcher'
import { useT } from '@/i18n'

/** 登入後還不能進系統時的外框：和入口靜態版同一張版畫，面板放在左上的天空。 */
export function AuthFrame({ children }: { children: ReactNode }) {
  const t = useT()
  return (
    <div className="flex min-h-svh flex-col bg-paper text-ink">
      <header className="flex h-14 shrink-0 items-center justify-between gap-4 border-b-2 border-ink px-6 md:px-10">
        <span className="type-h3 whitespace-nowrap">{t('entry.brand')}</span>
        <LangSwitcher />
      </header>
      <main className="relative flex flex-1 flex-col items-center px-7 py-7 md:items-start md:p-10">
        <img src={agora} alt="" className="absolute inset-0 size-full object-cover object-bottom" />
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

export function AuthHeading({ id, title, children }: { id: string; title: string; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-3">
      <h1 id={id} className="type-h1">{title}</h1>
      <p className="type-body text-pretty">{children}</p>
    </div>
  )
}

/** 面板的動作列：主要按鈕與次要連結並排，放不下時換行；西文按鈕太長時文字在按鈕內折行。 */
export function AuthActions({ children }: { children: ReactNode }) {
  return <div className="flex flex-wrap items-center gap-x-4.5 gap-y-2.5 *:max-w-full *:whitespace-normal">{children}</div>
}

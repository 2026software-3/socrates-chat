import type { ReactNode } from 'react'
import { LangSwitcher } from '@/components/lang-switcher'
import { useT } from '@/i18n'

export function AuthFrame({ children, footer }: { children: ReactNode; footer?: ReactNode }) {
  const t = useT()
  return (
    <div className="flex min-h-svh flex-col">
      <header className="flex h-[52px] items-center justify-between border-b px-6">
        <span className="text-lg font-medium">{t('app.brand')}</span>
        <LangSwitcher />
      </header>
      <main className="flex flex-1 items-center justify-center px-4 py-10">{children}</main>
      {footer ? <footer className="text-muted-foreground border-t px-6 py-4 text-center text-xs">{footer}</footer> : null}
    </div>
  )
}

export function AuthCard({ children, ...props }: { children: ReactNode } & React.ComponentProps<'section'>) {
  return (
    <section className="bg-background flex w-full max-w-[400px] flex-col gap-6 rounded-xl border p-8" {...props}>
      {children}
    </section>
  )
}

export function AuthHeading({ id, title, description }: { id?: string; title: string; description?: ReactNode }) {
  return (
    <div className="flex flex-col gap-1">
      <h1 id={id} className="text-2xl font-medium">
        {title}
      </h1>
      {description ? <p className="text-muted-foreground text-sm">{description}</p> : null}
    </div>
  )
}

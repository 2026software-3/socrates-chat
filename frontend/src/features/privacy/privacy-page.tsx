import { ArrowLeft } from 'lucide-react'
import { useLayoutEffect } from 'react'
import { Link, useLocation, useNavigationType } from 'react-router'
import { PublicHeader } from '@/components/auth-frame'
import { Button } from '@/components/vedute/button'
import { useT, type MessageKey } from '@/i18n'

type Section = { title: MessageKey; items: readonly { term?: MessageKey; text: MessageKey }[] }

const SECTIONS: readonly Section[] = [
  {
    title: 'privacyPage.teacher',
    items: [
      { text: 'privacyPage.teacher.ended' },
      { text: 'privacyPage.teacher.identity' },
      { text: 'privacyPage.teacher.hidden' },
    ],
  },
  {
    title: 'privacyPage.admin',
    items: [{ text: 'privacyPage.admin.masked' }, { text: 'privacyPage.admin.database' }],
  },
  {
    title: 'privacyPage.ai',
    items: [
      { term: 'privacyPage.ai.classroom.term', text: 'privacyPage.ai.classroom' },
      { term: 'privacyPage.ai.practice.term', text: 'privacyPage.ai.practice' },
      { term: 'privacyPage.ai.books.term', text: 'privacyPage.ai.books' },
      { term: 'privacyPage.ai.summary.term', text: 'privacyPage.ai.summary' },
      { term: 'privacyPage.ai.masking.term', text: 'privacyPage.ai.masking' },
      { term: 'privacyPage.ai.policy.term', text: 'privacyPage.ai.policy' },
    ],
  },
  {
    title: 'privacyPage.voice',
    items: [
      { term: 'privacyPage.voice.browser.term', text: 'privacyPage.voice.browser' },
      { term: 'privacyPage.voice.live.term', text: 'privacyPage.voice.live' },
      { term: 'privacyPage.voice.kept.term', text: 'privacyPage.voice.kept' },
    ],
  },
  {
    title: 'privacyPage.keep',
    items: [
      { text: 'privacyPage.keep.until' },
      { text: 'privacyPage.keep.delete' },
      { text: 'privacyPage.keep.account' },
    ],
  },
]

/** 從頁尾進來的人回到原本那一頁；直接開網址的人回首頁（未登入時就是入口）。 */
function useOrigin(): string {
  const state: unknown = useLocation().state
  if (typeof state !== 'object' || state === null || !('from' in state)) return '/'
  return typeof state.from === 'string' ? state.from : '/'
}

/** 任何人都能看，不在 Shell 裡：不等登入狀態，也不呼叫需要登入的 API。內容依 decisions.md S-02.7。 */
export function PrivacyPage() {
  const t = useT()
  const origin = useOrigin()
  const arrivedByLink = useNavigationType() === 'PUSH'
  // 頁尾連結在頁面最底下，換頁後要回到頂端；重新整理與上一頁、下一頁交給瀏覽器還原位置
  useLayoutEffect(() => { if (arrivedByLink) window.scrollTo(0, 0) }, [arrivedByLink])
  return (
    <div className="flex min-h-svh flex-col bg-paper text-ink">
      <PublicHeader />
      <main className="mx-auto flex w-full max-w-4xl flex-col px-6 pt-4 pb-16 md:px-10 md:pt-8">
        <Button variant="link" asChild className="self-start px-0!">
          <Link to={origin}>
            <ArrowLeft aria-hidden="true" />
            {t('common.back')}
          </Link>
        </Button>
        <h1 className="type-h1 mt-2 mb-6">{t('shell.colophon.privacy')}</h1>
        {SECTIONS.map(({ title, items }) => (
          <section key={title} aria-labelledby={title} className="grid gap-x-10 gap-y-3 border-t border-ink py-6 md:grid-cols-3">
            <h2 id={title} className="type-h2">{t(title)}</h2>
            <ul className="flex flex-col gap-4 md:col-span-2">
              {items.map(({ term, text }) => (
                <li key={text} className="flex flex-col gap-1">
                  {term ? <strong className="type-control">{t(term)}</strong> : null}
                  <span className="type-body text-pretty">{t(text)}</span>
                </li>
              ))}
            </ul>
          </section>
        ))}
      </main>
    </div>
  )
}

import { useState } from 'react'
import { ConfirmDialog } from '@/components/vedute/confirm-dialog'
import { useT } from '@/i18n'

// Only the credential forms accept these IDs. Model selectors keep the AI list.
export const searchServices = [
  { id: 'google_books', name: 'Google Books', description: 'keys.search.google', guide: 'https://developers.google.com/books/docs/v1/using#APIKey' },
  { id: 'brave_search', name: 'Brave Search', description: 'keys.search.brave', guide: 'https://api-dashboard.search.brave.com/documentation/guides/authentication' },
] as const

export function searchService(provider: string) {
  return searchServices.find((service) => service.id === provider)
}

export function useKeyTest<K extends { provider: string; mask: string }>(test: (key: K) => Promise<void>) {
  const [pending, setPending] = useState<K>()
  const t = useT()
  function requestTest(key: K) {
    if (searchService(key.provider)) setPending(key)
    else void test(key)
  }

  const confirmation = pending ? (
    <ConfirmDialog
      open
      onOpenChange={(open) => { if (!open) setPending(undefined) }}
      title={t('keys.test.label', { provider: searchService(pending.provider)?.name ?? pending.provider, mask: pending.mask })}
      description={t('keys.search.test')}
      confirmLabel={t('keys.test')}
      onConfirm={() => {
        setPending(undefined)
        void test(pending)
      }}
    />
  ) : null
  return { requestTest, confirmation }
}

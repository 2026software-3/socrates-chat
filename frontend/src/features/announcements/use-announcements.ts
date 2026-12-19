import { useState } from 'react'
import { useI18n } from '@/i18n'
import { api } from '@/lib/api'
import { usePolling } from '@/lib/use-polling'

export type PublicAnnouncement = { id: string; kind: 'general' | 'downtime'; text: string }
export type PublicAnnouncements = { maintenance: boolean; announcements: PublicAnnouncement[] }

const REFRESH_MS = 60_000

export function useAnnouncements(): PublicAnnouncements | undefined {
  const { lang } = useI18n()
  const [data, setData] = useState<PublicAnnouncements>()

  usePolling(async (signal) => {
    const announcements = await api.get<PublicAnnouncements>(`/api/announcements?lang=${encodeURIComponent(lang)}`, signal)
    if (!signal.aborted) setData(announcements)
  }, REFRESH_MS, {
    key: lang,
    immediate: true,
    onError: () => setData(undefined),
  })

  return data
}

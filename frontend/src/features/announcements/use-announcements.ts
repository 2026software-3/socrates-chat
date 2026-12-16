import { useEffect, useState } from 'react'
import { useI18n } from '@/i18n'
import { api } from '@/lib/api'

export type PublicAnnouncement = { id: string; kind: 'general' | 'downtime'; text: string }
export type PublicAnnouncements = { maintenance: boolean; announcements: PublicAnnouncement[] }

const REFRESH_MS = 60_000

export function useAnnouncements(): PublicAnnouncements | undefined {
  const { lang } = useI18n()
  const [data, setData] = useState<PublicAnnouncements>()

  useEffect(() => {
    let cancelled = false
    const ctrl = new AbortController()
    const load = () => {
      api
        .get<PublicAnnouncements>(`/api/announcements?lang=${encodeURIComponent(lang)}`, ctrl.signal)
        .then((d) => {
          if (!cancelled) setData(d)
        })
        .catch(() => {
          if (!cancelled) setData(undefined)
        })
    }
    load()
    const timer = setInterval(load, REFRESH_MS)
    return () => {
      cancelled = true
      ctrl.abort()
      clearInterval(timer)
    }
  }, [lang])

  return data
}

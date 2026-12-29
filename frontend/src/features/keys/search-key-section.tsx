import { ExternalLink } from 'lucide-react'
import { useState, type FormEvent, type ReactNode } from 'react'
import { Button } from '@/components/vedute/button'
import { Field } from '@/components/vedute/field'
import { InfoHint } from '@/components/vedute/info-hint'
import { errorText, useT } from '@/i18n'
import { api } from '@/lib/api'
import { searchServices } from './search-services'

type Service = (typeof searchServices)[number]
type Scope = { system?: boolean; reload: () => void }

function SearchKeyForm({ service, system, reload }: Scope & { service: Service }) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const [secret, setSecret] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>()
  const [saved, setSaved] = useState(false)

  function close() {
    setOpen(false)
    setSecret('')
    setError(undefined)
  }

  async function add(event: FormEvent) {
    event.preventDefault()
    if (busy || !secret.trim()) return
    setBusy(true)
    setError(undefined)
    try {
      await api.post(system ? '/api/admin/system-ai/keys' : '/api/teacher/keys', {
        provider: service.id, key: secret.trim(),
      })
      close()
      setSaved(true)
      reload()
    } catch (err) {
      setError(err)
    } finally {
      setBusy(false)
    }
  }

  if (!open) return (
    <div className="flex flex-wrap items-center gap-2">
      <Button variant="quiet" onClick={() => { setSaved(false); setOpen(true) }}>
        {t('keys.search.add', { provider: service.name })}
      </Button>
      <span role="status" className="type-note">{saved ? t('keys.add.done', { provider: service.name }) : null}</span>
    </div>
  )
  return (
    <form onSubmit={add} className="space-y-3" aria-label={t('keys.search.add', { provider: service.name })}>
      <Field label={service.name + ' ' + t('keys.add.key')} type="password" autoComplete="off"
        spellCheck={false} maxLength={512} value={secret} disabled={busy}
        onChange={(e) => setSecret(e.target.value)} error={error ? errorText(t, error) : undefined} />
      <div className="flex flex-wrap gap-2">
        <Button type="submit" disabled={busy || !secret.trim()}>{t(busy ? 'keys.add.submitting' : 'keys.add.submit')}</Button>
        <Button variant="ghost" disabled={busy} onClick={close}>{t('common.cancel')}</Button>
      </div>
    </form>
  )
}

export function SearchKeySection<K extends { provider: string }>({ items, renderKey, system, reload }: Scope & {
  items: K[]
  renderKey: (key: K) => ReactNode
}) {
  const t = useT()
  return (
    <section aria-labelledby="search-keys-title" className="space-y-4 border-t pt-6">
      <div className="flex items-center gap-2">
        <h2 id="search-keys-title" className="type-h2">{t('keys.search.title')}</h2>
        <InfoHint label={t('common.hint.about', { topic: t('keys.search.title') })}>{t(system ? 'keys.search.system' : 'keys.search.teacher')}</InfoHint>
      </div>
      {searchServices.map((service) => {
        const keys = items.filter((key) => key.provider === service.id)
        return (
          <section key={service.id} aria-labelledby={service.id} className="space-y-3 rounded-md border p-4">
            <div className="flex flex-wrap items-center gap-2">
              <h3 id={service.id} className="type-h3">{service.name}</h3>
              {!keys.length && <span className="type-note text-ink-soft">{t('keys.search.empty')}</span>}
            </div>
            <p className="type-body">{t(service.description)}</p>
            <Button variant="link" asChild>
              <a href={service.guide} target="_blank" rel="noopener noreferrer" aria-label={t('keys.search.guideLabel', { provider: service.name })}>
                {t('keys.search.guide')} <ExternalLink aria-hidden />
              </a>
            </Button>
            {keys.length > 0 && <ul className="divide-y" aria-label={service.name}>{keys.map(renderKey)}</ul>}
            <SearchKeyForm service={service} system={system} reload={reload} />
          </section>
        )
      })}
    </section>
  )
}

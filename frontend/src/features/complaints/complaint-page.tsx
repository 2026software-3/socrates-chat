import { useState, type FormEvent } from 'react'
import { useSearchParams } from 'react-router'
import { Page } from '@/components/page'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import { LengthNote } from '@/components/vedute/length-note'
import { errorText, useT } from '@/i18n'
import { api } from '@/lib/api'
import { charCount, LIMITS, overLimit } from '@/lib/limits'

export const CATEGORIES = ['connection', 'voice', 'content', 'other'] as const
export type Category = (typeof CATEGORIES)[number]

export function ComplaintPage() {
  const t = useT()
  const [params] = useSearchParams()
  const conversationId = params.get('conversation') || undefined
  const [category, setCategory] = useState<Category>('other')
  const [description, setDescription] = useState('')
  const [busy, setBusy] = useState(false)
  const [sent, setSent] = useState(false)
  const [error, setError] = useState<string>()

  const tooLong = overLimit(description, LIMITS.complaint)

  async function submit(event: FormEvent) {
    event.preventDefault()
    if (busy || tooLong) return
    const text = description.trim()
    setSent(false)
    if (!text) {
      setError(t('error.invalid_description'))
      return
    }
    setBusy(true)
    setError(undefined)
    try {
      await api.post('/api/complaints', {
        category,
        description: text,
        ...(conversationId ? { conversation_id: conversationId } : {}),
      })
      setSent(true)
      setDescription('')
    } catch (err) {
      setError(errorText(t, err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Page title={t('complaints.title')}>
      <form onSubmit={(event) => void submit(event)} className="max-w-2xl space-y-5">
        <p className="text-muted-foreground text-sm">{t('complaints.notice')}</p>
        <fieldset className="space-y-2">
          <legend className="text-sm font-medium">{t('complaints.category')}</legend>
          <div className="flex flex-wrap gap-x-5 gap-y-2">
            {CATEGORIES.map((c) => (
              <label key={c} className="flex items-center gap-2 text-sm">
                <input type="radio" name="category" value={c} checked={category === c} onChange={() => setCategory(c)} />
                {t(`complaints.category.${c}`)}
              </label>
            ))}
          </div>
        </fieldset>
        <div className="space-y-2">
          <Label htmlFor="complaint-description">{t('complaints.description')}</Label>
          <Textarea
            id="complaint-description"
            value={description}
            aria-invalid={tooLong || undefined}
            rows={6}
            onChange={(e) => setDescription(e.target.value)}
          />
          {tooLong ? <LengthNote value={description} limit={LIMITS.complaint} /> : (
            <p className="text-muted-foreground text-right text-xs">
              {t('complaints.counter', { count: charCount(description), max: LIMITS.complaint })}
            </p>
          )}
        </div>
        {conversationId ? <p className="text-muted-foreground text-sm">{t('complaints.attached')}</p> : null}
        {error ? (
          <Alert variant="destructive">
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        ) : null}
        {sent ? <p role="status">{t('complaints.sent')}</p> : null}
        <Button type="submit" disabled={busy}>
          {busy ? t('complaints.submitting') : t('complaints.submit')}
        </Button>
      </form>
    </Page>
  )
}

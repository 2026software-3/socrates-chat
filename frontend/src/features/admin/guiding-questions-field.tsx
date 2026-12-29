import { ArrowDown, ArrowUp, Plus, Trash } from 'lucide-react'
import { Button } from '@/components/vedute/button'
import { FormSection } from '@/components/vedute/form-section'
import { InfoHint } from '@/components/vedute/info-hint'
import { Textarea } from '@/components/vedute/textarea'
import { useT } from '@/i18n'
import { LIMITS } from '@/lib/limits'

export const MAX_GUIDING_QUESTIONS = 5

export function GuidingQuestionsField({
  idPrefix,
  numeral,
  value,
  onChange,
}: {
  idPrefix: string
  numeral: number
  value: string[]
  onChange: (value: string[]) => void
}) {
  const t = useT()
  const full = value.length >= MAX_GUIDING_QUESTIONS
  const legend = t('admin.topics.guiding.legend')

  function move(i: number, delta: number) {
    const current = value[i]
    const neighbor = value[i + delta]
    if (current === undefined || neighbor === undefined) return
    const next = [...value]
    next[i] = neighbor
    next[i + delta] = current
    onChange(next)
  }

  return (
    <FormSection
      numeral={numeral}
      title={legend}
      hint={<InfoHint label={t('common.hint.about', { topic: legend })}>{t('admin.topics.guiding.hint')}</InfoHint>}
      aside={`${value.length} / ${MAX_GUIDING_QUESTIONS}`}
    >
      {value.map((q, i) => (
        <div key={i} className="flex flex-wrap items-end justify-end gap-x-1 md:flex-nowrap md:items-start">
          <div className="w-full min-w-0 md:flex-1">
            <Textarea
              id={`${idPrefix}-gq-${i}`}
              label={t('admin.topics.guiding.item', { n: i + 1 })}
              autoGrow
              limit={LIMITS.guidingQuestion}
              value={q}
              onChange={(e) => onChange(value.map((x, j) => (j === i ? e.target.value : x)))}
            />
          </div>
          <div className="flex md:mt-6">
            <Button variant="icon" disabled={i === 0} aria-label={t('admin.topics.guiding.up', { n: i + 1 })} onClick={() => move(i, -1)}>
              <ArrowUp aria-hidden />
            </Button>
            <Button variant="icon" disabled={i === value.length - 1} aria-label={t('admin.topics.guiding.down', { n: i + 1 })} onClick={() => move(i, 1)}>
              <ArrowDown aria-hidden />
            </Button>
            <Button variant="icon" aria-label={t('admin.topics.guiding.remove', { n: i + 1 })} onClick={() => onChange(value.filter((_, j) => j !== i))}>
              <Trash aria-hidden />
            </Button>
          </div>
        </div>
      ))}
      {full ? (
        <p className="type-note text-center text-ink-soft">{t('admin.topics.guiding.full')}</p>
      ) : (
        <Button variant="quiet" className="w-full border-dashed" onClick={() => onChange([...value, ''])}>
          <Plus aria-hidden />
          {t('admin.topics.guiding.add')}
        </Button>
      )}
    </FormSection>
  )
}

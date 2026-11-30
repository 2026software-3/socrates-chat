import { useState, type ComponentType } from 'react'
import { ArrowDown, ArrowUp, X } from 'lucide-react'
import { Button } from '@/components/vedute/button'
import { Select } from '@/components/vedute/select'
import { useT } from '@/i18n'
import type { Topic } from '@/lib/types'

/** 一個活動最多可含的題目數（S-04.7）；後端同樣限制，超過回 `invalid_topic`。 */
const MAX_ACTIVITY_TOPICS = 5

function IconButton({
  label,
  disabled,
  icon: Icon,
  onClick,
}: {
  label: string
  disabled: boolean
  icon: ComponentType<{ 'aria-hidden'?: boolean }>
  onClick: () => void
}) {
  return (
    <Button type="button" variant="icon" disabled={disabled} aria-label={label} onClick={onClick}>
      <Icon aria-hidden />
    </Button>
  )
}

/**
 * 活動的題目清單：依序列出已選題目，可上下移動與移除，並從題庫加入（最多 5 個）。
 * `lockedCount` 為已有對話而鎖定的題目數：它們固定排在最前面，不能移除、更換或移動，其後的新題目仍可自由調整。
 */
export function TopicListField({
  idPrefix,
  topicIds,
  topicById,
  lockedCount,
  invalid,
  failed,
  onChange,
}: {
  idPrefix: string
  topicIds: string[]
  /** 可加入的題目（啟用中的題庫題目），依題庫順序。 */
  topicById: ReadonlyMap<string, Topic>
  lockedCount: number
  /** 送出時清單是空的。 */
  invalid: boolean
  /** 題庫載入失敗。 */
  failed: boolean
  onChange: (topicIds: string[]) => void
}) {
  const t = useT()
  const [pick, setPick] = useState('')
  const full = topicIds.length >= MAX_ACTIVITY_TOPICS
  const addable = [...topicById.values()].filter((tp) => !topicIds.includes(tp.id))
  const hintId = `${idPrefix}-topic-hint`

  function move(from: number, to: number) {
    const next = [...topicIds]
    ;[next[from], next[to]] = [next[to]!, next[from]!]
    onChange(next)
  }

  function add() {
    if (!pick) return
    onChange([...topicIds, pick])
    setPick('')
  }

  return (
    <fieldset className="space-y-2" aria-describedby={hintId}>
      <legend className="type-note text-ink">{t('teacher.activities.topicLabel')}</legend>
      <p id={hintId} className="type-note text-ink-soft">
        {lockedCount > 0
          ? t('teacher.activities.topicLockedHint')
          : t('teacher.activities.topicHint', { max: MAX_ACTIVITY_TOPICS })}
      </p>
      {topicIds.length > 0 ? (
        <ol className="list-decimal space-y-1.5 pl-5">
          {topicIds.map((id, index) => {
            const title = topicById.get(id)?.title ?? t('teacher.activities.topicUnavailable')
            const locked = index < lockedCount
            return (
              <li key={id} className="flex items-center gap-1 pl-1">
                <span className="type-note min-w-0 flex-1 wrap-anywhere">{title}</span>
                {/* 已鎖定的題目固定在最前面：第一個新題目不能往上越過它們 */}
                <IconButton
                  icon={ArrowUp}
                  label={t('teacher.activities.topicMoveUp', { title })}
                  disabled={locked || index <= lockedCount}
                  onClick={() => move(index, index - 1)}
                />
                <IconButton
                  icon={ArrowDown}
                  label={t('teacher.activities.topicMoveDown', { title })}
                  disabled={locked || index === topicIds.length - 1}
                  onClick={() => move(index, index + 1)}
                />
                <IconButton
                  icon={X}
                  label={t('teacher.activities.topicRemove', { title })}
                  disabled={locked}
                  onClick={() => onChange(topicIds.filter((x) => x !== id))}
                />
              </li>
            )
          })}
        </ol>
      ) : (
        <p className="type-note text-ink-soft">{t('teacher.activities.topicEmpty')}</p>
      )}
      {full ? <p className="type-note text-ink-soft">{t('teacher.activities.topicLimit', { max: MAX_ACTIVITY_TOPICS })}</p> : null}
      <div className="flex flex-wrap items-start gap-2">
        <div className="min-w-0 flex-1 basis-48" aria-live="polite">
          <Select
            id={`${idPrefix}-topic-add`}
            label={t('teacher.activities.topicAddLabel')}
            placeholder={t('teacher.activities.topicPlaceholder')}
            value={pick}
            disabled={full}
            error={invalid ? t('teacher.activities.topicRequired') : undefined}
            options={addable.map((topic) => ({ value: topic.id, label: topic.title }))}
            onValueChange={setPick}
          />
        </div>
        <Button type="button" variant="quiet" className="mt-5" disabled={full || !pick} onClick={add}>
          {t('teacher.activities.topicAddButton')}
        </Button>
      </div>
      {failed ? <p className="type-note text-ink-soft">{t('teacher.activities.topicsFailed')}</p> : null}
    </fieldset>
  )
}

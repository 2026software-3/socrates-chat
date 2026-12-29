import { ComposerPrimitive, MessagePrimitive, useAuiState, type TextMessagePartComponent } from '@assistant-ui/react'
import { Pencil } from 'lucide-react'
import { useContext, useEffect, useId, useRef, useState, type KeyboardEvent } from 'react'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { ConfirmDialog } from '@/components/vedute/confirm-dialog'
import { DialogueBubble, DialogueInput } from '@/components/vedute/dialogue'
import { LengthNote } from '@/components/vedute/length-note'
import { MessageEditContext, type MessageEdit } from '@/features/chat/message-edit-context'
import { errorText, useT } from '@/i18n'
import { isApiError } from '@/lib/api'
import { LIMITS, overLimit } from '@/lib/limits'

const PlainText: TextMessagePartComponent = ({ text }) => <p className="break-words whitespace-pre-wrap">{text}</p>

/** 學生訊息；可編輯時旁邊有「編輯」，點了在原處改寫（S-02.5 回退＝編輯）。 */
export function StudentMessage({ locked }: { locked: boolean }) {
  const t = useT()
  const edit = useContext(MessageEditContext)
  const id = useAuiState((s) => s.message.id)
  const editable = Boolean(edit?.enabled) && edit?.serverIdOf(id) !== undefined
  const editing = editable && edit?.editingId === id
  const trigger = useRef<HTMLButtonElement>(null)
  const restoreFocus = useRef(false)

  useEffect(() => {
    if (!editing && restoreFocus.current) {
      restoreFocus.current = false
      trigger.current?.focus()
    }
  }, [editing])

  if (editing && edit) {
    return (
      <MessagePrimitive.Root data-role="student" className="flex flex-col">
        <EditForm edit={edit} id={id} locked={locked} onCancel={() => {
          restoreFocus.current = true
          edit.setEditingId(null)
        }} />
      </MessagePrimitive.Root>
    )
  }

  return (
    <MessagePrimitive.Root data-role="student" className="flex items-center justify-end gap-1">
      {editable && edit ? (
        <Button ref={trigger} variant="icon" className="vedute-dialogue-edit mt-6" aria-label={t('chat.edit.button')}
          disabled={locked || (edit.editingId !== null && edit.editingId !== id)}
          onClick={() => edit.setEditingId(id)}>
          <Pencil aria-hidden />
        </Button>
      ) : null}
      <DialogueBubble speaker="student" label={t('chat.thread.you')}>
        <MessagePrimitive.Parts components={{ Text: PlainText }} />
      </DialogueBubble>
    </MessagePrimitive.Root>
  )
}

function EditForm({ edit, id, locked, onCancel }: {
  edit: MessageEdit; id: string; locked: boolean; onCancel: () => void
}) {
  const t = useT()
  const original = useAuiState((s) => s.message.content.map((p) => (p.type === 'text' ? p.text : '')).join(''))
  const [draft, setDraft] = useState(original)
  const [confirming, setConfirming] = useState(false)
  const [pending, setPending] = useState(false)
  const [error, setError] = useState<unknown>()
  const input = useRef<HTMLTextAreaElement>(null)
  const hintId = useId()
  const blank = draft.trim() === ''
  const tooLong = overLimit(draft, LIMITS.message)

  useEffect(() => {
    const el = input.current
    if (!el) return
    el.focus()
    el.setSelectionRange(el.value.length, el.value.length)
  }, [])

  async function send() {
    setPending(true)
    const failure = await edit.submit(id, draft)
    setPending(false)
    if (failure !== undefined) {
      setConfirming(false)
      setError(failure)
      input.current?.focus()
    }
  }

  function requestSend() {
    if (blank || tooLong || pending || locked) return
    setError(undefined)
    if (edit.needsConfirm(id)) setConfirming(true)
    else void send()
  }

  function onKeyDown(event: KeyboardEvent<HTMLTextAreaElement>) {
    if (event.nativeEvent.isComposing) return
    if (event.key === 'Escape' && !pending) {
      event.preventDefault()
      onCancel()
    } else if (event.key === 'Enter' && !event.shiftKey) {
      event.preventDefault()
      requestSend()
    }
  }

  const changed = isApiError(error) && error.code === 'conversation_changed'

  return (
    <DialogueBubble speaker="student" label={t('chat.thread.you')}>
      <form className="flex w-screen max-w-full flex-col gap-2 text-start" onSubmit={(event) => {
        event.preventDefault()
        requestSend()
      }}>
        <DialogueInput>
          {/* 和對話輸入列同一個會隨內容長高的輸入框；值與 Enter 由這裡自己管，不經過 assistant-ui 的編輯 composer */}
          <ComposerPrimitive.Input ref={input} aria-label={t('chat.edit.inputLabel')} aria-describedby={hintId}
            value={draft} onChange={(event) => setDraft(event.target.value)} onKeyDown={onKeyDown}
            submitMode="none" cancelOnEscape={false} addAttachmentOnPaste={false}
            aria-invalid={tooLong || undefined} rows={1} readOnly={pending} />
        </DialogueInput>
        <LengthNote value={draft} limit={LIMITS.message} />
        <p id={hintId} className="type-note text-ink-soft">{t('chat.edit.hint')}</p>
        {error !== undefined ? (
          <Alert kind="error" aria-live="assertive">
            <p>{errorText(t, error)}</p>
            {changed ? (
              <Button variant="link" onClick={() => window.location.reload()}>{t('chat.edit.reload')}</Button>
            ) : null}
          </Alert>
        ) : null}
        <div className="flex flex-wrap justify-end gap-2">
          <Button variant="quiet" aria-label={t('chat.edit.cancel')} disabled={pending} onClick={onCancel}>
            {t('common.cancel')}
          </Button>
          <Button type="submit" variant="primary" disabled={blank || tooLong || pending || locked}>
            {pending ? t('chat.edit.submitting') : t('chat.edit.submit')}
          </Button>
        </div>
      </form>
      <ConfirmDialog
        open={confirming}
        onOpenChange={setConfirming}
        title={t('chat.edit.confirmTitle')}
        description={t('chat.edit.confirmBody')}
        confirmLabel={t('chat.edit.confirm')}
        destructive
        pending={pending}
        onConfirm={() => void send()}
      />
    </DialogueBubble>
  )
}

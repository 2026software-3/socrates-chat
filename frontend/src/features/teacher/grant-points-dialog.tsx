import { useRef, useState } from 'react'
import { Alert } from '@/components/vedute/alert'
import { ConfirmDialog, ConfirmFact } from '@/components/vedute/confirm-dialog'
import { Field } from '@/components/vedute/field'
import { useToast } from '@/components/vedute/toast-context'
import { errorText, useT } from '@/i18n'
import { api } from '@/lib/api'
import type { StudentRow } from '@/lib/types'

/** 每次開啟代表一筆發放；失敗後沿用同一 request_id 與確認過的內容重試。 */
export function GrantPointsDialog({ student, onClose }: {
  student: StudentRow
  onClose: () => void
}) {
  const t = useT()
  const toast = useToast()
  const [points, setPoints] = useState('')
  const [reason, setReason] = useState('')
  const [reviewing, setReviewing] = useState(false)
  const [pending, setPending] = useState(false)
  const [error, setError] = useState<string>()
  const [requestId] = useState(() => crypto.randomUUID())
  const busy = useRef(false)

  async function confirm() {
    if (busy.current || !student.id) return
    if (!reviewing) {
      const amount = Number(points)
      if (!/^[0-9]+$/.test(points) || !Number.isSafeInteger(amount) || amount <= 0 || amount > 2147483647
        || !reason.trim() || [...reason.trim()].length > 500 || reason.includes('\0')) {
        setError(t('teacher.points.invalid'))
        return
      }
      setError(undefined)
      setReviewing(true)
      return
    }
    busy.current = true
    setPending(true)
    setError(undefined)
    try {
      await api.post(`/api/admin/students/${encodeURIComponent(student.id)}/points`, {
        request_id: requestId, points: Number(points), reason: reason.trim(),
      })
      toast.success(t('teacher.points.success'))
      onClose()
    } catch (err) {
      setError(errorText(t, err))
    } finally {
      busy.current = false
      setPending(false)
    }
  }

  return (
    <ConfirmDialog
      open
      onOpenChange={(open) => { if (!open && !busy.current) onClose() }}
      title={t('teacher.points.title')}
      description={t(reviewing ? 'teacher.points.review' : 'teacher.points.description')}
      confirmLabel={t(pending ? 'teacher.working' : reviewing ? 'teacher.points.confirm' : 'teacher.points.next')}
      pending={pending}
      onConfirm={() => void confirm()}
    >
      <ConfirmFact label={t('teacher.points.student')}>
        {student.display_name ? `${student.display_name} · ` : ''}{student.student_number}
      </ConfirmFact>
      {reviewing ? (
        <>
          <ConfirmFact label={t('teacher.points.amountFact')}>{points}</ConfirmFact>
          <div className="wrap-anywhere"><ConfirmFact label={t('teacher.points.reasonFact')}>{reason.trim()}</ConfirmFact></div>
        </>
      ) : (
        <>
          <Field id="grant-points-amount" label={t('teacher.points.amount')} inputMode="numeric" value={points} onChange={(e) => setPoints(e.target.value)} autoComplete="off" />
          <Field id="grant-points-reason" label={t('teacher.points.reason')} maxLength={500} value={reason} onChange={(e) => setReason(e.target.value)} />
        </>
      )}
      {error ? <Alert kind="error">{error}</Alert> : null}
    </ConfirmDialog>
  )
}

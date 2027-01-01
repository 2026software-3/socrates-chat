import { useRef, useState, type FormEvent } from 'react'
import { errorText, useT } from '@/i18n'
import { api } from '@/lib/api'
import { LIMITS } from '@/lib/limits'
import type { RosterImportResult } from '@/lib/types'

export type RosterImportOptions = {
  classroomId: string
  readOnly: boolean
  onImported: () => void
  onPendingChange: (pending: boolean) => void
  /** 出現只顯示這一次的臨時密碼時呼叫。 */
  onCredentials: () => void
}

/** 檔案不是 UTF-8（例如 Excel 存的 Big5）時，讀不懂的字會變成這個字元。 */
const GARBLED = '\uFFFD'

type Draft = {
  text: string
  fileName?: string
  reading?: boolean
  fileError?: 'teacher.roster.fileFailed' | 'teacher.roster.notUtf8'
}

export function useRosterImport({ classroomId, readOnly, onImported, onPendingChange, onCredentials }: RosterImportOptions) {
  const t = useT()
  const [draft, setDraft] = useState<Draft>({ text: '' })
  const [pending, setPending] = useState(false)
  const [error, setError] = useState<string>()
  const [result, setResult] = useState<RosterImportResult>()
  // 臨時密碼只回傳一次：同一視窗內連續匯入時逐批累積，不隨下一次匯入清掉
  const [credentials, setCredentials] = useState<NonNullable<RosterImportResult['credentials']>>([])
  const busy = useRef(false)

  function edit(text: string) {
    setDraft({ text })
  }

  async function readFile(file: File) {
    if (readOnly) return
    // 每次編輯或選檔都會建立新草稿。慢一步的讀檔結果與錯誤只屬於原草稿。
    const reading = { text: draft.text, fileName: file.name, reading: true }
    setDraft(reading)
    setError(undefined)
    try {
      const text = await file.text()
      const loaded: Draft = text.includes(GARBLED)
        ? { text: reading.text, fileError: 'teacher.roster.notUtf8' }
        : { text, fileName: file.name }
      setDraft((current) => current === reading ? loaded : current)
    } catch {
      setDraft((current) => current === reading ? { text: reading.text, fileError: 'teacher.roster.fileFailed' } : current)
    }
  }

  async function submit(e: FormEvent) {
    e.preventDefault()
    if (busy.current || readOnly || draft.reading) return
    if (!draft.text.trim()) {
      setError(t('teacher.roster.textRequired'))
      return
    }
    if (draft.text.includes(GARBLED)) {
      setError(t('teacher.roster.notUtf8'))
      return
    }
    if (draft.text.split('\n').filter((line) => line.trim()).length > LIMITS.importStudents) {
      setError(t('error.roster_too_large'))
      return
    }
    busy.current = true
    setPending(true)
    onPendingChange(true)
    setError(undefined)
    setResult(undefined)
    try {
      const r = await api.post<RosterImportResult>(`/api/classrooms/${classroomId}/roster/import`, {
        text: draft.text,
      })
      setResult(r)
      const created = r.credentials ?? []
      if (created.length > 0) {
        setCredentials((previous) => [...previous, ...created])
        onCredentials()
      }
      // 等待匯入時可以準備下一批，只清空實際送出的那一份。
      setDraft((current) => current === draft ? { text: '' } : current)
      onImported()
    } catch (err) {
      setError(errorText(t, err))
    } finally {
      busy.current = false
      setPending(false)
      onPendingChange(false)
    }
  }

  return {
    draft,
    edit,
    readFile,
    submit,
    pending,
    error: error ?? (draft.fileError ? t(draft.fileError) : undefined),
    result,
    credentials,
  }
}

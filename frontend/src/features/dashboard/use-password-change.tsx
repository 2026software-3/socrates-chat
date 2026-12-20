import { useState } from 'react'
import { ChangePasswordDialog } from '@/features/dashboard/change-password-section'

/** onSaved：改密碼成功後另外要做的事（例如顯示 Toast）。 */
export function usePasswordChange(onSaved?: () => void) {
  const [open, setOpen] = useState(false)
  const [saved, setSaved] = useState(false)
  return {
    saved,
    start: () => {
      setSaved(false)
      setOpen(true)
    },
    dialog: <ChangePasswordDialog open={open} onOpenChange={setOpen} onSaved={() => {
      setSaved(true)
      onSaved?.()
    }} />,
  }
}

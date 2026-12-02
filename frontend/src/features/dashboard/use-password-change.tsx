import { useState } from 'react'
import { ChangePasswordDialog } from '@/features/dashboard/change-password-section'

export function usePasswordChange() {
  const [open, setOpen] = useState(false)
  const [saved, setSaved] = useState(false)
  return {
    saved,
    start: () => {
      setSaved(false)
      setOpen(true)
    },
    dialog: <ChangePasswordDialog open={open} onOpenChange={setOpen} onSaved={() => setSaved(true)} />,
  }
}

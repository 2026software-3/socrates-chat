import { useEffect, useRef, useState, type ComponentProps } from 'react'
import { Eye, EyeOff } from 'lucide-react'
import { cn } from 'cn'
import { Input } from '@/components/ui/input'
import { Button } from './button'
import { FieldLayout, type FieldLabels } from './field-layout'

type PasswordFieldProps = Omit<FieldLabels, 'hideLabel' | 'limit' | 'savedValue'> & Omit<ComponentProps<typeof Input>, 'type' | 'ref'> & {
  /** 右側圖示按鈕的名稱 */
  revealLabel: string
  concealLabel: string
}

/** 密碼欄位，右側的眼睛切換顯示與隱藏；送出時自動改回隱藏。 */
export function PasswordField({
  id, label, description, error, revealLabel, concealLabel, className, 'aria-describedby': describedBy, ...props
}: PasswordFieldProps) {
  const [shown, setShown] = useState(false)
  const inputRef = useRef<HTMLInputElement>(null)

  useEffect(() => {
    const form = inputRef.current?.form
    const hide = () => setShown(false)
    form?.addEventListener('submit', hide)
    return () => form?.removeEventListener('submit', hide)
  }, [])

  return (
    <FieldLayout id={id} label={label} description={description} error={error} describedBy={describedBy}>
      {(attributes) => (
        <div className="relative">
          <Input
            {...props}
            {...attributes}
            ref={inputRef}
            type={shown ? 'text' : 'password'}
            autoCapitalize="off"
            spellCheck={false}
            aria-invalid={attributes['aria-invalid'] ?? props['aria-invalid']}
            className={cn('vedute-input vedute-password pr-11', className)}
          />
          <span className="absolute inset-y-0 right-0 grid place-items-center">
            <Button
              variant="icon"
              aria-label={shown ? concealLabel : revealLabel}
              onMouseDown={(event) => event.preventDefault()} // 焦點留在欄位裡，手機鍵盤不會收起來
              onClick={() => setShown(!shown)}
            >
              {shown ? <EyeOff aria-hidden="true" /> : <Eye aria-hidden="true" />}
            </Button>
          </span>
        </div>
      )}
    </FieldLayout>
  )
}

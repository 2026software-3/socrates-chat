import type { ComponentProps } from 'react'
import { cn } from 'cn'
import { Textarea as ShadcnTextarea } from '@/components/ui/textarea'
import { FieldLayout, type FieldLabels } from './field-layout'

type TextareaProps = FieldLabels & ComponentProps<typeof ShadcnTextarea> & {
  /** 高度跟著內容長，短的不留白、長的不截斷。 */
  autoGrow?: boolean
}

export function Textarea({
  id, label, description, error, limit, savedValue, autoGrow, className, 'aria-describedby': describedBy, ...props
}: TextareaProps) {
  return (
    <FieldLayout id={id} label={label} description={description} error={error}
      limit={limit} savedValue={savedValue} value={props.value} describedBy={describedBy}>
      {(attributes) => (
        <ShadcnTextarea
          rows={autoGrow ? 2 : 3}
          data-auto-grow={autoGrow || undefined}
          {...props}
          {...attributes}
          aria-invalid={attributes['aria-invalid'] ?? props['aria-invalid']}
          className={cn('vedute-input', className)}
        />
      )}
    </FieldLayout>
  )
}

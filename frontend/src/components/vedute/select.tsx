import type { ComponentProps } from 'react'
import { cn } from 'cn'
import { Select as SelectPrimitive } from 'radix-ui'
import { Check, ChevronDown, ChevronUp } from 'lucide-react'
import { FieldLayout, type FieldLabels } from './field-layout'

type SelectOption = {
  value: string
  label: string
  disabled?: boolean
  /** 不能選的原因（例如「已封存」），顯示在選項右側，不只靠顏色表達。 */
  hint?: string
}

type SelectProps = FieldLabels & Omit<ComponentProps<typeof SelectPrimitive.Root>, 'children'> & {
  id?: string
  className?: string
  /** 篩選列用：文字與箭頭和底線兩端留 8px，不貼邊。 */
  inset?: boolean
  placeholder?: string
  options: readonly SelectOption[]
  'aria-describedby'?: string
}

export function Select({
  id, label, hideLabel, description, error, className, inset, placeholder, options, disabled,
  'aria-describedby': describedBy, ...props
}: SelectProps) {
  return (
    <FieldLayout id={id} label={label} hideLabel={hideLabel} description={description} error={error} describedBy={describedBy}>
      {(attributes) => (
        <SelectPrimitive.Root {...props} disabled={disabled || options.length === 0}>
          <SelectPrimitive.Trigger {...attributes} data-slot="select-trigger" data-inset={inset ? '' : undefined}
            className={cn('vedute-input vedute-select-trigger', className)}>
            <SelectPrimitive.Value data-slot="select-value" placeholder={placeholder} />
            <SelectPrimitive.Icon asChild>
              <ChevronDown className="vedute-select-chevron" aria-hidden="true" />
            </SelectPrimitive.Icon>
          </SelectPrimitive.Trigger>
          <SelectPrimitive.Portal>
            <SelectPrimitive.Content position="popper" align="start" sideOffset={6} className="vedute-select-content">
              <SelectPrimitive.ScrollUpButton className="vedute-select-scroll">
                <ChevronUp className="size-4" aria-hidden="true" />
              </SelectPrimitive.ScrollUpButton>
              <SelectPrimitive.Viewport className="vedute-select-viewport">
                {options.map((option) => (
                  <SelectPrimitive.Item key={option.value} value={option.value} disabled={option.disabled}
                    className="vedute-select-item">
                    <SelectPrimitive.ItemText>{option.label}</SelectPrimitive.ItemText>
                    {option.hint ? <span className="vedute-select-hint">{option.hint}</span> : null}
                    <SelectPrimitive.ItemIndicator className="vedute-select-check" data-vedute-check="">
                      <Check className="size-4" aria-hidden="true" />
                    </SelectPrimitive.ItemIndicator>
                  </SelectPrimitive.Item>
                ))}
              </SelectPrimitive.Viewport>
              <SelectPrimitive.ScrollDownButton className="vedute-select-scroll">
                <ChevronDown className="size-4" aria-hidden="true" />
              </SelectPrimitive.ScrollDownButton>
            </SelectPrimitive.Content>
          </SelectPrimitive.Portal>
        </SelectPrimitive.Root>
      )}
    </FieldLayout>
  )
}

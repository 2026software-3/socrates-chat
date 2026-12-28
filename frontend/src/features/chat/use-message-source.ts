import { useMemo, useRef } from 'react'
import type { MessageSource } from '@/lib/types'

export function useMessageSource() {
  const ref = useRef<MessageSource>('text')
  return useMemo(
    () => ({
      set: (s: MessageSource) => {
        ref.current = s
      },
      take: (): MessageSource => {
        const s = ref.current
        ref.current = 'text'
        return s
      },
    }),
    [],
  )
}

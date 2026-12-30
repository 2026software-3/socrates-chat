import { useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { cn } from 'cn'
import { MOTION, motionAllowed } from './motion'

/** The space in the parent that comes and goes with the element: towards the next one, or the previous one when it is last. */
function gapBeside(element: HTMLElement) {
  const box = element.getBoundingClientRect()
  const next = element.nextElementSibling
  const previous = element.previousElementSibling
  if (next) return Math.max(0, next.getBoundingClientRect().top - box.bottom)
  return previous ? Math.max(0, box.top - previous.getBoundingClientRect().bottom) : 0
}

/**
 * Content that opens and closes in height, like the editions of a work. Closed content leaves the page;
 * while closing it can no longer be used. `className` styles the content, not the moving frame.
 */
export function Expand({ open, id, className, children }: { open: boolean; id?: string; className?: string; children: ReactNode }) {
  const [present, setPresent] = useState(open)
  if (open && !present) setPresent(true)
  const frame = useRef<HTMLDivElement>(null)
  const wasOpen = useRef(open)
  const running = useRef<Animation>(undefined)

  useLayoutEffect(() => {
    if (wasOpen.current === open) return
    wasOpen.current = open
    const element = frame.current
    if (!element || !motionAllowed()) {
      if (!open) setPresent(false)
      return
    }
    const interrupted = running.current?.playState === 'running'
    const now = interrupted ? getComputedStyle(element) : undefined
    const start = now && { height: now.height, marginTop: now.marginTop }
    running.current?.cancel()
    const height = element.offsetHeight
    const gap = gapBeside(element)
    const closed = { height: '0px', marginTop: `${-gap}px` }
    const opened = { height: `${height}px`, marginTop: '0px' }
    element.style.overflow = 'clip'
    const animation = element.animate([start ?? (open ? closed : opened), open ? opened : closed], { ...MOTION, fill: 'forwards' })
    running.current = animation
    animation.onfinish = () => {
      if (open) {
        animation.cancel()
        element.style.overflow = ''
      } else setPresent(false)
    }
  }, [open])

  if (!present) return null
  return (
    <div ref={frame} id={id} inert={!open}>
      {/* flow-root keeps the margins of the content inside the measured height */}
      <div className={cn('flow-root', className)}>{children}</div>
    </div>
  )
}

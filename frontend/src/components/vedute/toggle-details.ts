import type { MouseEvent } from 'react'
import { MOTION, motionAllowed } from './motion'

const moving = new WeakMap<HTMLDetailsElement, { animation: Animation; opening: boolean }>()

/** The same motion for a native `<details>`: goes on its `<summary>`, and works for mouse and keyboard alike. */
export function toggleDetails(event: MouseEvent<HTMLElement>) {
  const details = event.currentTarget.parentElement
  if (!(details instanceof HTMLDetailsElement) || event.defaultPrevented || !motionAllowed()) return
  event.preventDefault()
  const previous = moving.get(details)
  const opening = previous ? !previous.opening : !details.open
  const from = details.offsetHeight
  previous?.animation.cancel()
  details.open = opening
  const to = details.offsetHeight
  details.open = true
  details.style.overflow = 'clip'
  const animation = details.animate([{ height: `${from}px` }, { height: `${to}px` }], MOTION)
  moving.set(details, { animation, opening })
  animation.onfinish = () => {
    details.open = opening
    details.style.overflow = ''
    moving.delete(details)
  }
}

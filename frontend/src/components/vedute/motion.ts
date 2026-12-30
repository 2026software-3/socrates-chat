/** The timing of the interior pages: the same curve as `--vedute-motion` in primitives.css. */
export const MOTION = { duration: 320, easing: 'cubic-bezier(.2, .7, .2, 1)' }
export const FADE_IN = { duration: 150, easing: 'ease-out' }

export function motionAllowed() {
  return typeof Element.prototype.animate === 'function' && typeof window.matchMedia === 'function'
    && !window.matchMedia('(prefers-reduced-motion: reduce)').matches
}

export function fadeIn(element: Element) {
  element.animate([{ opacity: 0 }, { opacity: 1 }], FADE_IN)
}

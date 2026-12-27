import { useEffect, useState, type RefObject } from 'react'

/** Turns true once most of the element has been on screen; stays true afterwards. */
export function useInView(ref: RefObject<Element | null>, watching: boolean): boolean {
  const supported = typeof IntersectionObserver === 'function'
  const [seen, setSeen] = useState(false)
  useEffect(() => {
    if (!watching || !supported || !ref.current) return
    const observer = new IntersectionObserver((entries) => {
      if (!entries.some((entry) => entry.isIntersecting)) return
      setSeen(true)
      observer.disconnect()
    }, { threshold: 0.6 })
    observer.observe(ref.current)
    return () => observer.disconnect()
  }, [ref, watching, supported])
  return seen || !supported
}

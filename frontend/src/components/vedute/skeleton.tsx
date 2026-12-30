import { useLayoutEffect, useRef, type ReactNode } from 'react'
import { cn } from 'cn'
import { Skeleton as ShadcnSkeleton } from '@/components/ui/skeleton'
import { fadeIn, motionAllowed } from './motion'

export function Skeleton({ className }: { className?: string }) {
  return <ShadcnSkeleton aria-hidden="true" className={cn('vedute-skeleton', className)} />
}

/** A skeleton seen for less than this was hardly noticed: the content then appears without a fade. */
const NOTICED_MS = 200

export function SkeletonRegion({
  loadingLabel, className, children,
}: { loadingLabel: string; className?: string; children: ReactNode }) {
  const region = useRef<HTMLDivElement>(null)

  // The fade lives here, so every page that loads with a skeleton gets it without marking its content
  useLayoutEffect(() => {
    const element = region.current!
    const shownAt = performance.now()
    const page = window.location.pathname
    return () => {
      if (performance.now() - shownAt < NOTICED_MS || !motionAllowed()) return
      const around: { parent: Element; children: Set<Element> }[] = []
      for (let parent = element.parentElement; parent && parent !== document.body; parent = parent.parentElement) {
        around.push({ parent, children: new Set(parent.children) })
      }
      // Runs after React has put the content in, and before it is painted
      queueMicrotask(() => {
        // Going to another page has its own motion
        if (element.isConnected || window.location.pathname !== page) return
        const place = around.find(({ parent }) => parent.isConnected)
        if (!place) return
        for (const child of place.parent.children) {
          if (!place.children.has(child) && child.getAttribute('aria-busy') !== 'true') fadeIn(child)
        }
      })
    }
  }, [])

  return (
    <>
      <span className="sr-only" role="status">{loadingLabel}</span>
      <div ref={region} aria-busy="true" className={className}>{children}</div>
    </>
  )
}

import { useState } from 'react'
import still from '@/assets/companion-default-dialogue.webp'
import { loadView } from '@/components/vedute/companion/load-view'
import type { Outfit } from '@/components/vedute/companion/parts-index'
import { Skeleton } from '@/components/vedute/skeleton'
import { api } from '@/lib/api'
import { useServerResource } from '@/lib/use-server-resource'

async function loadPortrait(path: string, signal: AbortSignal) {
  const outfits = await api.get<(Outfit & { active: boolean })[]>(path, signal)
  const outfit = outfits.find(item => item.active)
  if (!outfit) return still
  signal.throwIfAborted()
  const { createView } = await loadView()
  signal.throwIfAborted()
  const canvas = document.createElement('canvas')
  const view = createView(canvas)
  try {
    view.equip(outfit)
    // Capture at twice the frame size before releasing the WebGL context.
    view.draw(480, 660, 0, { portrait: true })
    const image = canvas.toDataURL('image/png')
    return image === 'data:,' ? still : image
  } finally {
    view.dispose()
  }
}

export function DialoguePortrait({ desktop }: { desktop: boolean }) {
  // Keep the still for this conversation across resizes, including full-page screenshots.
  const [started, setStarted] = useState(desktop)
  if (desktop && !started) setStarted(true)
  const { data: image, loading } = useServerResource(started ? '/api/outfits' : null, loadPortrait)
  if (!desktop) return null

  return (
    <div className="dialogue-portrait mt-auto flex min-h-0 items-end justify-center">
      {loading
        ? <Skeleton />
        : <img src={image ?? still} alt="" width={240} height={330} className="object-contain" />}
    </div>
  )
}

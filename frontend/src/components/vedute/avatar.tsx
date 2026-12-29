import { useState } from 'react'
import { cn } from 'cn'
import { avatarCrop, avatarLayers } from './companion/avatar-layers'
import type { Outfit } from './companion/parts-index'
import { Skeleton } from './skeleton'

/** The outfit in use, `loading` while it is read, or `null` for accounts without one and after a failure. */
export type AvatarOutfit = Outfit | 'loading' | null

/**
 * A round picture of the student's Socrates, or the first letter of the name without one (#865).
 * Decorative: the name always stands beside it. `className` sets the size and the size of the letter.
 */
export function Avatar({ name, outfit, className }: { name: string | null; outfit: AvatarOutfit; className?: string }) {
  const [failed, setFailed] = useState(false)
  let content = <>{[...(name ?? '')][0]?.toUpperCase() ?? '?'}</>
  if (outfit === 'loading') content = <Skeleton className="absolute inset-0 rounded-full" />
  else if (outfit && !failed) {
    const { width, middle } = avatarCrop(outfit)
    content = (
      <span className="absolute inset-0 bg-surface">
        {avatarLayers(outfit).map((url) => (
          <img key={url} src={url} alt="" width={256} height={256} onError={() => setFailed(true)}
            className="absolute top-1/2 left-1/2 h-auto max-w-none"
            style={{ width: `${width}%`, transform: `translate(-50%, -${middle}%)` }} />
        ))}
      </span>
    )
  }
  return (
    <span aria-hidden="true" data-slot="avatar"
      className={cn('relative inline-grid shrink-0 place-items-center overflow-hidden rounded-full border border-ink bg-paper-deep text-ink', className)}>
      {content}
    </span>
  )
}

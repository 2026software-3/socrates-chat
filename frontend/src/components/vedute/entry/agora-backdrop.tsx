import { useEffect, useRef } from 'react'
import agora from '@/assets/entry/agora.webp'
import { canMove } from './can-move'

/**
 * 鋪滿容器的阿哥拉。先放靜態版畫，裁切時留住右下的蘇格拉底；
 * 有滑鼠又畫得動時，等頁面的進場動畫播完再淡入同一個鏡位的 3D 場景，他會看向游標。觸控裝置一直用靜態版。
 */
export function AgoraBackdrop() {
  const viewRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (!window.matchMedia('(hover: hover) and (pointer: fine)').matches) return
    const life = new AbortController()
    const calm = window.matchMedia('(prefers-reduced-motion: reduce)')
    calm.addEventListener('change', () => life.abort(), { signal: life.signal })
    const view = viewRef.current!
    // 檢查顯示卡和建立場景會占住主執行緒約半秒，先讓同一頁的進場動畫播完，才不會卡住
    const entrance = view.closest('main')?.getAnimations?.({ subtree: true }) ?? []
    Promise.allSettled(entrance.map((animation) => animation.finished)).then(async () => {
      if (life.signal.aborted || !canMove()) return
      const { startVista } = await import('./vista')
      if (!life.signal.aborted) await startVista(view, life)
    }).catch((error: unknown) => {
      if (!life.signal.aborted) console.warn('The moving agora is unavailable', error)
      life.abort()
    })
    return () => life.abort()
  }, [])

  return (
    <div aria-hidden="true" className="absolute inset-0 overflow-clip">
      <img src={agora} alt="" className="absolute inset-0 size-full object-cover object-[72%_100%]" />
      <div ref={viewRef} className="absolute inset-0 opacity-0 transition-opacity duration-500 data-drawn:opacity-100 [&>canvas]:size-full" />
    </div>
  )
}

import { useEffect, useEffectEvent, useState } from 'react'
import { isLang, type Lang } from '@/i18n/define'
import { translateOnDevice } from '@/lib/on-device-translator'

export type OnDeviceTranslations = Map<string, Promise<string[] | null>>

export function useOnDeviceTranslation(
  source: string | undefined,
  target: Lang,
  texts: string[] | undefined,
  pageCache?: OnDeviceTranslations,
) {
  const [cache] = useState(() => pageCache ?? new Map<string, Promise<string[] | null>>())
  const [result, setResult] = useState<{ key: string; texts: string[] }>()
  // 呼叫端每次 render 都可能建立新陣列。以內容和語言決定是否翻譯，避免失敗時反覆重試。
  const key = JSON.stringify([source, target, texts])
  const currentTexts = useEffectEvent(() => texts)

  useEffect(() => {
    const input = currentTexts()
    if (!isLang(source) || source === target || !input?.length) return
    let pending = cache.get(key)
    if (!pending) {
      pending = translateOnDevice(source, target, input)
      cache.set(key, pending)
    }
    let active = true
    void pending.then(translated => {
      if (translated?.length !== input.length || translated.some(text => !text.trim())) {
        // 語言包可能仍在下載，下次切回時重新檢查。
        if (cache.get(key) === pending) cache.delete(key)
      } else if (active) {
        setResult({ key, texts: translated })
      }
    })
    return () => { active = false }
  }, [cache, key, source, target])

  return result?.key === key ? result.texts : undefined
}

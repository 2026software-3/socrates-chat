import type { Lang } from '@/i18n/define'
import { translateInBrowser } from '@/lib/browser-translator'

/** S-12.1：文字可能含學生原句。只有已確認在裝置上處理的瀏覽器可用，不得送後端備援。 */
export async function translateOnDevice(source: Lang, target: Lang, texts: string[]): Promise<string[] | null> {
  if (source === target) return null
  const { userAgentData } = navigator as Navigator & { userAgentData?: { brands?: { brand: string }[] } }
  if (!userAgentData?.brands?.some(({ brand }) => brand === 'Google Chrome')) return null
  if (!(globalThis as typeof globalThis & { Translator?: unknown }).Translator) return null
  return translateInBrowser(source, target, texts)
}

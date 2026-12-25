/** 版面：desk 桌機與橫放平板、low 橫放手機、tab 直放平板、phone 直放手機 */
export type Mode = 'desk' | 'low' | 'tab' | 'phone'

export function modeOf(width: number, height: number): Mode {
  const ratio = width / height
  if (height < 520 && ratio > 1.2) return 'low'
  if ((ratio > 1.15 && width >= 760) || (ratio > 0.95 && width >= 1040)) return 'desk'
  return width >= 700 ? 'tab' : 'phone'
}

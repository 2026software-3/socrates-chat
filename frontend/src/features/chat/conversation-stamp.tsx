import { toRoman } from '@/components/vedute/scales'
import { Stamp } from '@/components/vedute/stamp'

export function ConversationStamp({ number, active, small }: { number: number; active?: boolean; small?: boolean }) {
  if (!Number.isInteger(number) || number < 1) return null
  const numeral = toRoman(number)
  // A Roman numeral can be up to 15 letters. Allow wrapping only in the numeral, never the prefix.
  // Even three wide letters (XXX on mobile, MMM on desktop) can exceed the stamp.
  const compact = numeral.length > 3 || (numeral.length === 3 && (small ? !numeral.includes('I') || numeral.includes('M') : numeral.startsWith('MM')))
  const label = small && numeral.length > 7
    ? '[&>span:last-child]:type-stamp-label-compact-sm'
    : '[&>span:last-child]:type-stamp-label-md'
  return (
    <Stamp
      prefix="TAV."
      numeral={numeral}
      className={compact
        ? `${label} [&>span:last-child]:w-full [&>span:last-child]:text-center [&>span:last-child]:break-all [&>span:last-child]:whitespace-normal`
        : undefined}
      ariaLabel={`TAV. ${number}`}
      tone={active ? 'aerugo' : 'paper'}
      size={small ? 'sm' : 'md'}
    />
  )
}

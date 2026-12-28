import { Stamp } from '@/components/vedute/stamp'

export function ConversationStamp({ number, active, small }: { number: number; active?: boolean; small?: boolean }) {
  if (!Number.isInteger(number) || number < 1) return null
  return (
    <Stamp
      prefix="ΠΙΝ."
      numeral={number}
      // 四位數以上改用小字，再長就折行，免得超出印章
      className={number > 999
        ? '[&>span:last-child]:type-stamp-label-md [&>span:last-child]:w-full [&>span:last-child]:text-center [&>span:last-child]:break-all [&>span:last-child]:whitespace-normal'
        : undefined}
      ariaLabel={`ΠΙΝ. ${number}`}
      tone={active ? 'aerugo' : 'paper'}
      size={small ? 'sm' : 'md'}
    />
  )
}

import type { StudentActivity } from '@/lib/types'

export type StudentActivityStatus = 'hidden' | 'ended' | 'upcoming' | 'open'

export function studentActivityStatus(activity: StudentActivity, now: number): StudentActivityStatus {
  if (activity.is_archived || activity.status === 'draft') return 'hidden'
  if (activity.status === 'closed' || (activity.closes_at && Date.parse(activity.closes_at) <= now)) return 'ended'
  if (activity.opens_at && Date.parse(activity.opens_at) > now) return 'upcoming'
  return 'open'
}

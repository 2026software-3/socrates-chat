export const AI_USAGE_STALE_EVENT = 'ai-usage-stale'

export function markAiUsageStale() {
  window.dispatchEvent(new Event(AI_USAGE_STALE_EVENT))
}

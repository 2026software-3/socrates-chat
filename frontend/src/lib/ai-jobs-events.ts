export const AI_JOBS_WAKE_EVENT = 'ai-jobs-wake'

export function wakeAiJobs() {
  window.dispatchEvent(new Event(AI_JOBS_WAKE_EVENT))
}

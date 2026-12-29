import type { MessageKey } from '@/i18n'
import type { Task } from './tasks-page'

const names: Partial<Record<string, MessageKey>> = {
  daily_dialogue: 'tasks.name.daily_dialogue',
  daily_second_dialogue: 'tasks.name.daily_second_dialogue',
  daily_practice: 'tasks.name.daily_practice',
  weekly_dialogue: 'tasks.name.weekly_dialogue',
  weekly_active_days: 'tasks.name.weekly_active_days',
  weekly_topics: 'tasks.name.weekly_topics',
  weekly_practice: 'tasks.name.weekly_practice',
  weekly_daily_tasks: 'tasks.name.weekly_daily_tasks',
}

/** A task the frontend does not know yet falls back to the name of its period. */
export function taskNameKey(task: Pick<Task, 'id' | 'period'>): MessageKey {
  return names[task.id] ?? (task.period === 'daily' ? 'tasks.dailyGroup' : 'tasks.weeklyGroup')
}

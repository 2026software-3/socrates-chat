const icons: Partial<Record<string, string>> = import.meta.glob<string>('../../assets/task-icons/*.svg', { eager: true, import: 'default' })

/** A task the frontend does not know yet has no icon. */
export function taskIcon(id: string): string | undefined {
  return icons[`../../assets/task-icons/${id}.svg`]
}

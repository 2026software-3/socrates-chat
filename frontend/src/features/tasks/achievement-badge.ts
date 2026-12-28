// Kept as separate files: forty drawings would otherwise be inlined into the page's script.
const badges: Partial<Record<string, string>> = import.meta.glob<string>('../../assets/achievement-badges/**/*.svg', {
  eager: true, import: 'default', query: '?no-inline',
})

/** An achievement added by an administrator has no badge. */
export function achievementBadge(id: string, level: number, unlocked: boolean): string | undefined {
  return badges[`../../assets/achievement-badges/${unlocked ? '' : 'locked/'}${id}-${level}.svg`]
}

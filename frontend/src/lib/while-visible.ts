// Start a fresh schedule whenever the document becomes visible.
export function whileVisible(start: () => () => void): () => void {
  let stop: (() => void) | undefined
  const sync = () => {
    if (document.hidden) {
      stop?.()
      stop = undefined
    } else {
      stop ??= start()
    }
  }

  document.addEventListener('visibilitychange', sync)
  sync()
  return () => {
    document.removeEventListener('visibilitychange', sync)
    stop?.()
  }
}

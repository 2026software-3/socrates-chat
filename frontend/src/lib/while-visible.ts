// Start a fresh schedule whenever the document becomes visible.
export function whileVisible(start: (resumed: boolean) => () => void): () => void {
  let stop: (() => void) | undefined
  const sync = (resumed: boolean) => {
    if (document.hidden) {
      stop?.()
      stop = undefined
    } else {
      stop ??= start(resumed)
    }
  }

  const onVisibilityChange = () => sync(true)
  document.addEventListener('visibilitychange', onVisibilityChange)
  sync(false)
  return () => {
    document.removeEventListener('visibilitychange', onVisibilityChange)
    stop?.()
  }
}

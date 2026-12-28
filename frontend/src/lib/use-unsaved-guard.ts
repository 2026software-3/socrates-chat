import { useEffect } from 'react'
import { useBeforeUnload, useBlocker, type Blocker } from 'react-router'

/**
 * Holds back leaving the page while something is unsaved: `blocked` within the app, so the page can ask,
 * and the browser's own prompt for reloading or closing. Changing only the query stays on the page.
 */
export function useUnsavedGuard(unsaved: boolean): Blocker {
  const blocker = useBlocker(({ currentLocation, nextLocation }) => unsaved && nextLocation.pathname !== currentLocation.pathname)

  useBeforeUnload((event) => { if (unsaved) event.preventDefault() })

  useEffect(() => {
    // A save that was under way finished while the question was open: nothing is left to lose.
    if (blocker.state === 'blocked' && !unsaved) blocker.proceed()
  }, [blocker, unsaved])

  return blocker
}

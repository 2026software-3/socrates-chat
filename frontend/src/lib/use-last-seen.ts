import { useEffect, useState } from 'react'

function read(key: string): number {
  try {
    return Number(localStorage.getItem(key)) || 0
  } catch {
    return 0
  }
}

/** Returns the time this browser had seen before the component appeared, and remembers `latest` for the next visit. */
export function useLastSeen(key: string, latest: number): number {
  const [before] = useState(() => read(key))
  useEffect(() => {
    if (latest <= read(key)) return
    try {
      localStorage.setItem(key, String(latest))
    } catch {
      // Without storage the next visit starts over.
    }
  }, [key, latest])
  return before
}

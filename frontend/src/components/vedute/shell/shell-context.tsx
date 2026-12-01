import { createContext, useContext, useEffect } from 'react'
import type { FetchState } from '@/lib/use-fetch'
import type { ShellArea } from './areas'

export type ShellHeaderContextValue = {
  mode: 'work' | 'focus'
  area?: ShellArea
  headerSlot: HTMLDivElement | null
  registerPageHeader: () => () => void
  setFocusTitle: (title: string | null) => void
  setFocusDetail: (detail: string | null) => void
}

export const ShellHeaderContext = createContext<ShellHeaderContextValue | null>(null)
export const StudentPointsContext = createContext<FetchState<{ balance: number }> | null>(null)

/**
 * Connects `<Page>` / `<PageHeader>` to the active Vedute shell:
 * - In Work shell: reserves the full-bleed `PageHeader` portal slot so the shell hides its fallback banner.
 * - In Focus shell: updates the `BackHeader` title string without touching array/JSX dependencies.
 */
export function useShellHeaderBridge(title: string) {
  const ctx = useContext(ShellHeaderContext)
  const mode = ctx?.mode
  const registerPageHeader = ctx?.registerPageHeader
  const setFocusTitle = ctx?.setFocusTitle

  useEffect(() => {
    if (mode !== 'work' || !registerPageHeader) return
    return registerPageHeader()
  }, [mode, registerPageHeader])

  useEffect(() => {
    if (mode !== 'focus' || !setFocusTitle) return
    setFocusTitle(title)
    return () => setFocusTitle(null)
  }, [mode, setFocusTitle, title])

  return ctx
}

/** Syncs a focus page's title and right-side detail (e.g. live conversation round) into `BackHeader`. */
export function useFocusHeader(title: string | null, detail?: string | null) {
  const ctx = useContext(ShellHeaderContext)
  const mode = ctx?.mode
  const setFocusTitle = ctx?.setFocusTitle
  const setFocusDetail = ctx?.setFocusDetail

  useEffect(() => {
    if (mode !== 'focus' || !setFocusTitle) return
    setFocusTitle(title)
    return () => setFocusTitle(null)
  }, [mode, setFocusTitle, title])

  useEffect(() => {
    if (mode !== 'focus' || !setFocusDetail) return
    setFocusDetail(detail ?? null)
    return () => setFocusDetail(null)
  }, [mode, setFocusDetail, detail])
}

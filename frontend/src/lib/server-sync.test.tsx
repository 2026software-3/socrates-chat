import { act, cleanup, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useInterval } from './use-interval'
import { usePolling } from './use-polling'
import { useServerResource } from './use-server-resource'

function advance(ms: number) {
  return act(() => vi.advanceTimersByTimeAsync(ms))
}

describe('server synchronization', () => {
  let hidden: boolean
  function setHidden(next: boolean) {
    hidden = next
    act(() => document.dispatchEvent(new Event('visibilitychange')))
  }

  beforeEach(() => {
    vi.useFakeTimers()
    hidden = false
    vi.spyOn(document, 'hidden', 'get').mockImplementation(() => hidden)
  })

  afterEach(() => {
    cleanup()
    vi.restoreAllMocks()
    vi.useRealTimers()
  })

  it('pauses interval ticks while hidden, ticks on resume and stops when disabled', async () => {
    const callback = vi.fn()
    const { rerender } = renderHook(({ delay }) => useInterval(callback, delay), {
      initialProps: { delay: 100 as number | null },
    })
    expect(callback).not.toHaveBeenCalled()
    await advance(100)
    expect(callback).toHaveBeenCalledTimes(1)
    setHidden(true)
    await advance(500)
    expect(callback).toHaveBeenCalledTimes(1)
    setHidden(false)
    expect(callback).toHaveBeenCalledTimes(2)
    setHidden(false)
    expect(callback).toHaveBeenCalledTimes(2)
    await advance(100)
    expect(callback).toHaveBeenCalledTimes(3)
    rerender({ delay: null })
    setHidden(true)
    setHidden(false)
    await advance(500)
    expect(callback).toHaveBeenCalledTimes(3)
  })

  it('polls serially, reports errors and retries', async () => {
    const error = new Error('offline')
    let reject!: (error: Error) => void
    const poll = vi.fn<(signal: AbortSignal) => Promise<void>>()
      .mockImplementationOnce(() => new Promise((_, fail) => { reject = fail }))
      .mockResolvedValue(undefined)
    const onError = vi.fn()
    renderHook(() => usePolling(poll, 100, { onError, immediate: true }))
    expect(poll).toHaveBeenCalledTimes(1)
    await advance(500)
    expect(poll).toHaveBeenCalledTimes(1)
    reject(error)
    await advance(0)
    expect(onError).toHaveBeenCalledWith(error)
    await advance(100)
    expect(poll).toHaveBeenCalledTimes(2)
  })

  it('aborts polling when hidden, resumes and aborts on unmount', async () => {
    hidden = true
    const poll = vi.fn((_signal: AbortSignal) => new Promise<void>(() => {}))
    const { unmount } = renderHook(() => usePolling(poll, 100, { immediate: true }))
    await advance(500)
    expect(poll).not.toHaveBeenCalled()
    setHidden(false)
    expect(poll).toHaveBeenCalledTimes(1)
    setHidden(true)
    expect(poll.mock.calls[0]![0].aborted).toBe(true)
    setHidden(false)
    expect(poll).toHaveBeenCalledTimes(2)
    unmount()
    expect(poll.mock.calls[1]![0].aborted).toBe(true)
  })

  it('starts one-time reads while hidden and completes them across visibility changes', async () => {
    hidden = true
    let resolve!: (value: string[]) => void
    const load = vi.fn((_key: string, _signal: AbortSignal) =>
      new Promise<string[]>((done) => { resolve = done }),
    )
    const { result } = renderHook(() => useServerResource('items', load))

    expect(load).toHaveBeenCalledTimes(1)
    setHidden(false)
    setHidden(true)
    expect(load.mock.calls[0]![1].aborted).toBe(false)
    resolve([])
    await advance(0)
    expect(result.current).toMatchObject({ loading: false, data: [] })
    setHidden(false)
    expect(load).toHaveBeenCalledTimes(1)
  })

  it('keeps the last successful data on reload, including a failed reload', async () => {
    const error = new Error('offline')
    const load = vi.fn().mockResolvedValueOnce('saved').mockRejectedValueOnce(error)
    const { result } = renderHook(() => useServerResource('a', load))
    await advance(0)

    act(() => result.current.reload())
    expect(result.current).toMatchObject({ loading: true, data: 'saved' })
    await advance(0)
    expect(result.current).toMatchObject({ loading: false, data: 'saved', error })
  })

  it('does not carry data or errors to a different request or a disabled read', async () => {
    const error = new Error('offline')
    const load = vi.fn().mockResolvedValueOnce('first').mockRejectedValueOnce(error).mockResolvedValueOnce('third')
    const { result, rerender } = renderHook(({ key }) => useServerResource(key, load), {
      initialProps: { key: 'a' as string | null },
    })
    await advance(0)
    expect(result.current.data).toBe('first')

    rerender({ key: 'b' })
    expect(result.current).toMatchObject({ loading: true, data: undefined, error: undefined })
    await advance(0)
    expect(result.current).toMatchObject({ loading: false, data: undefined, error })
    rerender({ key: 'c' })
    expect(result.current).toMatchObject({ loading: true, data: undefined, error: undefined })
    await advance(0)
    expect(result.current.data).toBe('third')

    rerender({ key: null })
    expect(result.current).toMatchObject({ loading: false, data: undefined, error: undefined })
    act(() => result.current.reload())
    expect(load).toHaveBeenCalledTimes(3)
  })

  it('retains data across translations of the same conversation only', async () => {
    const load = vi.fn().mockResolvedValueOnce('original').mockResolvedValueOnce('translated')
    const { result, rerender } = renderHook(({ path, id }) => useServerResource(path, load, { dataKey: id }), {
      initialProps: { path: 'c1?language=en', id: 'c1' },
    })
    await advance(0)
    rerender({ path: 'c1?language=es', id: 'c1' })
    expect(result.current).toMatchObject({ loading: true, data: 'original' })
    await advance(0)
    expect(result.current.data).toBe('translated')
    rerender({ path: 'c2?language=es', id: 'c2' })
    expect(result.current).toMatchObject({ loading: true, data: undefined })
    await advance(0)
  })

  it('ignores stale results on key changes, reports errors and reloads empty data', async () => {
    let resolveOld!: (value: string[]) => void
    const error = new Error('offline')
    const load = vi.fn<(key: string, signal: AbortSignal) => Promise<string[]>>()
      .mockImplementationOnce(() => new Promise((resolve) => { resolveOld = resolve }))
      .mockRejectedValueOnce(error)
      .mockResolvedValue([])
    const { result, rerender, unmount } = renderHook(({ key }) => useServerResource(key, load), {
      initialProps: { key: 'old' },
    })
    expect(result.current.loading).toBe(true)
    rerender({ key: 'new' })
    resolveOld(['stale'])
    await advance(0)
    expect(load.mock.calls[0]![1].aborted).toBe(true)
    expect(result.current).toMatchObject({ loading: false, error, data: undefined })
    act(() => result.current.reload())
    await advance(0)
    expect(result.current).toMatchObject({ loading: false, error: undefined, data: [] })
    unmount()
    expect(load.mock.calls[2]![1].aborted).toBe(true)
  })
})

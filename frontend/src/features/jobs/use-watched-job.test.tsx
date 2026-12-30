import { act, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { api, ApiError } from '@/lib/api'
import { useWatchedJob } from './use-watched-job'

beforeEach(() => vi.useFakeTimers())
afterEach(() => {
  vi.restoreAllMocks()
  vi.useRealTimers()
})

it('keeps watching through a network error and settles once on recovery', async () => {
  const settled = vi.fn()
  const read = vi.spyOn(api, 'get')
    .mockResolvedValueOnce({ status: 'pending' })
    .mockRejectedValueOnce(new ApiError(0, 'network', ''))
    .mockResolvedValue({ status: 'ready' })
  const { result } = renderHook(() => useWatchedJob('classroom_ai_verify', () => true, settled))
  act(() => result.current.watch('verify'))
  await act(() => vi.advanceTimersByTimeAsync(2000))
  expect(result.current.running).toBe(true)
  expect(settled).not.toHaveBeenCalled()
  await act(() => vi.advanceTimersByTimeAsync(4000))
  expect(settled).toHaveBeenCalledExactlyOnceWith({ ok: true })
  expect(read).toHaveBeenCalledTimes(3)
})

it('ends the local wait after ten minutes without submitting another job', async () => {
  const settled = vi.fn()
  vi.spyOn(api, 'get').mockResolvedValue({ status: 'pending' })
  const submit = vi.spyOn(api, 'post')
  const { result } = renderHook(() => useWatchedJob('topic_dimensions', () => true, settled))
  act(() => result.current.watch('dimensions'))
  await act(() => vi.advanceTimersByTimeAsync(600_000))
  expect(result.current.running).toBe(false)
  expect(settled).toHaveBeenCalledExactlyOnceWith({ ok: false, error: expect.objectContaining({ code: 'request_timeout' }) })
  expect(submit).not.toHaveBeenCalled()
})

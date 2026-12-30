import { act, renderHook } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { useReplyPresentation } from './use-reply-presentation'

afterEach(() => vi.unstubAllGlobals())

it('resumes rendering when a stream retries with the same assistant message ID', () => {
  const frames = new Map<number, FrameRequestCallback>()
  let nextFrame = 0
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => {
    frames.set(++nextFrame, callback)
    return nextFrame
  })
  vi.stubGlobal('cancelAnimationFrame', (id: number) => { frames.delete(id) })
  function paint(now: number) {
    act(() => {
      const queued = [...frames.values()]
      frames.clear()
      queued.forEach((callback) => callback(now))
    })
  }

  const { result, rerender } = renderHook(({ text, running, failed }) =>
    useReplyPresentation('assistant-reply', text, running, failed, true),
  { initialProps: { text: '舊回覆', running: true, failed: false } })
  paint(0)
  paint(34)
  expect(result.current.text).toBe('舊回')

  rerender({ text: '舊回覆', running: false, failed: true })
  paint(50)
  expect(result.current.text).toBe('舊回覆')

  rerender({ text: '', running: true, failed: false })
  paint(64)
  rerender({ text: '新回覆', running: false, failed: false })
  paint(80)
  paint(130)
  expect(result.current.text).toBe('新回覆')
  expect(result.current.pending).toBe(false)
})

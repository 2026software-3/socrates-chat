import { StrictMode } from 'react'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, expect, it, vi } from 'vitest'
import { I18nProvider } from '@/i18n'
import { Companion } from './companion'
import { defaultOutfit } from './parts-index'

const createView = vi.hoisted(() => vi.fn())
vi.mock('@/components/vedute/companion/load-view', () => ({ loadView: () => Promise.resolve({ createView }) }))

const view = { equip: vi.fn(), draw: vi.fn(), dispose: vi.fn() }
const show = (outfit = defaultOutfit) => (
  <StrictMode><I18nProvider initial="zh-TW"><Companion outfit={outfit} /></I18nProvider></StrictMode>
)

beforeEach(() => {
  vi.clearAllMocks()
  createView.mockReturnValue(view)
})

it('shows a skeleton until the figure is ready, then rotates it with keys and buttons', async () => {
  render(show())
  expect(screen.getByRole('status')).toHaveTextContent('載入中')

  const figure = await screen.findByRole('slider', { name: /蘇格拉底/ })
  await waitFor(() => expect(screen.queryByRole('status')).not.toBeInTheDocument())
  expect(figure).toHaveAttribute('aria-valuenow', '0')

  const user = userEvent.setup()
  figure.focus()
  await user.keyboard('{ArrowRight}')
  expect(figure).toHaveAttribute('aria-valuenow', '15')
  await user.keyboard('{Home}{ArrowLeft}')
  expect(figure).toHaveAttribute('aria-valuenow', '345')
  await user.click(screen.getByRole('button', { name: '向右轉' }))
  expect(figure).toHaveAttribute('aria-valuenow', '30')
})

it('changes clothes on the same figure and ignores parts this version cannot draw', async () => {
  const { rerender } = render(show())
  await screen.findByRole('slider')
  rerender(show({ ...defaultOutfit, clothes: 'top_06', hat: 'from_a_newer_release' }))
  expect(view.equip).toHaveBeenLastCalledWith({ ...defaultOutfit, clothes: 'top_06', hat: null })
  expect(createView).toHaveBeenCalledTimes(1)
})

it('releases the drawing context when it leaves the page', async () => {
  const { unmount } = render(show())
  await screen.findByRole('slider')
  unmount()
  expect(view.dispose).toHaveBeenCalledTimes(1)
})

it('falls back to a still picture with an explanation when 3D is unavailable', async () => {
  createView.mockImplementation(() => { throw new Error('WebGL 2 unavailable') })
  render(show())
  expect(await screen.findByRole('img', { name: '蘇格拉底預設造型' })).toBeVisible()
  expect(screen.getByRole('status')).toHaveTextContent('無法顯示 3D')
  expect(screen.queryByRole('slider')).not.toBeInTheDocument()
  expect(screen.queryByRole('button')).not.toBeInTheDocument()
})

it('switches to the still picture while the drawing context is lost', async () => {
  const { container } = render(show())
  await screen.findByRole('slider')
  const canvas = container.querySelector('canvas')!
  const lost = new Event('webglcontextlost', { cancelable: true })
  canvas.dispatchEvent(lost)
  expect(lost.defaultPrevented).toBe(true)
  expect(await screen.findByRole('img', { name: '蘇格拉底預設造型' })).toBeVisible()
  canvas.dispatchEvent(new Event('webglcontextrestored'))
  expect(await screen.findByRole('slider')).toBeVisible()
})

it('follows only the finger that started the drag', async () => {
  render(show())
  const figure = await screen.findByRole('slider')
  Object.defineProperty(figure, 'clientWidth', { value: 360 })
  figure.setPointerCapture = vi.fn()
  fireEvent.pointerDown(figure, { pointerId: 1, isPrimary: true, button: 0, clientX: 100 })
  fireEvent.pointerDown(figure, { pointerId: 2, isPrimary: false, button: 0, clientX: 200 })
  fireEvent.pointerMove(figure, { pointerId: 2, clientX: 300 })
  expect(figure).toHaveAttribute('aria-valuenow', '0')
  fireEvent.lostPointerCapture(figure, { pointerId: 2 })
  fireEvent.pointerMove(figure, { pointerId: 1, clientX: 130 })
  expect(figure).toHaveAttribute('aria-valuenow', '30')
  fireEvent.lostPointerCapture(figure, { pointerId: 1 })
  fireEvent.pointerMove(figure, { pointerId: 1, clientX: 200 })
  expect(figure).toHaveAttribute('aria-valuenow', '30')
})

it('lets the page replace the default height', async () => {
  const { container } = render(<I18nProvider initial="zh-TW"><Companion outfit={defaultOutfit} className="h-60" /></I18nProvider>)
  await screen.findByRole('slider')
  const root = container.querySelector('[data-slot="companion"]')
  expect(root).toHaveClass('h-60')
  expect(root).not.toHaveClass('h-100')
})

it('turns once around after a change when asked, and stops as soon as the student turns it', async () => {
  let frame: FrameRequestCallback | undefined
  vi.stubGlobal('requestAnimationFrame', (next: FrameRequestCallback) => { frame = next; return 1 })
  vi.stubGlobal('cancelAnimationFrame', () => { frame = undefined })
  const angles = () => view.draw.mock.calls.map((call) => call[2] as number)
  const showing = (hat: string) => (
    <I18nProvider initial="zh-TW"><Companion outfit={{ ...defaultOutfit, hat }} turnOnChange /></I18nProvider>
  )
  try {
    vi.spyOn(HTMLCanvasElement.prototype, 'clientWidth', 'get').mockReturnValue(300)
    vi.spyOn(HTMLCanvasElement.prototype, 'clientHeight', 'get').mockReturnValue(400)
    const { rerender } = render(showing('straw_hat'))
    const figure = await screen.findByRole('slider')
    await waitFor(() => expect(frame).toBeDefined())
    frame!(0)
    frame!(600)
    expect(angles().at(-1)).toBeGreaterThan(90)
    expect(figure).toHaveAttribute('aria-valuenow', '0')
    frame!(5000)
    expect(angles().at(-1)).toBe(0)

    rerender(showing('mortarboard'))
    frame!(0)
    frame!(600)
    figure.focus()
    await userEvent.keyboard('{ArrowRight}')
    expect(frame).toBeUndefined()
    expect(angles().at(-1)).toBe(15)

    // From any angle, a new part turns the figure at least once around and leaves it facing the front.
    for (const [key, hat] of [['{ArrowRight}', 'straw_hat'], ['{ArrowLeft}', 'mortarboard']] as const) {
      figure.focus()
      await userEvent.keyboard(key.repeat(3))
      const from = angles().at(-1)!
      view.draw.mockClear()
      rerender(showing(hat))
      for (let time = 0; time <= 1200; time += 100) {
        const run = frame
        frame = undefined
        act(() => run?.(time))
      }
      const path = [from, ...angles()]
      const travelled = path.slice(1).reduce((sum, angle, index) => {
        const step = Math.abs(angle - path[index]!) % 360
        return sum + Math.min(step, 360 - step)
      }, 0)
      expect(travelled).toBeGreaterThanOrEqual(360)
      expect(angles().at(-1)).toBe(0)
      expect(figure).toHaveAttribute('aria-valuenow', '0')
      expect(frame).toBeUndefined()
    }
  } finally {
    vi.unstubAllGlobals()
    vi.restoreAllMocks()
  }
})

it('faces the front without turning when the system prefers reduced motion', async () => {
  const request = vi.fn()
  vi.stubGlobal('requestAnimationFrame', request)
  vi.stubGlobal('matchMedia', () => ({ matches: true, addEventListener() {}, removeEventListener() {} }))
  try {
    const showing = (hat: string | null) => (
      <I18nProvider initial="zh-TW"><Companion outfit={{ ...defaultOutfit, hat }} turnOnChange /></I18nProvider>
    )
    const { rerender } = render(showing(null))
    await screen.findByRole('slider')
    await waitFor(() => expect(view.equip).toHaveBeenCalled())
    await userEvent.click(screen.getByRole('button', { name: '向右轉' }))
    rerender(showing('straw_hat'))
    await waitFor(() => expect(screen.getByRole('slider')).toHaveAttribute('aria-valuenow', '0'))
    expect(request).not.toHaveBeenCalled()
  } finally {
    vi.unstubAllGlobals()
  }
})

it('hops on the spot when asked to celebrate, and any input ends it', async () => {
  let frame: FrameRequestCallback | undefined
  vi.stubGlobal('requestAnimationFrame', (next: FrameRequestCallback) => { frame = next; return 1 })
  vi.stubGlobal('cancelAnimationFrame', () => { frame = undefined })
  const pose = () => view.draw.mock.lastCall![3] as { lift: number; lean: number }
  const showing = (celebration: number) => (
    <I18nProvider initial="zh-TW"><Companion outfit={defaultOutfit} celebration={celebration} /></I18nProvider>
  )
  try {
    vi.spyOn(HTMLCanvasElement.prototype, 'clientWidth', 'get').mockReturnValue(300)
    vi.spyOn(HTMLCanvasElement.prototype, 'clientHeight', 'get').mockReturnValue(400)
    const { rerender } = render(showing(0))
    const figure = await screen.findByRole('slider')
    expect(frame).toBeUndefined()

    rerender(showing(1))
    frame!(0)
    frame!(200)
    expect(pose().lift).toBeGreaterThan(0)
    frame!(5000)
    expect(pose()).toEqual({ lift: 0, lean: 0 })

    rerender(showing(2))
    frame!(0)
    frame!(200)
    figure.focus()
    await userEvent.keyboard('{ArrowRight}')
    expect(frame).toBeUndefined()
    expect(pose()).toEqual({ lift: 0, lean: 0 })
  } finally {
    vi.unstubAllGlobals()
    vi.restoreAllMocks()
  }
})

it('does not hop when the system prefers reduced motion', async () => {
  const request = vi.fn()
  vi.stubGlobal('requestAnimationFrame', request)
  vi.stubGlobal('matchMedia', () => ({ matches: true, addEventListener() {}, removeEventListener() {} }))
  try {
    const showing = (celebration: number) => (
      <I18nProvider initial="zh-TW"><Companion outfit={defaultOutfit} celebration={celebration} /></I18nProvider>
    )
    const { rerender } = render(showing(0))
    await screen.findByRole('slider')
    rerender(showing(1))
    expect(request).not.toHaveBeenCalled()
  } finally {
    vi.unstubAllGlobals()
  }
})

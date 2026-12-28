import { describe, expect, it } from 'vitest'
import { vistaShot } from './vista'

describe('the agora behind the account pages', () => {
  it('uses the shot of the still picture when the view has the same shape', () => {
    expect(vistaShot(1920, 1200)).toMatchObject({ px: expect.closeTo(4.9), py: 1.75, pz: expect.closeTo(1.5), fov: expect.closeTo(40), ox: expect.closeTo(0), oy: expect.closeTo(-0.065) })
  })

  it('crops a wide view from the top and a tall view around Socrates, like the picture', () => {
    const wide = vistaShot(1920, 900)
    expect(wide.fov).toBeLessThan(40)
    expect(wide.oy).toBeCloseTo((-0.065 * 1200 + 150) / 900)
    const tall = vistaShot(1000, 1000)
    expect(tall.fov).toBeCloseTo(40)
    expect(tall.ox).toBeCloseTo((600 * (0.5 - 0.72)) / 1000)
  })

  it('swings around the square without coming closer', () => {
    const away = ({ px, pz, tx, tz }: ReturnType<typeof vistaShot>) => Math.hypot(px - tx, pz - tz)
    const left = vistaShot(1440, 900, -2.6), rest = vistaShot(1440, 900)
    expect(left.px).not.toBeCloseTo(rest.px, 2)
    expect(away(left)).toBeCloseTo(away(rest))
  })
})

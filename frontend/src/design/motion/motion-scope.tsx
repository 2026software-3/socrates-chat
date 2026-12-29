import { Component, createRef, type ReactNode } from 'react'

const MOTION = 320
const EASE = 'cubic-bezier(.2, .7, .2, 1)'
const NUMBER = /-?\d+(?:\.\d+)?/g
const SHAPES = '[data-testid="radar-shape"], [data-testid="stance-point"], svg > path'
const SEGMENTS = '[data-vedute-segment]'
const ATTRIBUTES = ['points', 'd', 'cx', 'cy'] as const

type Shape = Map<string, string>
type Snapshot = { shapes: Map<Element, Shape>; segments: Map<string, number> } | null
type Props = { active: boolean; className?: string; children: ReactNode; 'data-enter'?: string }

const outline = (text: string) => text.replace(NUMBER, '#')
function restart(element: Element) {
  if (!(element instanceof SVGElement)) return
  element.style.animation = 'none'
  element.getBoundingClientRect()
  element.style.animation = ''
}
const attributesOf = (element: Element): Shape => new Map(ATTRIBUTES.flatMap((name) => {
  const value = element.getAttribute(name)
  return value === null ? [] : [[name, value] as const]
}))

/**
 * Moves the marks of a chart from what is on screen now to its new values.
 * Reading the screen (not the previous data) is what lets a second update start mid-way without jumping back.
 */
export class MotionScope extends Component<Props> {
  private root = createRef<HTMLDivElement>()
  private frame = 0
  /** What the last frame wrote and where it was heading, for marks React did not touch in a later update. */
  private moving = new Map<Element, { shown: Shape; target: Shape }>()

  componentDidMount() {
    this.prepare()
  }

  componentWillUnmount() {
    cancelAnimationFrame(this.frame)
  }

  getSnapshotBeforeUpdate(): Snapshot {
    const root = this.root.current
    if (!root) return null
    return {
      shapes: new Map(Array.from(root.querySelectorAll(SHAPES), (element) => [element, attributesOf(element)])),
      segments: new Map(Array.from(root.querySelectorAll<HTMLElement>(SEGMENTS), (element) =>
        [element.dataset.tone!, Number(getComputedStyle(element).flexGrow)])),
    }
  }

  componentDidUpdate(_props: Props, _state: unknown, before: Snapshot) {
    if (!before) return
    cancelAnimationFrame(this.frame)
    this.settle()
    this.prepare()
    if (!this.props.active) return
    this.moveSegments(before.segments)
    this.moveShapes(before.shapes)
  }

  /** What the first appearance needs from each mark: a unit length to draw along, and its place from left to right. */
  private prepare() {
    const root = this.root.current!
    root.querySelector('[data-testid="radar-shape"]')?.setAttribute('pathLength', '1')
    const bars = root.querySelectorAll<SVGGElement>('svg > g:not([aria-hidden])')
    bars.forEach((bar, i) => bar.style.setProperty('--at', String(i / bars.length)))
  }

  /** Put the real values back on marks that were still moving. */
  private settle() {
    for (const [element, { shown, target }] of this.moving) {
      for (const [name, value] of target) {
        if (element.getAttribute(name) === shown.get(name)) element.setAttribute(name, value)
      }
    }
    this.moving.clear()
  }

  private moveSegments(before: Map<string, number>) {
    const segments = Array.from(this.root.current!.querySelectorAll<HTMLElement>(SEGMENTS))
    if (before.size === 0 || segments.length === 0) return
    const from = segments.map((segment) => before.get(segment.dataset.tone!) ?? 0)
    // The share of a colour that is gone starts out in its neighbour, so the other boundaries stay put
    const tones = segments.map((segment) => segment.dataset.tone!)
    let neighbour = 0
    for (const [tone, share] of before) {
      const index = tones.indexOf(tone)
      if (index >= 0) neighbour = index
      else from[neighbour]! += share
    }
    segments.forEach((segment, i) => {
      for (const running of segment.getAnimations()) running.cancel()
      const to = Number(segment.style.flexGrow)
      if (Math.abs(from[i]! - to) < 0.01) return
      segment.animate([{ flexGrow: from[i] }, { flexGrow: to }], { duration: MOTION, easing: EASE })
    })
  }

  private moveShapes(before: Map<Element, Shape>) {
    const moves: { element: Element; name: string; to: string; from: number[]; until: number[] }[] = []
    for (const element of this.root.current!.querySelectorAll(SHAPES)) {
      const old = before.get(element)
      if (!old) continue
      const target = attributesOf(element)
      for (const [name, to] of target) {
        const start = old.get(name)
        if (start === undefined || start === to) continue
        if (outline(start) !== outline(to)) {
          // Another number of points: nothing to follow, so the line appears again
          restart(element)
          continue
        }
        moves.push({ element, name, to, from: (start.match(NUMBER) ?? []).map(Number), until: (to.match(NUMBER) ?? []).map(Number) })
        this.moving.set(element, { shown: new Map(target), target })
      }
    }
    if (moves.length === 0) return
    // An empty animation gives the eased progress, so the shapes use the same curve as the CSS marks
    const clock = this.root.current!.animate(null, { duration: MOTION, easing: EASE })
    const draw = () => {
      const progress = clock.effect?.getComputedTiming().progress
      if (progress === null || progress === undefined) {
        this.settle()
        return
      }
      for (const { element, name, to, from, until } of moves) {
        let i = 0
        const value = to.replace(NUMBER, () => {
          const next = from[i]! + (until[i]! - from[i]!) * progress
          i += 1
          return next.toFixed(1)
        })
        element.setAttribute(name, value)
        this.moving.get(element)!.shown.set(name, value)
      }
      this.frame = requestAnimationFrame(draw)
    }
    draw()
  }

  render() {
    const { active, className, children, 'data-enter': enter } = this.props
    return <div ref={this.root} data-motion={active ? '' : undefined} data-enter={enter} className={className}>{children}</div>
  }
}

/**
 * Every surface of the figure names one of these pigments, so a new part cannot leave its finish undefined.
 * `wash` is the watercolour, a custom property of tokens.css; `hatch` how densely shadows are engraved (0 = none) and `rim` the ink outline width.
 */
export type Pigment = {
  wash: string
  hatch: number
  rim: number
  /** Surfaces whose strokes follow something other than plain cloth. */
  cut?: 'skin' | 'hair' | 'lock' | 'stone' | 'straw'
  /** Colour token of the fret woven into the hem of a robe; also draws its pleats. */
  hem?: string
  opacity?: number
}

const definePigments = <Name extends string>(pigments: Record<Name, Pigment>) => pigments

export const pigments = definePigments({
  // Figure
  skin: { wash: 'companion-skin', hatch: 0.6, rim: 1, cut: 'skin' },
  innerEar: { wash: 'companion-inner-ear', hatch: 0.5, rim: 0 },
  blush: { wash: 'companion-blush', hatch: 0, rim: 0, opacity: 0.42 },
  hair: { wash: 'companion-hair', hatch: 0.5, rim: 0.78, cut: 'hair' },
  lock: { wash: 'companion-hair', hatch: 0.62, rim: 0.78, cut: 'lock' },
  eye: { wash: 'companion-eye', hatch: 0, rim: 0.75 },
  iris: { wash: 'companion-iris', hatch: 0.6, rim: 0.7 },
  ink: { wash: 'color-ink', hatch: 0, rim: 0 },
  softInk: { wash: 'color-ink-soft', hatch: 0, rim: 0 },
  crease: { wash: 'companion-crease', hatch: 0, rim: 0 },
  white: { wash: 'color-surface', hatch: 0, rim: 0 },

  // Cloth
  linen: { wash: 'companion-linen', hatch: 0.75, rim: 0.95 },
  linenSageHem: { wash: 'companion-linen', hatch: 0.75, rim: 0.95, hem: 'color-aerugo' },
  linenGoldHem: { wash: 'companion-linen', hatch: 0.75, rim: 0.95, hem: 'color-ochra-graphic' },
  shirt: { wash: 'companion-eye', hatch: 0.6, rim: 0.75 },
  lapel: { wash: 'companion-lapel', hatch: 0.7, rim: 0.75 },
  gauze: { wash: 'color-caeruleum-wash', hatch: 0.6, rim: 0.85 },
  sage: { wash: 'companion-sage', hatch: 0.9, rim: 1 },
  cinnabar: { wash: 'companion-cinnabar', hatch: 0.8, rim: 1 },
  cinnabarHem: { wash: 'companion-cinnabar', hatch: 0.8, rim: 1, hem: 'color-ochra-graphic' },
  fur: { wash: 'companion-hair', hatch: 0.45, rim: 0.78, cut: 'hair' },
  // Paint has no outline, so it reads as soaked into the cloth.
  paintRed: { wash: 'companion-cinnabar', hatch: 0.35, rim: 0 },
  paintBlue: { wash: 'color-caeruleum', hatch: 0.35, rim: 0 },
  paintYellow: { wash: 'color-ochra-graphic', hatch: 0.35, rim: 0 },
  paintGreen: { wash: 'companion-leaf', hatch: 0.35, rim: 0 },
  ivory: { wash: 'color-ochra-wash', hatch: 0, rim: 0 },

  // Leather, metal and other materials
  leather: { wash: 'companion-leather', hatch: 0.9, rim: 0.8 },
  strap: { wash: 'companion-strap', hatch: 0.8, rim: 0.75 },
  rubber: { wash: 'companion-rubber', hatch: 0.6, rim: 0.75 },
  navy: { wash: 'companion-navy', hatch: 0.9, rim: 1 },
  black: { wash: 'companion-black', hatch: 0.8, rim: 0.8 },
  glass: { wash: 'color-caeruleum', hatch: 1.1, rim: 1 },
  gold: { wash: 'color-ochra-graphic', hatch: 0.4, rim: 0.65 },
  bronze: { wash: 'companion-bronze', hatch: 0.7, rim: 0.6 },
  leaf: { wash: 'companion-leaf', hatch: 0.55, rim: 0.7 },
  olive: { wash: 'companion-olive', hatch: 0.4, rim: 0.6 },
  straw: { wash: 'companion-straw', hatch: 0.7, rim: 0.8, cut: 'straw' },
  stone: { wash: 'color-paper', hatch: 1, rim: 1, cut: 'stone' },
})
export type PigmentName = keyof typeof pigments

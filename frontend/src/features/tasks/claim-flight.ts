type Point = { x: number; y: number }
export type ClaimFlight = { coinsFrom: Point; coinsTo: Point }

function centre(element: Element): Point {
  const box = element.getBoundingClientRect()
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 }
}

/** Measures the flight while the pressed button is still on the page. */
export function planClaimFlight(button: Element): ClaimFlight {
  const coinsFrom = centre(button)
  // Only one balance is visible at a time: in the top bar, or on the page on small screens.
  const balance = [...document.querySelectorAll('.vedute-points-balance')].find((element) => element.getClientRects().length > 0)
  const target = balance ? centre(balance) : { x: coinsFrom.x, y: 0 }
  return {
    coinsFrom,
    // A balance scrolled out of view still pulls the coins to the top edge.
    coinsTo: { x: target.x, y: Math.max(target.y, 0) },
  }
}

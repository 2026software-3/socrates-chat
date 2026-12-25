// 足跡變成登入線：紅粉筆線從畫面上的任一點走到正在填的欄位底下。提案九、十共用（提案七是最早的版本）。
/** start() 給線的前段（畫面座標 [[x, y], …]），之後接到帳號、密碼欄位；side：'left' 從欄位左邊進，'right' 從右邊進 */
export function fieldLine(pen, { start, side }) {
  const px = pen.getContext('2d'), small = () => innerWidth < 760, reach = { k: 0 }; let pts = [], mid = 0.7, stamp = ''
  const rules = () => [...document.querySelectorAll('.field .rule')].map((e) => { let x = 0, y = 0, n = e; while (n && n !== document.body) { x += n.offsetLeft; y += n.offsetTop; n = n.offsetParent } return { x, y: y - document.querySelector('.login-wrap').scrollTop, w: e.offsetWidth } })
  const lay = () => {
    const [p, w] = rules(), left = side() === 'left', a = start(), m = small() ? 14 : 26
    const up = a.at(-1)[1] > p.y ? 1 : -1, F = left ? [[p.x - m * 2.6, p.y + m * up], [p.x - 8, p.y + 1], [p.x + p.w * 0.5, p.y], [p.x + p.w, p.y], [p.x + p.w + m, p.y + (w.y - p.y) * 0.4], [w.x + w.w, w.y], [w.x + w.w * 0.5, w.y + 1], [w.x, w.y]]
      : [[p.x + p.w + m, p.y - m], [p.x + p.w, p.y], [p.x + p.w * 0.5, p.y + 1], [p.x, p.y], [p.x - m, p.y + (w.y - p.y) * 0.4], [w.x, w.y], [w.x + w.w * 0.5, w.y + 1], [w.x + w.w, w.y]]
    const P = [...a, ...F], end = a.length + 3, out = [], at = (i) => P[Math.max(0, Math.min(P.length - 1, i))]
    for (let i = 0; i < P.length - 1; i++) { const [A, B, C, D] = [at(i - 1), at(i), at(i + 1), at(i + 2)], n = Math.max(4, Math.ceil(Math.hypot(C[0] - B[0], C[1] - B[1]) / 5)), flat = Math.abs(B[1] - C[1]) < 2
      if (i === end) mid = out.length
      for (let k = 0; k < n; k++) { const t = k / n, z = (j) => 0.5 * (2 * B[j] + (C[j] - A[j]) * t + (2 * A[j] - 5 * B[j] + 4 * C[j] - D[j]) * t * t + (3 * B[j] - A[j] - 3 * C[j] + D[j]) * t * t * t); out.push([z(0), flat ? B[1] + (C[1] - B[1]) * t : z(1)]) } }
    mid /= out.length; pts = out
  }
  /** k：畫到幾成；on：濃度 */
  return (k, on = 1) => {
    const W = innerWidth, H = innerHeight, d = Math.min(devicePixelRatio, 2)
    if (pen.width !== Math.round(W * d) || pen.height !== Math.round(H * d)) { pen.width = Math.round(W * d); pen.height = Math.round(H * d); stamp = '' }
    if (k <= 0 || on <= 0) { if (stamp) { px.setTransform(1, 0, 0, 1, 0, 0); px.clearRect(0, 0, pen.width, pen.height); stamp = '' } return }
    lay(); const want = document.activeElement?.id === 'pwd' ? 1 : mid; reach.k += (want - reach.k) * 0.13; if (Math.abs(want - reach.k) < 0.002) reach.k = want
    const end = k * reach.k * (pts.length - 1), key = [end.toFixed(1), on.toFixed(2), pts[0].map(Math.round), pts.at(-1).map(Math.round)].join(); if (key === stamp) return; stamp = key
    px.setTransform(d, 0, 0, d, 0, 0); px.clearRect(0, 0, W, H); px.globalAlpha = on; px.strokeStyle = '#A9442B'; px.lineCap = 'round'
    for (let i = 0; i < end; i++) { const n = 0.78 + 0.3 * Math.sin(i * 0.9) * Math.sin(i * 0.37); px.lineWidth = 3 * n * (small() ? 0.8 : 1); const a = pts[i], b = pts[i + 1]; px.beginPath(); px.moveTo(a[0], a[1]); px.lineTo(b[0], b[1]); px.stroke() }
    px.globalCompositeOperation = 'destination-out'; px.globalAlpha = 0.5; for (let i = 0; i < end; i++) { const r = Math.sin(i * 12.9898) * 43758.5453, u = r - Math.floor(r); if (u > 0.55) px.fillRect(pts[i][0] + u * 4 - 2, pts[i][1] + ((u * 37) % 1) * 5 - 2.5, 1.2, 1.2) } px.globalCompositeOperation = 'source-over'
  }
}

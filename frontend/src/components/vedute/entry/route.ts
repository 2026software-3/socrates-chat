import { CatmullRomCurve3, Vector3 } from 'three'
import { PLAN, road } from './plan'

/** 他走的路（平面圖座標）：地上的紅粉筆和走在上面的人用同一條 */
export function createRoute() {
  const curve = new CatmullRomCurve3(road.map(([x, y]) => new Vector3(x, y, 0)), false, 'centripetal')
  curve.arcLengthDivisions = 600
  const points = curve.getSpacedPoints(600)
  return {
    at: (part: number) => curve.getPointAt(Math.min(1, Math.max(0, part))),
    /** 平面圖上這一點附近，是路的第幾成 */
    near(x: number, y: number) {
      const distances = points.map((point) => Math.hypot(point.x - x, point.y - y))
      return distances.indexOf(Math.min(...distances)) / 600
    },
    /** 寫進地面貼圖的綠（走到第幾成）與藍（筆跡）；紅是平面圖 */
    paint(context: CanvasRenderingContext2D, scale: number) {
      const layer = document.createElement('canvas')
      layer.width = PLAN.width * scale
      layer.height = PLAN.height * scale
      const pen = layer.getContext('2d')!
      pen.scale(scale, scale)
      pen.lineCap = 'round'
      const hex = (value: number) => Math.round(value).toString(16).padStart(2, '0')
      const line = (width: (i: number) => number, blue: string) => {
        for (let i = 0; i < 600; i++) {
          const from = points[i]!, to = points[i + 1]!
          pen.lineWidth = width(i)
          pen.strokeStyle = `#00${hex((i / 600) * 250 + 2)}${blue}`
          pen.beginPath()
          pen.moveTo(from.x, from.y)
          pen.lineTo(to.x, to.y)
          pen.stroke()
        }
      }
      line(() => 4.6, '00') // 先鋪寬一點的底，筆跡邊緣取樣時才讀得到走了幾成
      line((i) => 1.1 * (0.8 + 0.35 * Math.sin(i * 0.7) * Math.sin(i * 0.23)), 'ff')
      context.save()
      context.globalCompositeOperation = 'multiply'
      context.fillStyle = 'red'
      context.fillRect(0, 0, layer.width, layer.height)
      context.globalCompositeOperation = 'lighter'
      context.drawImage(layer, 0, 0)
      context.restore()
    },
  }
}
export type Route = ReturnType<typeof createRoute>

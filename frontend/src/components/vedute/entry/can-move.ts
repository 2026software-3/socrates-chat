/** 開啟減少動態、沒有 WebGL 2，或只能用 CPU 算圖（一秒畫不到幾格）：改用靜態版 */
export function canMove() {
  if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return false
  try {
    const context = document.createElement('canvas').getContext('webgl2', { failIfMajorPerformanceCaveat: true })
    if (!context) return false
    // 瀏覽器不一定把軟體算圖當成效能不足，所以再看繪圖裝置的名稱
    const info = context.getExtension('WEBGL_debug_renderer_info')
    const renderer = String(context.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : context.RENDERER))
    context.getExtension('WEBGL_lose_context')?.loseContext()
    return !/swiftshader|llvmpipe|softpipe|software|basic render/i.test(renderer)
  } catch {
    return false
  }
}

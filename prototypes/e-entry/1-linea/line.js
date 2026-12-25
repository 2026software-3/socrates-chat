// 一條阿基米德螺旋線：全螢幕 shader 算出每個像素離線多遠，再由臉的明暗決定線有多粗
// （Claude Mellan 1649 年只用一條螺旋線刻出一張臉，是這個做法的來源）。
// 文字與線頭畫在上層的 2D canvas，和 shader 用同一套螺旋公式，所以字會坐在線上。
import * as THREE from 'three'

const TAU = Math.PI * 2
const FACE = 640
const PAPER = [0xe8, 0xe1, 0xcf], INK = [0x1f, 0x1a, 0x16], CHALK = [0xa9, 0x44, 0x2b]
const mix = (a, b, t) => a.map((x, i) => x + (b[i] - x) * t)

async function loadBust() {
  const buf = await (await fetch('../assets/socrates.bin')).arrayBuffer()
  const [nv, ni] = new Uint32Array(buf, 0, 4)
  const q = new Uint16Array(buf, 16, nv * 3)
  const pos = new Float32Array(nv * 3)
  for (let i = 0; i < nv; i++) { // 掃描檔是 z 朝上，轉成 y 朝上
    pos[i * 3] = q[i * 3] / 65535; pos[i * 3 + 1] = q[i * 3 + 2] / 65535; pos[i * 3 + 2] = -q[i * 3 + 1] / 65535
  }
  const geo = new THREE.BufferGeometry()
  geo.setAttribute('position', new THREE.BufferAttribute(pos, 3))
  geo.setIndex(new THREE.BufferAttribute(new Uint16Array(buf, 16 + nv * 6, ni), 1))
  geo.setAttribute('ao', new THREE.BufferAttribute(new Uint8Array(buf, 16 + nv * 6 + ni * 2, nv), 1, true))
  geo.computeVertexNormals(); geo.computeBoundingBox()
  return geo
}

const BUST_VS = `attribute float ao; varying vec3 vN; varying float vA; varying float vY;
void main(){ vN = mat3(modelMatrix) * normal; vA = ao; vY = position.y; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.); }`
const BUST_FS = `varying vec3 vN; varying float vA; varying float vY; uniform vec3 uLight;
void main(){
  vec3 n = normalize(vN);
  float key = max(dot(n, normalize(uLight)) * .82 + .18, 0.);
  float rim = max(dot(n, normalize(vec3(.9, .1, .1))), 0.) * .22;
  float lum = (key * .92 + rim + .04) * mix(.32, 1.06, pow(vA, 1.5));
  gl_FragColor = vec4(clamp((1. - lum) * 1.12 - .03, 0., 1.), smoothstep(-.60, -.36, vY), 0., 1.);
}`

const LINE_FS = `precision highp float;
uniform vec2 uC, uA, uEdge;
uniform float uH, uP, uGf, uGi, uF, uS, uFaceSize, uFaceAmt, uLod, uW, uMin, uDot, uFinger, uFill, uFR, uFlat, uKeep, uWave, uT, uDpr, uExit;
uniform vec3 uLine, uGround; uniform sampler2D uFace;
const float TAU = 6.28318530718;
float hash(vec2 p){ p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
float noise(vec2 p){ vec2 i = floor(p), f = fract(p); f = f*f*(3.-2.*f);
  return mix(mix(hash(i), hash(i+vec2(1,0)), f.x), mix(hash(i+vec2(0,1)), hash(i+vec2(1,1)), f.x), f.y); }
void main(){
  vec2 p = vec2(gl_FragCoord.x, uH - gl_FragCoord.y);
  vec2 d = p - uC, e = d;
  if (uFinger > 0.) { // 斗形指紋：核心略窄，下緣的紋路攤平
    vec2 n = d / uFR; float low = smoothstep(.12, 1.15, n.y);
    vec2 g = vec2(n.x * mix(1.24, .34, low), n.y * mix(1., 1.1, low));
    g += .05 * vec2(noise(n*2.1+3.)-.5, noise(n*2.1+9.)-.5);
    g.y += .10 * n.x * n.x * (1.-low) - .04 * n.x;
    e = mix(d, g * uFR, uFinger);
  }
  float r = length(e), rA = length(uA - uC);
  float th = fract(atan(-e.x, e.y) / TAU);
  // 以錨點為基準算半徑差：圓心拉到幾十萬像素外時，32 位元仍然準
  float rr = dot((e + uC) - uA, e + (uA - uC)) / (r + rA);
  float ph = rr / uP - th + uGf + uWave * sin(th * TAU * 3. + uT * .9 + r / uP * .35);
  float k = floor(ph + .5);
  float turn = k + uGi + th + uF;
  float grad = uFinger > 0. ? clamp(length(vec2(dFdx(rr), dFdy(rr))), .3, 3.) : 1.;
  float dist = abs(ph - k) * uP / grad;
  float hp = .5 * uP / grad;

  float w = uW;
  if (uFaceAmt > 0.) { // 在線的中心取樣，線的邊緣才會平滑
    vec2 q = p - normalize(d + 1e-4) * (ph - k) * uP;
    vec2 f = (q - uC) / uFaceSize; f = vec2(.5 + f.x, .5 - f.y);
    vec4 t = textureLod(uFace, clamp(f, 0., 1.), uLod);
    float inb = step(0., f.x) * step(f.x, 1.) * step(0., f.y) * step(f.y, 1.);
    w = mix(uW, mix(.07, .92, t.r), t.g * inb * uFaceAmt);
  }
  float vis = smoothstep(uS, uS - .02, turn) * step(0., turn);
  vis *= 1. - smoothstep(uEdge.x, uEdge.y, r);

  if (uFinger > 0. || uFill > 0.) { // 紙色的線變粗，剩下的縫就是紋路
    vec2 n = d / uFR;
    float grain = noise(p / uDpr * .16) * .6 + noise(p / uDpr * .5) * .4;
    float broken = smoothstep(.62, .8, noise(n * vec2(11., 15.) + 3.));
    float ridge = .44 + .2 * (noise(n * 4. + 7.) - .4) + .22 * smoothstep(.55, .9, grain) + .5 * broken * smoothstep(.35, .95, length(n));
    float m = pow(pow(abs(n.x) / .74, 2.3) + pow(abs(n.y + .04) / 1.02, 2.3), 1. / 2.3);
    m += .07 * (noise(n * 5.) - .5) + .10 * (noise(p / uDpr * .11) - .5);
    float open = mix(4.5, 1., uFill);
    ridge += 1.1 * smoothstep(open - .13, open + .03, m);
    w = mix(w, ridge, max(uFinger, uFill));
    vis = mix(vis, 1., smoothstep(0., .5, uFinger));
  }
  float hw = max(hp * w, uMin * uDpr * .5 * step(.0001, w));
  float a = clamp(hw - dist + .5, 0., 1.) * vis;

  if (uFlat > 0.) { // 拉直後：線是紙，縫是墨。最後只留兩條縫
    float gi = floor(ph + 1e-4);
    float gd = abs(ph - gi - .5) * uP;
    float gw = mix(max(hp * .1, .6 * uDpr), .75 * uDpr, uKeep);
    float ga = clamp(gw - gd + .5, 0., 1.);
    ga *= mix(1., step(-2.5, gi) * step(gi, -.5), uKeep);
    a = mix(a, 1. - ga, smoothstep(.45, .8, uFlat));
  }
  a = max(a, clamp(uDot - length(d) + .5, 0., 1.));
  vec3 c = mix(uGround, uLine, a);
  float fibre = noise(p / uDpr * vec2(.9, .12)) * .5 + noise(p / uDpr * vec2(.05, .7) + 31.) * .5;
  c += (fibre - .5) * .022 + (hash(p) - .5) * .012;
  if (uExit > 0.) { // 登入成功：從兩條線之間亮開，接到內頁的白底
    float mid = abs(p.y - (uA.y + uP * .5));
    c = mix(c, vec3(1.), clamp(uExit * uExit * (uH + 200.) - mid + .5, 0., 1.));
  }
  gl_FragColor = vec4(c, 1.);
}`

export async function createLine(glCanvas, inkCanvas, { TALK, S0, RIDGES }) {
  const renderer = new THREE.WebGLRenderer({ canvas: glCanvas, antialias: false, alpha: false, powerPreference: 'high-performance' })
  const ctx = inkCanvas.getContext('2d')

  // 蘇格拉底胸像：先畫成一張「暗度」小圖
  const geo = await loadBust()
  const b = geo.boundingBox
  geo.translate(-(b.min.x + b.max.x) / 2, -0.735, -(b.min.z + b.max.z) / 2)
  const light = new THREE.Vector3()
  const bust = new THREE.Mesh(geo, new THREE.ShaderMaterial({ uniforms: { uLight: { value: light } }, vertexShader: BUST_VS, fragmentShader: BUST_FS }))
  const faceScene = new THREE.Scene(); faceScene.add(bust)
  const faceCam = new THREE.PerspectiveCamera(21, 1, 0.1, 10); faceCam.position.set(0, 0, 2.5)
  const faceRT = new THREE.WebGLRenderTarget(FACE, FACE, { generateMipmaps: true, minFilter: THREE.LinearMipmapLinearFilter, magFilter: THREE.LinearFilter, samples: 4 })

  const u = Object.fromEntries(Object.entries({
    uC: new THREE.Vector2(), uA: new THREE.Vector2(), uEdge: new THREE.Vector2(1, 2), uLine: new THREE.Color(), uGround: new THREE.Color(), uFace: faceRT.texture,
    uH: 0, uP: 8, uGf: 0, uGi: 0, uF: 0, uS: 0, uFaceSize: 1, uFaceAmt: 1, uLod: 0, uW: 0.05, uMin: 0.5, uDot: 0, uFinger: 0, uFill: 0, uFR: 300,
    uFlat: 0, uKeep: 0, uWave: 0, uT: 0, uDpr: 1, uExit: 0,
  }).map(([k, value]) => [k, { value }]))
  const tri = new THREE.BufferGeometry()
  tri.setAttribute('position', new THREE.BufferAttribute(new Float32Array([-1, -1, 0, 3, -1, 0, -1, 3, 0]), 3))
  const quad = new THREE.Mesh(tri, new THREE.ShaderMaterial({ uniforms: u, depthTest: false, depthWrite: false, vertexShader: 'void main(){ gl_Position = vec4(position.xy, 0., 1.); }', fragmentShader: LINE_FS }))
  quad.frustumCulled = false
  const scene = new THREE.Scene(); scene.add(quad)
  const cam = new THREE.Camera()

  let D = 1, W = 0, H = 0
  const resize = (w, h) => {
    W = w; H = h; D = Math.min(devicePixelRatio || 1, 2)
    renderer.setPixelRatio(D); renderer.setSize(w, h, false)
    inkCanvas.width = w * D; inkCanvas.height = h * D
  }
  resize(innerWidth, innerHeight)

  const talk = TALK.map(([who, text]) => ({ who, list: [...text] }))
  // 每個字先畫成小圖，捲動時只搬圖，不重新描字（手機上差很多）
  let sprites = null, spritePx = 0
  const makeSprites = (px) => {
    spritePx = px; const box = Math.ceil(px * 1.5 * D)
    sprites = talk.map(({ who, list }) => list.map((ch) => {
      const c = document.createElement('canvas'); c.width = c.height = box
      const g = c.getContext('2d'); g.scale(D, D); g.textAlign = 'center'; g.textBaseline = 'alphabetic'
      g.font = `${who === 'q' ? 700 : 400} ${px}px "Entry Han", "Noto Serif TC", serif`
      g.fillStyle = who === 'q' ? '#E58463' : '#F3EEE1'
      g.fillText(ch, px * 0.75, px * 1.15); return c
    }))
  }
  document.fonts.load('700 30px "Entry Han"', '勇').then(() => { sprites = null })
  let flowT = 0, last = 0

  function render({ v, L, time, pointer, anchor }) {
    flowT += (time - last) * 0.085 * v.flow; last = time
    const flat = v.flat > 0 && anchor
    const talking = v.inv === 1 && v.text > 0

    // 對話段：線頭永遠停在同一個半徑，鏡頭以繞圈的速度往後退
    let pitch = v.pitch, cx = v.cx, cy = v.cy, A = { x: cx, y: cy - 1 }
    if (talking) pitch = Math.min(L.focus / Math.max(S0, v.turns), v.pitch)
    // 拉直：圓心依對數距離往下掉到很遠，弧線自然變成直線
    if (flat) {
      cx = v.cx + (anchor.x - v.cx) * Math.min(1, v.flat * 1.4)
      cy = v.cy + (anchor.y - v.cy) * v.flat + Math.pow(10, 2 + v.flat * 3.6) - 100
      pitch = Math.exp(Math.log(v.pitch) * (1 - v.flat) + Math.log(anchor.gap) * v.flat)
      A = anchor
    }
    const F = v.flow ? flowT % 1 : 0
    let G = Math.hypot(A.x - cx, A.y - cy) / pitch - F
    if (flat) G += (Math.floor(G) + 1 - G) * Math.min(1, v.flat * 1.6) // 錨點落在縫的中心：圓心正上方 th=.5，相位要剛好是 .5
    const Gi = Math.floor(G)

    u.uC.value.set(cx * D, cy * D); u.uA.value.set(A.x * D, A.y * D); u.uH.value = H * D
    u.uP.value = pitch * D; u.uGf.value = G - Gi; u.uGi.value = Gi; u.uF.value = F
    u.uS.value = flat || v.turns >= 59 ? (v.inv ? 1e7 : v.turns) : v.turns
    const size = L.faceTurns * pitch
    u.uFaceSize.value = size * D
    u.uFaceAmt.value = v.inv ? 0 : v.face * Math.min(1, Math.max(0, (90 - pitch) / 60))
    u.uLod.value = Math.max(0, Math.log2((FACE / L.faceTurns) * 0.42))
    u.uW.value = v.w; u.uMin.value = v.minPx
    const er = L.heroTurns * pitch, far = (1 - v.edge) * 9
    if (v.inv) u.uEdge.value.set(1e8, 1.1e8); else u.uEdge.value.set(er * (0.62 + far) * D, er * (1.02 + far) * D)
    u.uDot.value = v.dot * D; u.uFinger.value = v.finger; u.uFill.value = v.fill; u.uFR.value = pitch * RIDGES * D
    u.uFlat.value = flat ? v.flat : 0; u.uKeep.value = v.keep; u.uT.value = time; u.uDpr.value = D; u.uExit.value = v.exit
    const wave = v.inv && !flat ? 0.03 * (1 - v.finger) : 0
    u.uWave.value = wave
    const lineC = v.inv ? PAPER : INK, ground = v.inv ? mix(INK, CHALK, v.tone) : PAPER
    u.uLine.value.setRGB(...lineC.map((x) => x / 255)); u.uGround.value.setRGB(...ground.map((x) => x / 255))

    if (u.uFaceAmt.value > 0) {
      bust.rotation.y = v.yaw + pointer.x * 0.16 + Math.sin(time * 0.35) * 0.035
      bust.rotation.x = pointer.y * 0.07
      const a = time * 0.22 + pointer.x * 0.9
      light.set(-0.62 + Math.sin(a) * 0.35, 0.62 - pointer.y * 0.3, 0.62 + Math.cos(a) * 0.12)
      renderer.setRenderTarget(faceRT); renderer.setClearColor(0, 0); renderer.clear(); renderer.render(faceScene, faceCam)
      renderer.setRenderTarget(null)
    }
    renderer.render(scene, cam)

    // 文字與線頭
    ctx.setTransform(D, 0, 0, D, 0, 0); ctx.clearRect(0, 0, W, H)
    const at = (s) => {
      const a = (s - Math.floor(s)) * TAU, r = (s - wave * Math.sin(a * 3 + time * 0.9 + s * 0.35)) * pitch
      return { x: cx - Math.sin(a) * r, y: cy + Math.cos(a) * r, a }
    }
    if (!sprites || spritePx !== L.font) makeSprites(L.font)
    if (talking) {
      talk.forEach(({ list }, i) => {
        const r0 = (S0 + i) * pitch, near = Math.min(1, r0 / L.focus), px = L.font * near
        if (px < 5) return
        const step = (px * 1.12) / (r0 * TAU), from = S0 + i - ((list.length - 1) / 2) * step
        list.forEach((_, j) => {
          const s = from + j * step, on = Math.min(1, Math.max(0, (v.turns - s) / (step * 2.2)))
          if (!on) return
          const p = at(s)
          ctx.save(); ctx.translate(p.x, p.y); ctx.rotate(p.a + Math.PI)
          ctx.globalAlpha = on * (0.42 + 0.58 * near ** 2.2) * v.text * Math.min(1, (px - 5) / 5)
          ctx.drawImage(sprites[i][j], -px * 0.75, -px * (1.47 + (1 - on) * 0.3), px * 1.5, px * 1.5); ctx.restore()
        })
      })
    }
    // 線頭：一直在走的那個紅點，就是下一個問題
    const seeding = v.inv === 1 && v.fill < 0.02 && v.turns < 20
    if (seeding || (v.inv === 0 && v.dot === 0 && v.edge > 0.98)) {
      let p = { x: cx, y: cy }, rad = L.s ? 5 : 6.5
      if (seeding) { if (v.turns > 0.02) p = at(v.turns); rad *= 1.15 + 0.12 * Math.sin(time * 2.6); ctx.globalAlpha = Math.max(0, 1 - v.finger * 4) }
      else { const s = v.turns * (v.turns >= L.heroTurns ? 0.86 : 1), a = (s - F) * TAU, r = s * pitch; p = { x: cx - Math.sin(a) * r, y: cy + Math.cos(a) * r } }
      ctx.fillStyle = v.inv ? '#E2694A' : '#A9442B'
      ctx.beginPath(); ctx.arc(p.x, p.y, rad, 0, TAU); ctx.fill(); ctx.globalAlpha = 1
    }
  }
  return { render, resize }
}

// 迷宮場景：白牆、紙地、一盞會移動的斜光、一條紅線。整座迷宮合併成少數幾個 mesh。
import * as THREE from 'three'
import { buildPath, buildWalls, sampler, N } from './maze.js'

const PAPER = '#F2EDE3'
const RED = '#A9442B'
const THICK = 0.17
const WALL = new THREE.Color('#FBF8F1'), FLOOR = new THREE.Color('#F1EBDF')
const smooth = (a, b, x) => { const t = Math.max(0, Math.min(1, (x - a) / (b - a))); return t * t * (3 - 2 * t) }

const QUESTIONS = [ // 直書：每個元素一行，由右至左
  { cols: ['他對你好，', '是因為你，', '還是因為', '有好處？'], pos: [-N - 0.5 + THICK / 2 + 0.002, N], rot: Math.PI / 2 },
  { cols: ['真心，', '你怎麼', '看得出來？'], pos: [-N, -0.5 + THICK / 2 + 0.002], rot: 0 },
  { cols: ['那你對他，', '也是', '這樣嗎？'], pos: [-N + 1, N - 0.5 - THICK / 2 - 0.002], rot: Math.PI },
]

export async function createScene(canvas, threadCanvas) {
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: true, powerPreference: 'high-performance' })
  renderer.shadowMap.enabled = true
  renderer.shadowMap.type = THREE.PCFShadowMap
  const ctx = threadCanvas.getContext('2d')
  const scene = new THREE.Scene()
  scene.background = new THREE.Color(PAPER)
  scene.fog = new THREE.Fog(PAPER, 60, 120)
  const camera = new THREE.PerspectiveCamera(30, 1, 0.05, 160)

  const path = buildPath(), walls = buildWalls(path), P = sampler(path), LEN = path.length - 1

  const rise = { value: 1 }, aoMap = { value: null }
  // 紙的纖維與牆腳的暗部，直接加在標準材質裡
  const grain = (mat, wall) => {
    mat.onBeforeCompile = (s) => {
      s.uniforms.uAo = aoMap
      s.uniforms.uRise = rise
      s.vertexShader = s.vertexShader.replace('#include <common>', '#include <common>\nvarying vec3 vW;').replace('#include <project_vertex>', '#include <project_vertex>\nvW = (modelMatrix * vec4(transformed, 1.)).xyz;')
      s.fragmentShader = s.fragmentShader.replace('#include <common>', `#include <common>
        varying vec3 vW; uniform float uRise; uniform sampler2D uAo;
        float h1(vec3 p){ p = fract(p * .3183099 + .1); p *= 17.; return fract(p.x * p.y * p.z * (p.x + p.y + p.z)); }
        float n1(vec3 x){ vec3 i = floor(x), f = fract(x); f = f*f*(3.-2.*f);
          return mix(mix(mix(h1(i), h1(i+vec3(1,0,0)), f.x), mix(h1(i+vec3(0,1,0)), h1(i+vec3(1,1,0)), f.x), f.y),
                     mix(mix(h1(i+vec3(0,0,1)), h1(i+vec3(1,0,1)), f.x), mix(h1(i+vec3(0,1,1)), h1(i+vec3(1,1,1)), f.x), f.y), f.z); }`)
        .replace('#include <color_fragment>', `#include <color_fragment>
        float g = n1(vW * vec3(46., 90., 46.)) * .6 + n1(vW * 190.) * .4;
        diffuseColor.rgb *= 1. + (g - .5) * .05;
        ${wall ? 'diffuseColor.rgb *= mix(.74, 1., smoothstep(0., .55, vW.y + (1. - smoothstep(.1, .9, uRise)) * .4));' : 'vec2 q = vec2(vW.x, -vW.z) / 20. + .5; if (all(greaterThan(q, vec2(0.))) && all(lessThan(q, vec2(1.)))) diffuseColor.rgb *= mix(vec3(1.), texture2D(uAo, q).rgb, smoothstep(0., .14, uRise));'}`)
    }
    return mat
  }

  // 牆
  const geos = walls.map(({ x, y, w, d }) => { const g = new THREE.BoxGeometry(w + THICK, 1, d + THICK); g.translate(x, 0.5, -y); return g })
  const wallMesh = new THREE.Mesh(merge(geos), grain(new THREE.MeshLambertMaterial({ color: '#FBF8F1' }), true))
  wallMesh.castShadow = wallMesh.receiveShadow = true
  scene.add(wallMesh)

  // 地面，牆腳接觸陰影先畫成貼圖
  const ao = document.createElement('canvas'); ao.width = ao.height = 1024
  const g2 = ao.getContext('2d'), u = 1024 / 20
  g2.fillStyle = '#fff'; g2.fillRect(0, 0, 1024, 1024); g2.filter = 'blur(9px)'; g2.fillStyle = 'rgba(120,96,74,.5)'
  for (const { x, y, w, d } of walls) g2.fillRect((x - (w + THICK) / 2 + 10) * u, (-y - (d + THICK) / 2 + 10) * u, (w + THICK) * u, (d + THICK) * u)
  const aoTex = new THREE.CanvasTexture(ao); aoTex.colorSpace = THREE.SRGBColorSpace; aoTex.anisotropy = 8; aoMap.value = aoTex
  const base = new THREE.Mesh(new THREE.PlaneGeometry(260, 260), grain(new THREE.MeshLambertMaterial({ color: '#F1EBDF' })))
  base.rotation.x = -Math.PI / 2; base.receiveShadow = true; scene.add(base)
  // 光
  const sun = new THREE.DirectionalLight('#FFF1DD', 1.75)
  sun.castShadow = true
  const cam = sun.shadow.camera; cam.left = cam.bottom = -12; cam.right = cam.top = 12; cam.near = 1; cam.far = 60
  sun.shadow.bias = -0.0004; sun.shadow.normalBias = 0; sun.shadow.radius = 4
  scene.add(sun, sun.target)
  scene.add(new THREE.HemisphereLight('#F7F6F6', '#E9D8C4', 2.3))

  // 紅線：一根沿著路徑的細管，走到哪、畫到哪
  const STEPS = 10, pts = []
  for (let i = 0; i <= LEN * STEPS; i++) { const [x, z] = P(i / STEPS), s = i / STEPS; pts.push(new THREE.Vector3(x + Math.sin(s * 1.7) * 0.05, 0.03, z + Math.cos(s * 1.3) * 0.05)) }
  const thread = new THREE.Mesh(tube(pts, 0, 6), new THREE.MeshLambertMaterial({ color: RED }))
  const threadR = { value: 0.03 }
  thread.material.onBeforeCompile = (s) => { s.uniforms.uR = threadR; s.vertexShader = s.vertexShader.replace('#include <common>', '#include <common>\nuniform float uR;').replace('#include <begin_vertex>', 'vec3 transformed = position + normal * uR;') }
  thread.frustumCulled = false; scene.add(thread)
  const perStep = 6 * 6
  // 線球
  const ball = new THREE.Mesh(new THREE.SphereGeometry(1, 40, 28), new THREE.MeshLambertMaterial({ map: yarn() }))
  ball.castShadow = true; scene.add(ball)

  // 牆上的提問
  await document.fonts.load('600 60px "Entry Han"', '真心').catch(() => {})
  const signs = QUESTIONS.map(({ cols, pos, rot }) => {
    const m = new THREE.Mesh(new THREE.PlaneGeometry(0.8, 1.2), new THREE.MeshBasicMaterial({ map: inscription(cols), transparent: true, depthWrite: false, fog: true }))
    m.position.set(pos[0], 0.62, pos[1]); m.rotation.y = rot; scene.add(m); return m
  })

  let W = 0, H = 0, D = 1
  const resize = (w, h) => {
    W = w; H = h; const small = w < 760
    D = Math.min(devicePixelRatio || 1, small ? 1.75 : 2)
    renderer.setPixelRatio(D); renderer.setSize(w, h, false)
    const s = small ? 1024 : 2048
    if (sun.shadow.mapSize.x !== s) { sun.shadow.mapSize.set(s, s); sun.shadow.map?.dispose(); sun.shadow.map = null }
    threadCanvas.width = w * D; threadCanvas.height = h * D
    camera.aspect = w / h; camera.updateProjectionMatrix()
  }
  resize(innerWidth, innerHeight)

  const intro = { sweep: 0 }
  const A = new THREE.Vector3(), B = new THREE.Vector3(), T = new THREE.Vector3(), qa = new THREE.Quaternion(), qb = new THREE.Quaternion(), M = new THREE.Matrix4(), UP = new THREE.Vector3(0, 1, 0)
  const avg = (t, span, out) => { out.set(0, 0, 0); for (let i = -3; i <= 3; i++) { const [x, z] = P(t + (i / 3) * span); out.x += x / 7; out.z += z / 7 } return out }

  function render({ v, time, pointer, small, doorHalf }) {
    rise.value = v.rise
    wallMesh.scale.y = v.rise
    wallMesh.material.color.lerpColors(WALL, FLOOR, smooth(0, 1, v.sink))
    const walk = Math.min(LEN, v.walk + (v.dive < 0.01 && v.view === 0 ? Math.sin(time * 0.7) * 0.12 : 0))

    // 光：開場由低角度掃入，之後像一天的日照慢慢移動
    const az = -2.2 + v.light * 1.25 + Math.sin(time * 0.12) * 0.12 - intro.sweep * 1.3 + pointer.x * 0.12
    const el = 0.62 + v.light * 0.22 - intro.sweep * 0.42
    sun.position.set(Math.cos(az) * Math.cos(el) * 26, Math.sin(el) * 26, Math.sin(az) * Math.cos(el) * 26)

    // 線與線球
    thread.geometry.setDrawRange(0, Math.floor(walk * STEPS) * perStep)
    const [bx, bz] = P(walk), radius = (0.2 - 0.07 * v.dive) * Math.max(0, 1 - walk / LEN) ** 0.5
    ball.visible = radius > 0.02; ball.scale.setScalar(Math.max(radius, 0.001)); ball.position.set(bx, radius, bz)
    const [nx, nz] = P(walk + 0.2); T.set(nz - bz, 0, -(nx - bx)).normalize()
    if (T.lengthSq() > 0) ball.quaternion.setFromAxisAngle(T, walk / 0.2)

    threadR.value = 0.032 - 0.021 * v.dive
    // 鏡頭一：俯瞰。用偏移讓迷宮停在畫面一側
    const span = small ? 19 : 17.5, fov = 26
    const dist = (small ? span / camera.aspect : span) / (2 * Math.tan((fov / 2) * (Math.PI / 180))) * (small ? 0.92 : 1.02)
    const half = Math.tan((fov / 2) * (Math.PI / 180)) * dist
    const ox = small ? 0 : -half * camera.aspect * 0.36, oz = small ? half * 0.36 : 0
    A.set(ox + pointer.x * 0.9, dist, oz + 0.02 + (small ? 1.6 : 2.2) + pointer.y * 0.9)
    T.set(ox, 0, oz); M.lookAt(A, T, UP); qa.setFromRotationMatrix(M)
    // 鏡頭二：跟在線球後面
    avg(walk - 1.9, 0.8, B); B.y = 0.74
    avg(walk + 0.7, 0.8, T); T.y = 0.6
    // 轉彎時像吊臂一樣升過牆頭往下看，過了彎再降回走廊，不讓牆面塞滿畫面
    const dir = (t) => { const [x0, z0] = P(t), [x1, z1] = P(t + 0.8), l = Math.hypot(x1 - x0, z1 - z0) || 1; return [(x1 - x0) / l, (z1 - z0) / l] }
    let bend = 0
    for (let i = -2; i <= 2; i++) { const d1 = dir(walk - 2.1 + i * 0.3), d2 = dir(walk + 0.3 + i * 0.3); bend += (1 - d1[0] * d2[0] - d1[1] * d2[1]) / 10 }
    const crane = smooth(0.08, 0.62, bend); B.y += crane * 3.1; T.y -= crane * 0.55
    if (walk < 4) B.z += (4 - walk) * 0.5
    M.lookAt(B, T, UP); qb.setFromRotationMatrix(M)
    const k = v.dive, kp = smooth(0, 1, k)
    camera.position.set(A.x + (B.x - A.x) * smooth(0, 0.85, k), A.y + (B.y - A.y) * (1 - (1 - kp) ** 1.6), A.z + (B.z - A.z) * smooth(0, 0.9, k) + Math.sin(k * Math.PI) * (v.view ? 3 : 7))
    camera.quaternion.slerpQuaternions(qa, qb, smooth(0.12, 1, k))
    camera.near = 0.05 + 8 * (1 - smooth(0, 0.3, k)); camera.fov = fov + (small ? 42 : 28) * kp; camera.updateProjectionMatrix()
    scene.fog.near = 60 - 57 * v.fog; scene.fog.far = 130 - 112 * v.fog
    signs.forEach((m) => { const d = Math.hypot(camera.position.x - m.position.x, camera.position.z - m.position.z); m.material.opacity = v.dive > 0.9 ? smooth(5.4, 3.2, d) : 0; m.visible = m.material.opacity > 0 })

    thread.visible = v.pull === 0
    renderer.render(scene, camera)

    // 拉直：把 3D 線投影到畫面，再收成一條垂直線，最後左右分開成門
    ctx.setTransform(D, 0, 0, D, 0, 0); ctx.clearRect(0, 0, W, H)
    if (v.pull > 0 || v.door > 0) {
      const px = Math.max(1.6, (0.07 / (2 * half)) * H)
      ctx.strokeStyle = RED; ctx.lineCap = 'round'; ctx.lineJoin = 'round'
      ctx.lineWidth = px + (1.6 - px) * smooth(0.6, 1, v.pull)
      if (v.door === 0) {
        ctx.beginPath()
        for (let i = 0; i < pts.length; i += 3) {
          const f = i / (pts.length - 1)
          B.copy(pts[i]).project(camera)
          const sx = (B.x * 0.5 + 0.5) * W, sy = (0.5 - B.y * 0.5) * H
          const e = smooth(0, 1, Math.max(0, Math.min(1, v.pull * 1.9 - (1 - f) * 0.9)))
          const x = sx + (W / 2 - sx) * e, y = sy + (H * 1.02 - f * H * 1.04 - sy) * e
          i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)
        }
        ctx.stroke()
      } else {
        for (const s of [-1, 1]) { const x = W / 2 + s * doorHalf * v.door; ctx.beginPath(); ctx.moveTo(x, 0); ctx.lineTo(x, H); ctx.stroke() }
      }
    }
  }
  return { render, resize, intro }
}

function merge(list) {
  let nv = 0, ni = 0
  list.forEach((g) => { nv += g.attributes.position.count; ni += g.index.count })
  const p = new Float32Array(nv * 3), n = new Float32Array(nv * 3), idx = new Uint32Array(ni)
  let v = 0, k = 0
  for (const g of list) {
    p.set(g.attributes.position.array, v * 3); n.set(g.attributes.normal.array, v * 3)
    for (const i of g.index.array) idx[k++] = i + v
    v += g.attributes.position.count
  }
  const out = new THREE.BufferGeometry()
  out.setAttribute('position', new THREE.BufferAttribute(p, 3)); out.setAttribute('normal', new THREE.BufferAttribute(n, 3)); out.setIndex(new THREE.BufferAttribute(idx, 1))
  return out
}

function tube(pts, r, seg) {
  const p = new Float32Array(pts.length * seg * 3), n = new Float32Array(p.length), idx = new Uint32Array((pts.length - 1) * seg * 6)
  const t = new THREE.Vector3(), side = new THREE.Vector3()
  pts.forEach((c, i) => {
    t.subVectors(pts[Math.min(i + 1, pts.length - 1)], pts[Math.max(i - 1, 0)]).normalize(); side.set(-t.z, 0, t.x)
    for (let j = 0; j < seg; j++) {
      const a = (j / seg) * Math.PI * 2, o = (i * seg + j) * 3, sx = Math.cos(a), y = Math.sin(a)
      n[o] = side.x * sx; n[o + 1] = y; n[o + 2] = side.z * sx
      p[o] = c.x + n[o] * r; p[o + 1] = c.y + y * r; p[o + 2] = c.z + n[o + 2] * r
    }
  })
  let k = 0
  for (let i = 0; i < pts.length - 1; i++) for (let j = 0; j < seg; j++) {
    const a = i * seg + j, b = i * seg + ((j + 1) % seg), c = a + seg, d = b + seg
    idx[k++] = a; idx[k++] = b; idx[k++] = c; idx[k++] = b; idx[k++] = d; idx[k++] = c
  }
  const g = new THREE.BufferGeometry()
  g.setAttribute('position', new THREE.BufferAttribute(p, 3)); g.setAttribute('normal', new THREE.BufferAttribute(n, 3)); g.setIndex(new THREE.BufferAttribute(idx, 1))
  return g
}

function yarn() {
  const c = document.createElement('canvas'); c.width = 512; c.height = 256
  const g = c.getContext('2d'); g.fillStyle = '#A9442B'; g.fillRect(0, 0, 512, 256)
  for (let i = 0; i < 150; i++) {
    g.strokeStyle = i % 3 ? 'rgba(98,30,16,.55)' : 'rgba(222,128,98,.5)'; g.lineWidth = 1.4
    const y = (i / 150) * 380 - 60, s = (i % 5) * 14 - 28
    g.beginPath(); g.moveTo(0, y + s); g.bezierCurveTo(170, y - s * 2, 340, y + s * 2, 512, y + s); g.stroke()
  }
  const t = new THREE.CanvasTexture(c); t.colorSpace = THREE.SRGBColorSpace; return t
}

function inscription(cols) {
  const c = document.createElement('canvas'); c.width = 640; c.height = 960
  const g = c.getContext('2d'); g.textAlign = 'center'; g.textBaseline = 'middle'; g.font = '600 112px "Entry Han", serif'
  const gap = 146, x0 = 320 + ((cols.length - 1) / 2) * gap, step = 122, top = 400 - ((Math.max(...cols.map((s) => s.length)) - 1) / 2) * step
  cols.forEach((s, i) => [...s].forEach((ch, j) => {
    const x = x0 - i * gap, y = top + j * step
    g.fillStyle = 'rgba(255,252,244,.9)'; g.fillText(ch, x + 2.5, y + 3) // 刻痕受光的下緣
    g.fillStyle = '#2B221B'; g.fillText(ch, x, y)
  }))
  const t = new THREE.CanvasTexture(c); t.colorSpace = THREE.SRGBColorSpace; t.anisotropy = 8; return t
}

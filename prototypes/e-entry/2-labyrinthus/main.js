import gsap from 'gsap'
import { ScrollTrigger } from 'gsap/ScrollTrigger'
import { still, isSmall, setupLogin } from '../shared/entry.js'
import { createScene } from './scene.js'

gsap.registerPlugin(ScrollTrigger)
const $ = (s) => document.querySelector(s)

const v = {
  rise: 0.16, // 牆高（浮雕 → 建築）
  walk: 2.2, // 線球走到第幾格
  dive: 0, // 0 俯瞰、1 走在迷宮裡
  view: 0, // 0 開場構圖、1 回望構圖
  light: 0, sink: 0, pull: 0, door: 0, fog: 0,
}
let W = innerWidth, H = innerHeight
let scene = null
try { if (!document.documentElement.classList.contains('no-gl')) scene = await createScene($('#maze'), $('#thread')) } catch (e) {
  console.info('主視覺載入失敗，改用靜態圖', e)
  document.documentElement.classList.add('no-gl')
}
const pointer = { x: 0, y: 0, tx: 0, ty: 0 }
addEventListener('pointermove', (e) => {
  if (e.pointerType !== 'mouse') return
  pointer.tx = (e.clientX / W) * 2 - 1; pointer.ty = (e.clientY / H) * 2 - 1
}, { passive: true })

let time = 0
const doorHalf = () => (isSmall() ? W / 2 + 4 : Math.min(300, W * 0.3))
const draw = (dt = 16) => {
  time += Math.min(dt, 50) / 1000
  pointer.x += (pointer.tx - pointer.x) * 0.04; pointer.y += (pointer.ty - pointer.y) * 0.04
  scene?.render({ v, time, pointer, small: isSmall(), doorHalf: doorHalf() })
}

if (still) {
  Object.assign(v, { walk: 400, rise: 0.3 })
  const paint = () => { W = innerWidth; H = innerHeight; scene?.resize(W, H); draw() }
  paint(); addEventListener('resize', paint); setupLogin({})
} else start()

function start() {
  let tl, st
  const login = setupLogin({
    jump(instant) {
      scrollTo(0, st.end); ScrollTrigger.update()
      if (instant) { st.getTween()?.progress(1); tl.progress(1) }
    },
    leave(done) {
      gsap.to('.login-wrap', { opacity: 0, duration: 0.35 })
      gsap.to(v, { door: 4, duration: 1, ease: 'power3.in', onComplete: done })
    },
  })
  build()

  function build() {
    tl = gsap.timeline({ defaults: { ease: 'none' }, paused: true })
    const beat = (el, a, b, y = 34) => {
      tl.fromTo(el, { opacity: 0, y }, { opacity: 1, y: 0, duration: 2.6, ease: 'power2.out' }, a)
      if (b) tl.to(el, { opacity: 0, y: -y, duration: 2, ease: 'power2.in' }, b)
    }
    const say = gsap.utils.toArray('.say')
    // 1 圖案：光掃過浮雕
    tl.to('.hero', { opacity: 0, y: -60, duration: 4.5, ease: 'power1.in' }, 0.5)
    tl.to(v, { light: 1, duration: 40, ease: 'sine.inOut' }, 0)
    // 2 牆長起來，鏡頭降到入口
    tl.to(v, { rise: 1.25, duration: 11, ease: 'power2.inOut' }, 3)
    tl.to(v, { dive: 1, duration: 15, ease: 'power2.inOut' }, 3)
    tl.to(v, { fog: 1, duration: 6 }, 12)
    beat('.quote', 6.5, 14)
    tl.to(v, { walk: 4.2, duration: 9, ease: 'power1.inOut' }, 10)
    tl.fromTo('.tag', { opacity: 0 }, { opacity: 1, duration: 2 }, 19).to('.tag', { opacity: 0, duration: 2 }, 59)
    // 3 每段走廊的盡頭是一個問題；在牆前慢下來，轉彎後說出自己的回答
    beat(say[0], 20.5, 26)
    tl.to(v, { walk: 9.5, duration: 13, ease: 'sine.inOut' }, 19)
    beat(say[1], 36, 41)
    tl.to(v, { walk: 16.5, duration: 13, ease: 'sine.inOut' }, 32)
    beat(say[2], 50, 54.5)
    tl.to(v, { walk: 23.6, duration: 14, ease: 'sine.inOut' }, 45)
    beat(say[3], 58, 61)
    // 4 升回空中，線自己走完剩下的路
    tl.to(v, { dive: 0, view: 1, duration: 13, ease: 'power2.inOut' }, 60)
    tl.to(v, { fog: 0, duration: 5 }, 60)
    tl.to(v, { walk: 400, duration: 20, ease: 'power1.inOut' }, 62)
    beat('.above', 72, 84)
    // 5 牆沉回紙面，線被拉直，成為門縫
    tl.to(v, { rise: 0.004, duration: 8, ease: 'power2.inOut' }, 79)
    tl.to(v, { sink: 1, duration: 4 }, 84)
    tl.to(v, { pull: 1, duration: 9, ease: 'power1.inOut' }, 86)
    tl.to(v, { door: 1, duration: 6, ease: 'power3.inOut' }, 95)
    tl.fromTo('.login-wrap', { opacity: 0 }, { opacity: 1, duration: 3 }, 99)
    tl.set({}, {}, 104)
    st = ScrollTrigger.create({
      trigger: '.track', start: 'top top', end: 'bottom bottom', animation: tl, scrub: 0.9,
      onUpdate: (s) => login.setOpen(s.progress > 0.96),
    })
  }

  const params = new URLSearchParams(location.search)
  if (!params.has('login') && !params.has('error')) {
    const intro = gsap.timeline()
      .from('#maze', { opacity: 0, duration: 1.6, ease: 'power1.out' }, 0)
      .from(scene?.intro ?? {}, { sweep: 1, duration: 3.4, ease: 'power3.out' }, 0)
      .from('.top', { opacity: 0, duration: 0.8 }, 0.3)
      .from('.hero .l > span', { yPercent: 108, duration: 1.4, stagger: 0.13, ease: 'expo.out' }, 0.5)
      .from('.hero p', { opacity: 0, y: 14, duration: 1.1, ease: 'power3.out' }, 1.3)
    addEventListener('scroll', () => intro.progress() < 1 && gsap.to(intro, { progress: 1, duration: 0.25 }), { once: true, passive: true })
  }
  const door = $('.door')
  gsap.ticker.add((_, dt) => {
    draw(dt)
    door.style.clipPath = v.door > 0 ? `inset(0 max(0px, calc(50% - ${(doorHalf() * v.door).toFixed(1)}px)))` : 'inset(0 50%)'
  })
  addEventListener('resize', () => { W = innerWidth; H = innerHeight; scene?.resize(W, H) })
}

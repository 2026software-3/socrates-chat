// 廣場版畫的繪製。第一趟：3D 模型算出明暗、法線、材質；第二趟：把明暗換成刻線。
// 刻線貼在石頭上（世界座標），線距以螢幕像素計，遠近都一樣細；越暗，線越粗、層數越多。
import * as THREE from 'three'
import { mergeGeometries } from 'three/addons/utils/BufferGeometryUtils.js'
import { buildForum, buildDoors, KIND, ID as FORUM_ID, DOOR as FORUM_DOOR, BUST as FORUM_BUST } from './forum.js'

export { FORUM_ID as ID, FORUM_DOOR as DOOR, FORUM_BUST as BUST }
const TOKENS = { 'color-ink': '#1F1A16', 'color-ink-soft': '#4A4038', 'color-surface': '#FFFFFF', 'color-paper': '#E8E1CF', 'color-aerugo': '#3B6455', 'color-ochra-graphic': '#B0862F', 'color-ochra-wash': '#F0E4C4', 'color-caeruleum': '#34557A', 'companion-skin': '#F0DCC0', 'companion-inner-ear': '#DBA58B', 'companion-blush': '#C97456', 'companion-hair': '#FFF9EA', 'companion-eye': '#FFFCF2', 'companion-iris': '#75552A', 'companion-crease': '#85694C', 'companion-linen': '#FAF3DE', 'companion-sage': '#81A08A', 'companion-leather': '#866448', 'companion-strap': '#AD8553' }
// 還沒上色時，角色只剩白底和墨線；這幾個是本來就深的部分
const BARE = { iris: 0.3, ink: 0.1, softInk: 0.2, crease: 0.35, sage: 0.86, leather: 0.74, strap: 0.82, gold: 0.88 }
const SUN = new THREE.Vector3(7.2, 5.6, 6.4)
const G_VS = /* glsl */`
in vec4 meta; uniform float uRise[10]; uniform mat4 uSunM; uniform float uFixed;
out vec3 vP; out vec3 vN; out vec4 vM; out vec4 vS; out float vR;
void main(){
  vec3 p = position; int id = int(meta.z + .5);
  vec4 w = modelMatrix * vec4(p, 1.); float rs = mix(uRise[id], 1., uFixed); w.y = id == 0 ? w.y : id == 8 && rs < .01 ? -4. : w.y * max(rs, .003) + .004;
  vR = rs; vP = w.xyz; vN = mat3(modelMatrix) * normal; vM = meta; vS = uSunM * vec4(w.xyz + normalize(vN) * .02, 1.);
  gl_Position = projectionMatrix * viewMatrix * w;
}`
const G_FS = /* glsl */`
precision highp float; precision highp sampler2D;
in vec3 vP; in vec3 vN; in vec4 vM; in vec4 vS; in float vR; layout(location=0) out vec4 o;
uniform vec4 uWay; uniform float uPart; uniform vec3 uSun; uniform sampler2D uShadow; uniform sampler2D uPlanTex; uniform float uPlan; uniform float uPoche; uniform float uShOn;
float hash(vec2 p){ p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
float vn(vec2 p){ vec2 i = floor(p), f = fract(p); f = f*f*(3.-2.*f); return mix(mix(hash(i), hash(i+vec2(1,0)), f.x), mix(hash(i+vec2(0,1)), hash(i+vec2(1,1)), f.x), f.y); }
float shadow(){
  vec3 s = vS.xyz / vS.w * .5 + .5; if (s.x<0.||s.y<0.||s.x>1.||s.y>1.) return 1.;
  float a = 0.; for (int i=-1;i<=1;i++) for (int j=-1;j<=1;j++) a += step(s.z - .0012, texture(uShadow, s.xy + vec2(i,j)*.00055).r);
  return a / 9.;
}
// 石塊：每塊明暗略不同，接縫是一道暗線
float masonry(vec2 q, float h, float w, float amount){
  float r = floor(q.y / h); q.x += mod(r, 2.) * w * .5 + hash(vec2(r, 3.)) * w * .3; vec2 c = vec2(floor(q.x / w), r), f = vec2(fract(q.x / w) * w, fract(q.y / h) * h);
  vec2 fw = fwidth(q) * .7; float fade = smoothstep(.45, .12, max(fw.x / w, fw.y / h));
  float j = min(min(f.x, w - f.x) - fw.x, min(f.y, h - f.y) - fw.y);
  return mix(1., (.86 + .18 * hash(c)) * mix(.42, 1., step(0., j)), amount * fade);
}
void main(){
  vec3 n = normalize(vN); int k = int(vM.x + .5); float shade = vM.y;
  float sh = mix(1., shadow(), uShOn), ndl = max(dot(n, uSun), 0.);
  float amb = .24 + .15 * n.y + .10 * max(dot(n, normalize(vec3(-.6, .1, .7))), 0.);
  float lum = (amb + ndl * sh * 1.02) * shade;
  lum *= mix(.72, 1., smoothstep(0., .5, vP.y)) ; // 牆腳較暗
  vec2 q = abs(n.x) > abs(n.z) ? vP.zy : vP.xy;
  if (k == 1 && abs(n.y) < .5) lum *= masonry(q, .17, .42, 1.);
  if (k == 2 && abs(n.y) < .5) lum *= .80 * masonry(q, .055, .16, .7);
  if (k == 3) lum = lum * .62;
  if (k == 7) { float a = vM.w * 20.; float fw = fwidth(a); lum *= mix(1., .66 + .42 * abs(sin(a * 3.14159)), smoothstep(.6, .2, fw)); }
  if (k == 4) lum = .02;
  if (k == 5) lum *= .42;
  if (k == 6) {
    lum = (.42 + .62 * sh);
    vec2 g = vP.xz; float path = smoothstep(.62, .5, uWay.w > 0. ? abs(dot(g, uWay.xy) - uWay.z + .12 * sin(g.x * .7)) : abs(g.y + .72 + .25 * sin(g.x * .32)));
    float fade = smoothstep(26., 12., length(g));
    lum *= mix(1., masonry(g.yx * vec2(1., 1.) + .05 * sin(g.yx * 3.1), .42, .66, uWay.w > 0. ? 0. : .9), path * fade);
    float pz = vn(g * .55) * .6 + vn(g * 2.3) * .4; lum -= (.34 * smoothstep(.5, .78, pz)) * (1. - path * .55) * fade; lum -= .12 * smoothstep(5., 12., g.x);
    vec2 u = g / vec2(22., 15.) + .5; float ink = 0.;
    if (u.x > 0. && u.y > 0. && u.x < 1. && u.y < 1.) ink = texture(uPlanTex, vec2(u.x, 1. - u.y)).r;
    lum = mix(lum, 1. - ink, uPlan);
  }
  if (uPoche > 0. && k != 6) lum = mix(lum, .0, uPoche * step(.5, vM.z) * step(vM.z, 7.5));
  float po = uPart > 0. && k != 6 ? step(.5, vM.z) * step(vM.z, 7.5) * (1. - smoothstep(.02, .4, vR)) : 0.; // 各棟自己立起來：還躺著的是平面圖上的實心
  o = vec4(mix(clamp(1. - lum * 1.02, 0., 1.), 1.5, po), float(k) + vM.z * 16., n.xy * .5 + .5);
  if (n.z < 0.) o.b += 2.;
}`

const POST_FS = /* glsl */`
precision highp float; precision highp sampler2D;
uniform sampler2D uG, uD, uGround, uMan; uniform float uManOn; uniform vec4 uManBox; uniform float uRoute, uRouteOn; uniform vec2 uRes; uniform mat4 uInv; uniform vec3 uCam; uniform float uTan, uDpr, uTime;
uniform float uPitch, uInkW, uEdge, uL1, uL2, uL3, uSky, uChalk, uChalkId, uHot, uWash, uPlate, uRoll, uFlip, uGrain, uFade, uSolid, uQuiet, uTone, uShift;
uniform sampler2D uReach; uniform float uReachOn, uFront, uFrontC, uHush; // 提案七：只畫到他走過的地方
uniform vec4 uDisc, uHook; uniform vec2 uTrim, uRing; uniform float uOut, uBlank, uRim, uManLit, uRimC, uPart, uHotA, uFar; // 提案八：問號與句點形狀的窗
uniform vec4 uClear; uniform vec3 uPaper, uInk, uRed; uniform vec2 uOff;
layout(location=0) out vec4 o;
float hash(vec2 p){ p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
float ns(vec2 p){ vec2 i = floor(p), f = fract(p); f = f*f*(3.-2.*f); return mix(mix(hash(i), hash(i+vec2(1,0)), f.x), mix(hash(i+vec2(0,1)), hash(i+vec2(1,1)), f.x), f.y); }
float fbm(vec2 p){ float a = 0., w = .5; for (int i=0;i<4;i++){ a += w*ns(p); p = p*2.03+7.1; w *= .5; } return a; }
vec3 world(vec2 uv, float d){ vec4 h = uInv * vec4(uv*2.-1., d*2.-1., 1.); return h.xyz / h.w; }
vec3 nrm(vec4 g){ float s = g.b > 1.5 ? -1. : 1.; vec2 xy = vec2(g.b > 1.5 ? g.b - 2. : g.b, g.a)*2.-1.; return vec3(xy, s*sqrt(max(0., 1.-dot(xy,xy)))); }

float gRv = 1e3; // 這個位置離「刻到這裡」多遠
// 一段弧離多遠（單位圓；u 從 a0 起算，dir 是方向），只算 lo 到 hi 之間
float arcD(vec2 q, float r, float a0, float dir, float lo, float hi){ if (hi <= lo) return 9.; float u = mod((atan(q.y, q.x) - a0) * dir, 6.28318); if (u >= lo && u <= hi) return abs(length(q) - r); float a = a0 + dir * lo, b = a0 + dir * hi; return min(length(q - r * vec2(cos(a), sin(a))), length(q - r * vec2(cos(b), sin(b)))); }
// 問號的鉤：大弧、反向小弧、短直筆，連成一條線；uTrim 是線從哪裡到哪裡
float hookD(vec2 q){ vec2 t = uTrim * 4.884; float d = arcD(q, 1., 2.967, -1., t.x, min(t.y, 4.276)); d = min(d, arcD(q - vec2(.3497, -1.304), .35, 1.8326, 1., max(0., t.x - 4.276) / .35, min(t.y - 4.276, .458) / .35)); float a = max(0., t.x - 4.734), b = t.y - 4.734; return b > a ? min(d, length(q - vec2(0., clamp(q.y, -1.304 - b, -1.304 - a)))) : d; }
// 一層刻線。c：沿法向的座標；grad：每像素走多少；w：線寬（像素）；cut：刻到哪裡
float cutLines(float c, float along, float grad, float w, float cut, float seed){
  if (w <= .02 || cut <= 0.) return 0.;
  float want = uPitch * uDpr * grad, lv = log2(max(want, 1e-6)), f = fract(lv), s = exp2(floor(lv));
  float u = c / s + (ns(vec2(along * 1.7, c * 2.) + seed) - .5) * .32, i = floor(u + .5), odd = mod(i, 2.);
  float hw = .5 * w * uDpr * mix(1., 1. - f, odd) * (.72 + .56 * ns(vec2(along * 5.3 + i * 3.7, i * 1.31 + seed)));
  float dist = abs(u - i) * s / grad;
  float x = gl_FragCoord.x / uRes.x, h = hash(vec2(i, seed)); // 每條線下刀的先後不同
  float on = smoothstep(0., .02, cut * 1.42 - h * .4 - x);
  on *= smoothstep(0., .14, gRv - h * .5);
  return smoothstep(hw + .55, hw - .55, dist) * smoothstep(.0, .35, hw) * on;
}
void main(){
  vec2 uv = gl_FragCoord.xy / uRes; float sx = uv.x;
  bool printed = sx < uRoll; float plate = printed ? 0. : uPlate;
  float win = 1., rimD = 1e4; vec2 wp = vec2(gl_FragCoord.x, uRes.y - gl_FragCoord.y) / uDpr;
  if (uDisc.w > 0.) { float w1 = length(wp - uDisc.xy) - uDisc.z; rimD = w1; if (uHook.w > 0. && uTrim.y > uTrim.x) { vec2 q = (wp - uHook.xy) / uHook.z; w1 = min(w1, (hookD(vec2(q.x, -q.y)) - uHook.w) * uHook.z); } win = clamp(.5 - w1 * uDpr, 0., 1.); plate *= 1. - win; }
  if (uFlip > .5 && !printed) uv.x = 1. - uv.x;
  vec2 px = 1. / uRes; vec4 g = texture(uG, uv); float d = texture(uD, uv).r;
  bool sky = d >= .99999; int code = int(g.g + .5), k = code & 15, id = code >> 4;
  vec3 P = world(uv, d), V = normalize(world(uv, .9) - uCam); float t = length(P - uCam), pa = 2. * uTan / uRes.y;
  float tone = g.r, ink = 0., chalk = 0.;
  float quiet = uClear.z <= 0. ? 0. : 1. - smoothstep(.55, 1.1, length((gl_FragCoord.xy / uRes - vec2(uClear.x, 1. - uClear.y)) / uClear.zw)); // 標題後面留白
  if (uDisc.w > 0.) quiet *= 1. - win * clamp(uHush * 1.1, 0., 1.); // 只在銅版上留白，圓窗裡的建築保持完整

  // 外輪廓：深度與法線不連續的地方
  float rv = 1e3, rc = 1e3; vec3 PR = P;
  float e = 0., ec = 0.; { vec3 N = sky ? vec3(0) : nrm(g); float r = .62 * uDpr * uInkW, near = d; bool idd = false;
    for (int i=0;i<8;i++){ float a = float(i)*.7854; vec2 q = uv + vec2(cos(a), sin(a)) * px * r; vec4 g2 = texture(uG, q); float d2 = texture(uD, q).r;
      bool s2 = d2 >= .99999; if (s2 != sky) { e += .5; ec += .5; if (sky) PR = world(q, d2); continue; } if (sky) continue;
      vec3 P2 = world(q, d2); float pl = abs(dot(P2 - P, N)); float lim = t * pa * r * 3.2 + .012;
      if (pl > lim) { e += .42; ec += .42; } else { float nd = 1. - dot(N, nrm(g2)); e += .30 * smoothstep(.12, .5, nd); ec += .3 * smoothstep(.2, .6, nd); }
    } e = clamp(e, 0., 1.); ec = clamp(ec, 0., 1.); }
  float far = sky ? 1. : smoothstep(9., 34., t) * uFar;
  float ex = smoothstep(0., .05, uEdge * 1.4 - hash(floor(vec2(P.x*3., P.y*3.+P.z*3.)))*.3 - gl_FragCoord.x/uRes.x);
  if (uReachOn > 0.) { float T = texture(uReach, (PR.xz + vec2(14., 9.5)) / vec2(28., 19.)).r + max(PR.y, 0.) * .5 + (ns(PR.xz * 1.3 + PR.y) - .5) * 1.1; rv = (uFront - T) / 3.; rc = (uFrontC - T) / 3.; }
  ink = e * ex * mix(1., .42, far) * (.78 + .22 * ns(gl_FragCoord.xy / uDpr * .35)) * smoothstep(0., .22, rv);

  if (!sky) {
    vec3 N = nrm(g); float wob = 0.; vec3 a1, a2, a3; bool flat_ = abs(N.y) > .62;
    vec3 T = abs(N.x) > abs(N.z) ? vec3(0,0,1) : vec3(1,0,0);
    if (flat_ && k != 3) { a1 = normalize(vec3(.12, 0., 1.)); a2 = normalize(vec3(1.,0.,.9)); a3 = normalize(vec3(-1.,0.,.8)); }
    else if (k == 3) { a1 = T.x > .5 ? vec3(1,0,0) : vec3(0,0,1); a2 = vec3(0,1,0); a3 = normalize(a1 + vec3(0,1,0)); }
    else { a1 = vec3(0,1,0); a2 = normalize(vec3(0,1,0) + T * .9); a3 = normalize(vec3(0,1,0) - T * .9); }
    float nv = dot(N, V); nv = abs(nv) < .05 ? (nv < 0. ? -.05 : .05) : nv;
    float g1 = t * pa * length(a1 - N * dot(a1, V) / nv), g2 = t * pa * length(a2 - N * dot(a2, V) / nv), g3 = t * pa * length(a3 - N * dot(a3, V) / nv);
    float dk = clamp(tone * uTone, 0., 1.) * mix(1., .52, far) * mix(1., .25, quiet * uQuiet); if (k == 6 && uPitch > 90.) dk = 0.;
    dk *= mix(uOut, 1., win); float W = uPitch * .5; vec3 al = flat_ ? vec3(1,0,0) : T;
    gRv = rv - .12; ink = max(ink, cutLines(dot(P, a1), dot(P, al), g1, uInkW * (.15 + 2.1 * smoothstep(.10, .85, dk)) * step(.1, dk) * smoothstep(.1,.2,dk), uL1, 1.));
    gRv = rv - .5; ink = max(ink, cutLines(dot(P, a2), dot(P, a3), g2, uInkW * 1.9 * smoothstep(.44, 1., dk), uL2, 5.));
    gRv = rv - .8; ink = max(ink, cutLines(dot(P, a3), dot(P, a2), g3, uInkW * 2.1 * smoothstep(.62, 1.05, dk), uL3, 9.));
    if (k == 4) ink = max(ink, .9 * smoothstep(.3, .7, rv) * mix(uOut, 1., win) * smoothstep(.0, .4, uL2 * 1.4 - gl_FragCoord.x/uRes.x));
    if (uSolid > 0.) ink = max(ink, smoothstep(.3, .62, tone) * uSolid * (uPart > 0. && k != 6 ? smoothstep(1., 1.3, tone) : 1.));
    ink *= 1. - uHush * quiet;
  } else { // 天空：橫線順著雲的邊彎
    vec2 q = vec2(uv.x * uRes.x / uRes.y, uv.y) + uOff; float c1 = fbm(q * vec2(2.1, 4.2) + vec2(uTime * .006, 0.)), c2 = fbm(q * vec2(4.4, 9.) + 3.);
    float cloud = smoothstep(.40, .62, c1 * .72 + c2 * .34), up = smoothstep(.42, 1., uv.y);
    float dk = (.16 + .62 * up) * (1. - cloud * .92) + cloud * .16 * smoothstep(.5, .3, c2); dk *= mix(1., .0, quiet * uQuiet);
    float yy = gl_FragCoord.y / uDpr + (c1 - .5) * 46. * (1. - up * .5), pp = uPitch * 1.25, i = floor(yy / pp + .5), w = uInkW * 1.5 * smoothstep(.12, .9, dk) * (.6 + .8 * ns(vec2(uv.x * 26. + i * 5., i)));
    float on = smoothstep(0., .02, uSky * 1.4 - hash(vec2(i, 2.)) * .36 - gl_FragCoord.x/uRes.x);
    ink = max(ink, smoothstep(.5 * w + .55 / uDpr, .5 * w - .55 / uDpr, abs(yy - i * pp)) * smoothstep(.08, .4, w) * on * win);
  }
  // 角色：先當成墨線，和場景一起印；上色後才是系統內的淡彩
  vec2 mq = (uv - uManBox.xy) / uManBox.zw; vec4 mn = uManOn > 0. && min(mq.x, mq.y) > 0. && max(mq.x, mq.y) < 1. ? textureLod(uMan, mq, max(0., log2(1200. / max(1., uManBox.z * uRes.x)))) : vec4(0.); vec3 mc = mn.a > 0. ? mn.rgb / mn.a : vec3(1.); float mk = smoothstep(.07, .62, 1. - dot(mc, vec3(.3333))), mr = smoothstep(.62, .85, 1. - dot(mc, vec3(.3333))), mx = gl_FragCoord.x / uRes.x;
  if (mn.a > 0.) { float lay = .5 * smoothstep(0., .1, uL1 * 1.3 - mx) + .25 * smoothstep(0., .1, uL2 * 1.3 - mx) + .25 * smoothstep(0., .1, uL3 * 1.3 - mx);
    ink = mix(ink, max(mr * smoothstep(0., .08, uEdge * 1.3 - mx), mk * (1. - mr) * lay), mn.a); }
  // 紅粉筆：粗、帶顆粒；可以只標一棟
  { float gr = ns(gl_FragCoord.xy / uDpr * .9) * .6 + ns(gl_FragCoord.xy / uDpr * .33) * .6;
    float only = uChalkId < 0. ? 1. : step(abs(float(id) - uChalkId), .5) * (sky ? 0. : 1.);
    chalk = ec * only * smoothstep(0., .08, uChalk * 1.3 - (uChalkId < 0. ? uv.x : fract(uv.x * 1.)) * .2 - hash(floor(P.xy*2.+P.z))*.9) * smoothstep(.28, .72, gr);
    if (uReachOn > 0.) chalk = max(chalk, ec * smoothstep(0., .3, rc) * (1. - smoothstep(.0, .35, rv)) * smoothstep(.2, .62, gr) * mix(1., .5, far));
    if (uRing.y > 0.) { float a = fract(atan(wp.x - uDisc.x, uDisc.y - wp.y) / 6.28318 + 1.), rr = uRing.x + (ns(vec2(a * 40., 2.)) - .5) * 3.; chalk = max(chalk, smoothstep(2.6, 1.4, abs(length(wp - uDisc.xy) - rr) / (.7 + .6 * ns(vec2(a * 60., 7.)))) * smoothstep(uRing.y + .002, uRing.y - .002, a) * smoothstep(.12, .5, gr)); }
    chalk = mix(chalk, mr * uChalk * smoothstep(.22, .6, gr), mn.a);
    float hot = (!sky && uHot > .5 && abs(float(id) - uHot) < .5) ? 1. : 0.; ink *= 1. - 0. * hot; chalk = max(chalk, hot * e * .95 * uHotA);
    // 地上的紅粉筆路線：綠＝走到第幾成，藍＝筆跡
    if (uRouteOn > 0. && k == 6 && !sky) { vec2 u = vec2(P.x / 22. + .5, .5 - P.z / 15.); if (u.x > 0. && u.y > 0. && u.x < 1. && u.y < 1.) {
      vec4 r = textureLod(uGround, u, max(0., log2(t * pa * 100.) - .6)); float on = r.b * smoothstep(uRoute + .004, uRoute - .004, r.g); chalk = max(chalk, on * uRouteOn * smoothstep(.12, .5, gr + .1)); ink *= 1. - on * uRouteOn * .8; } } }

  // 紙：簾紋、纖維、斑
  vec2 pp = gl_FragCoord.xy / uDpr; float grain = (ns(pp * .8) - .5) * .03 + (ns(pp * vec2(.02, .5)) - .5) * .014 + (fbm(pp * .0022) - .5) * .045;
  vec3 paper = uPaper + grain * uGrain - .018 * uGrain * smoothstep(.96, 1., cos(pp.x * 6.2832 / 46.)) ;
  // 淡彩：登入後才上色
  if (uWash > 0.) { vec3 c = vec3(1.); float dk = tone;
    if (sky) c = mix(vec3(1.), vec3(.72, .80, .86), smoothstep(.35, 1., uv.y) * .9);
    else if (k == 3) c = vec3(.90, .68, .57); else if (k == 5) c = vec3(.60, .75, .67); else if (k == 2) c = vec3(.93, .80, .68); else if (k == 6) c = vec3(.97, .93, .82); else if (id == 8) c = vec3(.95, .91, .82); else c = vec3(.98, .93, .80);
    if (!sky && k != 5) c = mix(c, c * vec3(.74, .80, .92), smoothstep(.45, .75, dk));
    float blot = fbm(uv * vec2(uRes.x / uRes.y, 1.) * 3.2), edge = length((uv - .5) * vec2(1.1, 1.)); float a = smoothstep(0., .12, uWash * 1.5 - blot * .7 - edge * .55);
    c *= 1. - .10 * smoothstep(.12, .0, abs(uWash * 1.5 - blot * .7 - edge * .55 - .05)); c *= .96 + .08 * blot;
    paper *= mix(vec3(1.), c, a); }
  if (uBlank > 0.) { ink *= mix(1., win, uBlank); chalk *= mix(1., win, uBlank); paper = mix(paper, uPaper + grain * uGrain, (1. - win) * uBlank); }
  if (uRim > 0.) { float rm = clamp(uRim * .5 * uDpr - abs(rimD) * uDpr + .5, 0., 1.); ink = max(ink, rm * (1. - uRimC)); chalk = max(chalk, rm * uRimC); }
  float keep = 1. - uFade; ink *= keep; chalk *= keep;
  vec3 onPaper = mix(paper, uInk, clamp(ink, 0., 1.) * (.93 - .1 * ns(pp * .7))); onPaper = mix(onPaper, uRed, chalk * .9); if (uWash > 0.) onPaper = mix(onPaper, mc * mix(paper, vec3(1.), min(1., uWash * 1.4)), mn.a * smoothstep(0., .06, uWash) * mix(1., win, uBlank));
  // 銅版：塗了防蝕底的黑版，刻開的線露出亮面
  float tex = fbm(pp * .012) * .035 + ns(vec2(pp.x * .02, pp.y * 1.4)) * .012; vec3 base = uInk + tex; vec3 lit = uPaper * (uPart > 0. ? .95 + .03 * ns(pp * .8) : .90 + .12 * ns(pp * .2));
  vec3 onPlate = mix(base, lit, clamp(ink, 0., 1.) * .94); onPlate = mix(onPlate, vec3(.86, .40, .27), chalk);
  if (mn.a > 0. && uManLit > 0.) onPlate = mix(onPlate, mix(mix(uPaper * .98, uInk, ink), uRed, chalk * .95), mn.a * smoothstep(0., .12, uEdge * 1.3 - mx)); // 他是問的人，不是版上的景：在黑版上也是亮的
  o = vec4(mix(onPaper, onPlate, plate), 1.); gl_FragDepth = d;
}`

/** 平面圖（和側欄同一張）畫成地面貼圖：紅色通道是墨 */
export function drawPlan(ctx, s, { poche = true, ink = '#000', soft = '#555', faint = '#bbb', font = '"Entry Fell SC"', hatch = '#d8d8d8' } = {}) {
  ctx.save(); ctx.scale(s, s); ctx.lineJoin = 'round'
  ctx.strokeStyle = ink; ctx.lineWidth = 0.35
  for (const d of ['M0 0h70v6H38v4H0z', 'M112 0h108v40h-6V12h-60l-8-6h-34z', 'M0 100h4v50H0z', 'M60 140h96v10H60z', 'M200 96h20v54h-30v-10h10z', 'M118 44h30v20h-30z']) {
    const p = new Path2D(d); ctx.fillStyle = hatch; ctx.fill(p); ctx.save(); ctx.clip(p); ctx.lineWidth = 0.16; ctx.beginPath(); for (let i = -160; i < 380; i += 1.5) { ctx.moveTo(i, 0); ctx.lineTo(i + 150, 150) } ctx.stroke(); ctx.restore(); ctx.lineWidth = 0.35; ctx.stroke(p) }
  ctx.strokeStyle = soft; ctx.lineWidth = 0.6; ctx.setLineDash([2.5, 2]); ctx.stroke(new Path2D('M32 66 C 70 70, 120 70, 150 68 S 200 62, 220 60')); ctx.setLineDash([])
  ctx.fillStyle = soft; ctx.font = `5.4px ${font}`; ctx.letterSpacing = '1.2px'; ctx.fillText('VIA SACRA', 122, 78); ctx.font = `8px ${font}`; ctx.letterSpacing = '2.4px'; ctx.fillText('FORVM', 80, 85)
  if (poche) { ctx.fillStyle = ink; ctx.fill(new Path2D('M8 16h24v78H8zM42 78h18v26H42zM60 84h6v14h-6zM40 52h26v9H40zM40 61q13 7 26 0zM80 10h24v28H80zM70 104h86v32H70zM164 100h22v36h-22zM167 94h16v6h-16zM207 74a11 11 0 1 1-22 0a11 11 0 1 1 22 0z')) }
  ctx.restore()
}

/** 路線的曲線（平面圖座標）：地上的紅粉筆和走在上面的人用同一條 */
export const routeCurve = (pts) => new THREE.CatmullRomCurve3(pts.map(([a, b]) => new THREE.Vector3(a, b, 0)), false, 'centripetal')
// 路線寫進貼圖的綠、藍通道，不影響紅色通道的平面圖
function paintRoute(c, pts) {
  const W = 2200, H = 1500, o = document.createElement('canvas'); o.width = W; o.height = H; const x = o.getContext('2d'); x.fillStyle = '#000'; x.fillRect(0, 0, W, H); x.lineCap = 'round'
  const curve = routeCurve(pts), N = 700, p = curve.getSpacedPoints(N)
  for (const [w, b] of [[46, 0], [11, 1]]) for (let i = 0; i < N; i++) { x.lineWidth = b ? w * (0.8 + 0.35 * Math.sin(i * 0.7) * Math.sin(i * 0.23)) : w; x.strokeStyle = `rgb(0 ${Math.round((i / N) * 250) + 2} ${b * 255})`; x.beginPath(); x.moveTo(p[i].x * 10, p[i].y * 10); x.lineTo(p[i + 1].x * 10, p[i + 1].y * 10); x.stroke() }
  const A = c.getImageData(0, 0, W, H), B = x.getImageData(0, 0, W, H); for (let i = 0; i < A.data.length; i += 4) { A.data[i + 1] = B.data[i + 1] || 255; A.data[i + 2] = B.data[i + 2] } c.putImageData(A, 0, 0)
}

// 他走到這裡時，畫到哪裡：每個位置存「沿路線走多遠，加上離路線多遠」，單位是世界座標
function reachMap(pts) {
  const w = 280, h = 190, d = new Float32Array(w * h), c = routeCurve(pts), L = c.getLength() / 10, p = c.getSpacedPoints(220)
  for (let j = 0; j < h; j++) for (let i = 0; i < w; i++) { const x = (i + 0.5) / 10 - 14, z = (j + 0.5) / 10 - 9.5; let b = 1e9; for (let k = 0; k <= 220; k++) { const q = Math.hypot((p[k].x - 110) / 10 - x, (p[k].y - 75) / 10 - z) * 0.72 + L * k / 220; if (q < b) b = q } d[j * w + i] = b }
  const half = new Uint16Array(d.length); for (let i = 0; i < d.length; i++) half[i] = THREE.DataUtils.toHalfFloat(d[i])
  const t = new THREE.DataTexture(half, w, h, THREE.RedFormat, THREE.HalfFloatType); t.minFilter = t.magFilter = THREE.LinearFilter; t.needsUpdate = true; return { t, L }
}

export async function createVeduta(canvas, { reach = null, doors = false, route = null, bust = true, guide = '', dprMax = 2, assets = '../assets/', world = null } = {}) {
  // world：換一座城（提案十一的雅典）；沒給就是羅馬廣場。way 是大道的直線：法向量 x、z、距離
  const { build, ID, DOOR, BUST, plan, way } = world ?? { build: buildForum, ID: FORUM_ID, DOOR: FORUM_DOOR, BUST: FORUM_BUST, plan: drawPlan }
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: false, powerPreference: 'high-performance' })
  renderer.autoClear = false; renderer.outputColorSpace = THREE.LinearSRGBColorSpace
  const scene = new THREE.Scene(), camera = new THREE.PerspectiveCamera(30, 1, 0.12, 120)
  const sunDir = SUN.clone().normalize(), sunCam = new THREE.OrthographicCamera(-14, 14, 11, -11, 1, 60)
  sunCam.position.copy(sunDir).multiplyScalar(28); sunCam.lookAt(0, 0, 0); sunCam.updateMatrixWorld(); sunCam.updateProjectionMatrix()
  const sunM = new THREE.Matrix4().multiplyMatrices(sunCam.projectionMatrix, sunCam.matrixWorldInverse)
  const small = Math.min(innerWidth, innerHeight) < 760, SM = small ? 1536 : 2560
  const shadowRT = new THREE.WebGLRenderTarget(SM, SM, { depthTexture: new THREE.DepthTexture(SM, SM, THREE.UnsignedIntType), colorSpace: THREE.NoColorSpace })
  const planC = document.createElement('canvas'); planC.width = 2200; planC.height = 1500
  const planTex = new THREE.CanvasTexture(planC); planTex.generateMipmaps = true; planTex.minFilter = THREE.LinearMipmapLinearFilter; planTex.anisotropy = 8; planTex.flipY = true
  const paintPlan = () => { const c = planC.getContext('2d'); c.fillStyle = '#000'; c.fillRect(0, 0, 2200, 1500); plan(c, 10, { poche: false, ink: '#fff', soft: '#ddd', hatch: '#1a1a1a' }); if (route) paintRoute(c, route); planTex.needsUpdate = true }
  paintPlan()

  const rise = new Array(10).fill(1)
  const gu = { uRise: { value: rise }, uSunM: { value: sunM }, uSun: { value: sunDir }, uShadow: { value: shadowRT.depthTexture }, uShOn: { value: 1 }, uPlanTex: { value: planTex }, uPlan: { value: 0 }, uPoche: { value: 0 }, uPart: { value: 0 }, uWay: { value: new THREE.Vector4(...(way ?? [0, 0, 0]), way ? 1 : 0) } }
  const mk = (fixed) => new THREE.ShaderMaterial({ glslVersion: THREE.GLSL3, vertexShader: G_VS, fragmentShader: G_FS, uniforms: { ...gu, uFixed: { value: fixed } }, side: THREE.DoubleSide })
  const mat = mk(0), parts = build(), meshes = {}
  for (const [k, g] of Object.entries(parts)) { const m = new THREE.Mesh(g, mat); m.frustumCulled = false; scene.add(m); meshes[k] = m }
  const leaves = doors ? buildDoors().map((g, i) => { const m = new THREE.Mesh(g, mat); m.position.set(DOOR.x + (i ? 1 : -1) * DOOR.half, DOOR.y, DOOR.z); scene.add(m); return m }) : []
  if (doors) { // 門後的亮處：登入表單放在這裡
    const g = new THREE.PlaneGeometry(DOOR.half * 2, DOOR.h), n = g.attributes.position.count, m = new Float32Array(n * 4); for (let i = 0; i < n; i++) m.set([KIND.marble, 9, ID.curia, 0], i * 4)
    g.setAttribute('meta', new THREE.BufferAttribute(m, 4)); const s = new THREE.Mesh(g, mat); s.position.set(DOOR.x, DOOR.y + DOOR.h / 2, DOOR.z - 0.012); scene.add(s) }
  let bustMesh = null
  if (bust) { try { bustMesh = await loadBust(assets + 'socrates.bin', mat, BUST.id ?? ID.rostra); bustMesh.position.set(BUST.x, BUST.y, BUST.z); scene.add(bustMesh) } catch (e) { console.info('胸像沒有載入', e) } }

  // guide：'color' 直接是系統內的淡彩；'print' 先跟著版畫一起刻（可反相），上色後才是淡彩
  let man = null
  if (guide) {
    const { createCompanion } = await import('./companion.js'), light = new THREE.Vector3(), model = createCompanion({ light, color: (t) => TOKENS[t] ?? '#888888' }), own = new THREE.Scene().add(model.root), eye = new THREE.PerspectiveCamera()
    model.root.rotation.y = 0; model.root.updateMatrixWorld(true)
    const list = [], paints = []; model.root.traverse((o) => { if (!o.isMesh) return; const mu = o.material.uniforms; if (mu.wash) { const b = BARE[o.name] ?? 1; paints.push([mu.wash.value, mu.wash.value.clone(), b]); if (mu.hem) paints.push([mu.hem.value, mu.hem.value.clone(), 0.3]) } if (o.name === 'outline' || o.name === 'blush') return; const g = new THREE.BufferGeometry(), n = o.geometry.attributes.position.count, m = new Float32Array(n * 4); for (let i = 0; i < n; i++) m.set([KIND.figure, 1, 9, 0], i * 4)
      for (const k of ['position', 'normal']) g.setAttribute(k, o.geometry.attributes[k].clone()); g.setAttribute('meta', new THREE.BufferAttribute(m, 4)); g.setIndex(o.geometry.index); g.applyMatrix4(o.matrixWorld); list.push(g) })
    const body = new THREE.Mesh(mergeGeometries(list), mat); body.frustumCulled = false; scene.add(body)
    man = { light, own, eye, model, body, paints, x: 0, y: 0, z: 0, h: 1, ry: 0, rz: 0, on: 1, tint: -1 }
    if (guide === 'print') man.rt = new THREE.WebGLRenderTarget(small ? 768 : 1200, small ? 768 : 1200, { samples: small ? 2 : 4, colorSpace: THREE.NoColorSpace, generateMipmaps: true, minFilter: THREE.LinearMipmapLinearFilter })
  }
  const FULL = 4.72 - 0.2 // 模型的身高（腳底在 0.2）
  const placeMan = () => { const s = man.h / FULL; man.body.position.set(man.x, man.y - 0.2 * s, man.z); man.body.scale.setScalar(Math.max(s, 1e-4)); man.body.rotation.set(0, man.ry, man.rz); return s }
  // 只畫他站的那一塊方形，不必整個畫面都做反鋸齒
  // 俯視時投影高度變短，改用實際大小，頭和腳才不會被切掉
  const boxMan = () => { const a = project(man.x, man.y, man.z), b = project(man.x, man.y + man.h, man.z), d = camera.position.distanceTo(v3.set(man.x, man.y + man.h / 2, man.z)), n = Math.max(40, Math.abs(a.y - b.y) * 1.22, man.h * H / (2 * Math.tan(camera.fov * Math.PI / 360) * d) * 1.22); return { x: (a.x + b.x) / 2 - n / 2, y: (a.y + b.y) / 2 - n / 2, n } }
  const drawMan = (s, box) => { // 把鏡頭換算到角色的尺寸，遠近裁切等比例放大，深度就和場景一致
    const { eye, own, light, model } = man, p = new THREE.Vector3(man.x, man.y - 0.2 * s, man.z)
    eye.copy(camera); eye.near = camera.near / s; eye.far = camera.far / s; eye.position.copy(camera.position).sub(p).divideScalar(s); eye.quaternion.copy(camera.quaternion); if (box) { const o = camera.view?.enabled ? camera.view : { offsetX: 0, offsetY: 0 }; eye.setViewOffset(W, H, o.offsetX + box.x, o.offsetY + box.y, box.n, box.n) } eye.updateProjectionMatrix(); eye.updateMatrixWorld()
    model.root.rotation.set(0, man.ry, man.rz); const yaw = Math.atan2(eye.position.x, eye.position.z); light.set(-0.72, 1, 0.68).normalize().applyAxisAngle(eye.up, yaw); renderer.render(own, eye)
  }

  const bare = new THREE.Color(), tintMan = (w) => { if (man.tint === w) return; man.tint = w; for (const [now, full, b] of man.paints) now.copy(bare.setRGB(b, b, b, THREE.LinearSRGBColorSpace)).lerp(full, w) }

  const G = new THREE.WebGLRenderTarget(4, 4, { type: THREE.HalfFloatType, format: THREE.RGBAFormat, minFilter: THREE.NearestFilter, magFilter: THREE.NearestFilter, depthTexture: new THREE.DepthTexture(4, 4, THREE.UnsignedIntType), colorSpace: THREE.NoColorSpace })
  const col = (h) => { const c = new THREE.Color(); c.setStyle(h, THREE.LinearSRGBColorSpace); return new THREE.Vector3(c.r, c.g, c.b) }
  const far = reach && reachMap(reach)
  const u = { uReach: far?.t ?? null, uReachOn: far ? 1 : 0, uFront: 0, uFrontC: 0, uHush: 0, uDisc: new THREE.Vector4(), uHook: new THREE.Vector4(), uTrim: new THREE.Vector2(0, 1), uRing: new THREE.Vector2(), uOut: 1, uBlank: 0, uRim: 0, uManLit: 1, uRimC: 0, uPart: 0, uHotA: 1, uFar: 1, uG: G.texture, uD: G.depthTexture, uRes: new THREE.Vector2(), uInv: new THREE.Matrix4(), uCam: new THREE.Vector3(), uTan: 1, uDpr: 1, uTime: 0, uPitch: 5, uInkW: 1, uEdge: 1, uL1: 1, uL2: 1, uL3: 1, uSky: 1, uGround: planTex, uMan: man?.rt?.texture ?? null, uManOn: 0, uManBox: new THREE.Vector4(0, 0, 1, 1), uRoute: 0, uRouteOn: 0, uChalk: 0, uChalkId: -1, uHot: 0, uWash: 0, uPlate: 0, uRoll: -1, uFlip: 0, uGrain: 1, uFade: 0, uSolid: 0, uQuiet: 1, uTone: 1, uShift: 0,
    uClear: new THREE.Vector4(0, 0, 0, 0), uPaper: col('#E8E1CF'), uInk: col('#1F1A16'), uRed: col('#A9442B'), uOff: new THREE.Vector2() }
  const post = new THREE.ShaderMaterial({ glslVersion: THREE.GLSL3, vertexShader: 'void main(){ gl_Position = vec4(position.xy, 0., 1.); }', fragmentShader: POST_FS, uniforms: Object.fromEntries(Object.entries(u).map(([k, value]) => [k, { value }])), depthTest: true, depthFunc: THREE.AlwaysDepth, depthWrite: true })
  const U = post.uniforms, tri = new THREE.Mesh(new THREE.BufferGeometry().setAttribute('position', new THREE.BufferAttribute(new Float32Array([-1, -1, 0, 3, -1, 0, -1, 3, 0]), 3)), post)
  tri.frustumCulled = false; const quad = new THREE.Scene().add(tri), qcam = new THREE.Camera()

  let W = 1, H = 1, dpr = 1, shadowKey = ''
  canvas.addEventListener('webglcontextrestored', () => { shadowKey = '' }) // 顯示卡重置後，陰影要重畫
  const resize = (w, h) => {
    W = w; H = h; dpr = Math.min(dprMax, Math.max(1.5, devicePixelRatio || 1)); if (w < 760) dpr = Math.min(dpr, 2)
    if (w * h * dpr * dpr > 7.2e6) dpr = Math.sqrt(7.2e6 / (w * h)) // 大螢幕也不超過約 720 萬像素
    renderer.setPixelRatio(dpr); renderer.setSize(w, h, false); const x = Math.floor(w * dpr), y = Math.floor(h * dpr)
    G.setSize(x, y); U.uRes.value.set(x, y); U.uDpr.value = dpr
  }
  /** cam: { px,py,pz, tx,ty,tz, fov, ox, oy }；ox、oy 是主體往右、往上移多少（畫面比例） */
  const setCamera = (c) => {
    const far = Math.hypot(c.px - c.tx, c.py - c.ty, c.pz - c.tz); meshes.ground.scale.set(far > 45 ? 14 : 1, 1, far > 45 ? 14 : 1); camera.near = far > 60 ? far * 0.2 : 0.12; camera.far = Math.max(120, far * 1.6); camera.fov = c.fov; camera.aspect = W / H; camera.position.set(c.px, c.py, c.pz)
    if (c.ox || c.oy) camera.setViewOffset(W, H, -W * (c.ox || 0), H * (c.oy || 0), W, H); else camera.clearViewOffset()
    camera.up.set(c.ux || 0, c.uy ?? 1, c.uz || 0); camera.lookAt(c.tx, c.ty, c.tz); camera.updateProjectionMatrix(); camera.updateMatrixWorld()
    U.uInv.value.multiplyMatrices(camera.projectionMatrix, camera.matrixWorldInverse).invert(); U.uCam.value.copy(camera.position); U.uTan.value = Math.tan(c.fov * Math.PI / 360)
  }
  const render = (time = 0) => {
    U.uTime.value = time
    const ms = man && man.on > 0 && man.h > 0.002 ? placeMan() : 0; if (man) man.body.visible = !!ms
    const key = (ms ? [man.x / man.h / 2, man.z / man.h / 2, man.h, man.ry * 0.5].map((q) => q.toFixed(1)).join() : '') + rise.map((r) => r.toFixed(3)).join() + leaves.map((l) => l.rotation.y.toFixed(2)).join()
    if (gu.uShOn.value > 0 && key !== shadowKey) { shadowKey = key; gu.uShadow.value = null; renderer.setRenderTarget(shadowRT); renderer.clear(); renderer.render(scene, sunCam); gu.uShadow.value = shadowRT.depthTexture }
    if (man) man.body.visible = false; U.uManOn.value = ms && man.rt ? 1 : 0
    if (ms && man.rt) { tintMan(Math.min(1, U.uWash.value * 1.4)); renderer.setRenderTarget(man.rt); renderer.setClearColor(0x000000, 0); renderer.clear(); const b = boxMan(); U.uManBox.value.set(b.x / W, 1 - (b.y + b.n) / H, b.n / W, b.n / H); drawMan(ms, b) }
    renderer.setRenderTarget(G); renderer.setClearColor(0x000000, 1); renderer.clear(); renderer.render(scene, camera)
    renderer.setRenderTarget(null); renderer.clear(); renderer.render(quad, qcam)
    if (ms && !man.rt) drawMan(ms)
  }
  const v3 = new THREE.Vector3()
  const project = (x, y, z) => { v3.set(x, y, z).project(camera); return { x: (v3.x + 1) / 2 * W, y: (1 - v3.y) / 2 * H, front: v3.z < 1 } }
  // 游標：指到哪一棟（用外框判斷，立起多高算多高）、落在地面哪裡
  const ray = new THREE.Raycaster(), ndc = new THREE.Vector2(), flat = new THREE.Plane(new THREE.Vector3(0, 1, 0), 0), hit = new THREE.Vector3(), boxes = {}
  for (const [k, id] of Object.entries(ID)) if (id && id !== ID.city) { meshes[k].geometry.computeBoundingBox(); boxes[id] = meshes[k].geometry.boundingBox.clone() }
  const aim = (x, y) => { ray.setFromCamera(ndc.set((x / W) * 2 - 1, 1 - (y / H) * 2), camera); return ray.ray }
  const ground = (x, y) => (aim(x, y).intersectPlane(flat, hit) ? { x: hit.x, z: hit.z } : null)
  const pick = (x, y) => { const r = aim(x, y), b = new THREE.Box3(); let id = 0, near = 1e9; for (const [k, q] of Object.entries(boxes)) { b.copy(q); b.max.y *= Math.max(rise[k], 0.02); if (r.intersectBox(b, hit)) { const d = hit.distanceTo(r.origin); if (d < near) { near = d; id = +k } } } return id }
  return { boxes, ground, pick, reachLength: far?.L ?? 0, man, U, g: gu, rise, leaves, meshes, camera, resize, setCamera, render, project, paintPlan, renderer, get size() { return { W, H, dpr } } }
}

async function loadBust(url, mat, id) {
  const buf = await (await fetch(url)).arrayBuffer(), [nv, ni] = new Uint32Array(buf, 0, 4), q = new Uint16Array(buf, 16, nv * 3), pos = new Float32Array(nv * 3)
  for (let i = 0; i < nv; i++) { pos[i * 3] = q[i * 3] / 65535; pos[i * 3 + 1] = q[i * 3 + 2] / 65535; pos[i * 3 + 2] = -q[i * 3 + 1] / 65535 }
  const ao = new Uint8Array(buf, 16 + nv * 6 + ni * 2, nv), g = new THREE.BufferGeometry()
  g.setAttribute('position', new THREE.BufferAttribute(pos, 3)); g.setIndex(new THREE.BufferAttribute(new Uint16Array(buf, 16 + nv * 6, ni), 1)); g.computeVertexNormals(); g.computeBoundingBox()
  const b = g.boundingBox, s = 0.62 / (b.max.y - b.min.y); g.translate(-(b.min.x + b.max.x) / 2, -b.min.y, -(b.min.z + b.max.z) / 2); g.scale(s, s, s)
  const meta = new Float32Array(nv * 4); for (let i = 0; i < nv; i++) meta.set([KIND.figure, 0.45 + 0.68 * (ao[i] / 255) ** 1.4, id, 0], i * 4)
  g.setAttribute('meta', new THREE.BufferAttribute(meta, 4))
  return new THREE.Mesh(g, mat)
}

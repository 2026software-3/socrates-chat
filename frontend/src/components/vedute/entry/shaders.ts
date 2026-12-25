/**
 * 入口版畫的著色器。第一趟（scene）算出明暗、法線與材質；第二趟（print）把明暗換成刻線。
 * 刻線貼在石頭上（世界座標），線距以螢幕像素計，遠近都一樣細；越暗，線越粗、層數越多。
 */
const noise = /* glsl */ `
float hash(vec2 p) { p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
float noise(vec2 p) {
  vec2 i = floor(p), f = fract(p);
  f = f * f * (3. - 2. * f);
  return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y);
}
`

export const sceneVertex = /* glsl */ `
in vec4 meta; // 材質、明暗、哪一棟、繞柱子的角度
uniform float uRise[10]; // 每一棟立起多少：0 壓平成平面圖，1 站直
uniform mat4 uSunMatrix;
out vec3 vPosition; out vec3 vNormal; out vec4 vMeta; out vec4 vShadow; out float vRise;
void main() {
  int id = int(meta.z + .5);
  vec4 world = modelMatrix * vec4(position, 1.);
  float rise = uRise[id];
  // 街區還躺著的時候藏到地下，地圖上已經畫了
  world.y = id == 0 ? world.y : id == 8 && rise < .01 ? -4. : world.y * max(rise, .003) + .004;
  vRise = rise;
  vPosition = world.xyz;
  vNormal = mat3(modelMatrix) * normal;
  vMeta = meta;
  vShadow = uSunMatrix * vec4(world.xyz + normalize(vNormal) * .02, 1.);
  gl_Position = projectionMatrix * viewMatrix * world;
}
`

export const sceneFragment = /* glsl */ `
precision highp float; precision highp sampler2D;
in vec3 vPosition; in vec3 vNormal; in vec4 vMeta; in vec4 vShadow; in float vRise;
layout(location = 0) out vec4 result;
uniform vec3 uAvenue, uSun;
uniform sampler2D uShadow, uPlanMap;
uniform float uPlan, uShadowOn;
${noise}
float sunlight() {
  vec3 s = vShadow.xyz / vShadow.w * .5 + .5;
  if (s.x < 0. || s.y < 0. || s.x > 1. || s.y > 1.) return 1.;
  float sum = 0.;
  for (int i = -1; i <= 1; i++) for (int j = -1; j <= 1; j++) sum += step(s.z - .0012, texture(uShadow, s.xy + vec2(i, j) * .00055).r);
  return sum / 9.;
}
// 石塊：每塊明暗略不同，接縫是一道暗線；太遠就淡掉
float masonry(vec2 q, float high, float wide) {
  float course = floor(q.y / high);
  q.x += mod(course, 2.) * wide * .5 + hash(vec2(course, 3.)) * wide * .3;
  vec2 cell = vec2(floor(q.x / wide), course), at = vec2(fract(q.x / wide) * wide, fract(q.y / high) * high);
  vec2 soft = fwidth(q) * .7;
  float fade = smoothstep(.45, .12, max(soft.x / wide, soft.y / high));
  float joint = min(min(at.x, wide - at.x) - soft.x, min(at.y, high - at.y) - soft.y);
  return mix(1., (.86 + .18 * hash(cell)) * mix(.42, 1., step(0., joint)), fade);
}
void main() {
  vec3 n = normalize(vNormal);
  int kind = int(vMeta.x + .5);
  float sun = mix(1., sunlight(), uShadowOn);
  float ambient = .24 + .15 * n.y + .10 * max(dot(n, normalize(vec3(-.6, .1, .7))), 0.);
  float light = (ambient + max(dot(n, uSun), 0.) * sun * 1.02) * vMeta.y;
  light *= mix(.72, 1., smoothstep(0., .5, vPosition.y)); // 牆腳較暗
  vec2 wall = abs(n.x) > abs(n.z) ? vPosition.zy : vPosition.xy;
  if (kind == 1 && abs(n.y) < .5) light *= masonry(wall, .17, .42);
  if (kind == 3) light *= .62;
  if (kind == 4) light = .02;
  if (kind == 7) { float flute = vMeta.w * 20.; light *= mix(1., .66 + .42 * abs(sin(flute * 3.14159)), smoothstep(.6, .2, fwidth(flute))); }
  if (kind == 6) {
    vec2 g = vPosition.xz;
    float path = smoothstep(.62, .5, abs(dot(g, uAvenue.xy) - uAvenue.z + .12 * sin(g.x * .7)));
    float patchy = noise(g * .55) * .6 + noise(g * 2.3) * .4;
    light = .42 + .62 * sun;
    light -= .34 * smoothstep(.5, .78, patchy) * (1. - path * .55) * smoothstep(26., 12., length(g));
    light -= .12 * smoothstep(5., 12., g.x);
    vec2 u = g / vec2(22., 15.) + .5;
    float drawn = u.x > 0. && u.y > 0. && u.x < 1. && u.y < 1. ? texture(uPlanMap, vec2(u.x, 1. - u.y)).r : 0.;
    light = mix(light, 1. - drawn, uPlan);
  }
  // 還躺著的建築是平面圖上的實心
  float flat_ = kind != 6 ? step(.5, vMeta.z) * step(vMeta.z, 7.5) * (1. - smoothstep(.02, .4, vRise)) : 0.;
  result = vec4(mix(clamp(1. - light * 1.02, 0., 1.), 1.5, flat_), float(kind) + vMeta.z * 16., n.xy * .5 + .5);
  if (n.z < 0.) result.b += 2.;
}
`

export const printVertex = 'void main() { gl_Position = vec4(position.xy, 0., 1.); }'

export const printFragment = /* glsl */ `
precision highp float; precision highp sampler2D;
layout(location = 0) out vec4 result;
uniform sampler2D uScene, uDepth, uPlanMap, uGuide;
uniform vec2 uSize; uniform float uScale, uTime; // 畫布大小（實際像素）、像素比
uniform mat4 uUnproject; uniform vec3 uEye; uniform float uTan;
uniform float uPitch, uLine; // 線距與線寬（CSS 像素）
uniform float uPlan, uSky, uFar, uOutside, uPlate, uBlank, uRim, uRoute;
uniform vec4 uGuideBox; uniform float uGuideOn;
uniform vec3 uDisc; uniform vec3 uHook; uniform vec2 uHookPart; uniform vec2 uRing; // 句點、問號的鉤、外圈（半徑、畫了幾成）
uniform vec4 uClear; // 文字後面留白的橢圓
uniform vec3 uPaper, uInk, uChalk, uChalkLit;
${noise}
float cloudy(vec2 p) { float sum = 0., w = .5; for (int i = 0; i < 4; i++) { sum += w * noise(p); p = p * 2.03 + 7.1; w *= .5; } return sum; }
vec3 worldAt(vec2 uv, float depth) { vec4 h = uUnproject * vec4(uv * 2. - 1., depth * 2. - 1., 1.); return h.xyz / h.w; }
vec3 normalOf(vec4 g) {
  bool back = g.b > 1.5;
  vec2 xy = vec2(back ? g.b - 2. : g.b, g.a) * 2. - 1.;
  return vec3(xy, (back ? -1. : 1.) * sqrt(max(0., 1. - dot(xy, xy))));
}

// 離一段弧多遠：半徑 r，從 a0 往 dir 的方向，只算 lo 到 hi 之間
float arc(vec2 q, float r, float a0, float dir, float lo, float hi) {
  if (hi <= lo) return 9.;
  float u = mod((atan(q.y, q.x) - a0) * dir, 6.28318);
  if (u >= lo && u <= hi) return abs(length(q) - r);
  float a = a0 + dir * lo, b = a0 + dir * hi;
  return min(length(q - r * vec2(cos(a), sin(a))), length(q - r * vec2(cos(b), sin(b))));
}
// 問號的鉤：大弧、反向小弧、短直筆，連成一條線；uHookPart 是線從哪裡畫到哪裡
float hook(vec2 q) {
  vec2 t = uHookPart * 4.884;
  float d = arc(q, 1., 2.967, -1., t.x, min(t.y, 4.276));
  d = min(d, arc(q - vec2(.3497, -1.304), .35, 1.8326, 1., max(0., t.x - 4.276) / .35, min(t.y - 4.276, .458) / .35));
  float a = max(0., t.x - 4.734), b = t.y - 4.734;
  return b > a ? min(d, length(q - vec2(0., clamp(q.y, -1.304 - b, -1.304 - a)))) : d;
}

// 一層刻線。across：垂直於線的座標；grad：每像素走多少；width：線寬（像素）
float strokes(float across, float along, float grad, float width, float seed) {
  if (width <= .02) return 0.;
  float level = log2(max(uPitch * uScale * grad, 1e-6)), f = fract(level), spacing = exp2(floor(level));
  float u = across / spacing + (noise(vec2(along * 1.7, across * 2.) + seed) - .5) * .32, i = floor(u + .5);
  float half_ = .5 * width * uScale * mix(1., 1. - f, mod(i, 2.)) * (.72 + .56 * noise(vec2(along * 5.3 + i * 3.7, i * 1.31 + seed)));
  float dist = abs(u - i) * spacing / grad;
  return smoothstep(half_ + .55, half_ - .55, dist) * smoothstep(0., .35, half_);
}

void main() {
  vec2 frag = gl_FragCoord.xy, uv = frag / uSize, px = 1. / uSize;
  vec2 css = vec2(frag.x, uSize.y - frag.y) / uScale; // CSS 像素，原點在左上

  // 句點與問號是一扇窗：窗裡是印好的廣場，窗外是黑版
  float rim = length(css - uDisc.xy) - uDisc.z, edge = rim;
  if (uHookPart.y > uHookPart.x) { vec2 q = (css - uHook.xy) / uHook.z; edge = min(edge, (hook(vec2(q.x, -q.y)) - .27) * uHook.z); }
  float window = clamp(.5 - edge * uScale, 0., 1.);
  float plate = uPlate * (1. - window);

  vec4 g = texture(uScene, uv);
  float depth = texture(uDepth, uv).r;
  bool sky = depth >= .99999;
  int kind = int(g.g + .5) & 15;
  vec3 P = worldAt(uv, depth), V = normalize(worldAt(uv, .9) - uEye);
  float dist = length(P - uEye), pixel = 2. * uTan / uSize.y, tone = g.r, ink = 0., chalk = 0.;
  float quiet = uClear.z <= 0. ? 0. : (1. - smoothstep(.55, 1.1, length((uv - vec2(uClear.x, 1. - uClear.y)) / uClear.zw))) * (1. - window);

  // 外輪廓：深度與法線不連續的地方
  vec3 N = sky ? vec3(0.) : normalOf(g);
  float outline = 0.;
  for (int i = 0; i < 8; i++) {
    float a = float(i) * .7854;
    vec2 q = uv + vec2(cos(a), sin(a)) * px * .62 * uScale * uLine;
    vec4 g2 = texture(uScene, q);
    float d2 = texture(uDepth, q).r;
    if ((d2 >= .99999) != sky) { outline += .5; continue; }
    if (sky) continue;
    float step_ = abs(dot(worldAt(q, d2) - P, N));
    if (step_ > dist * pixel * .62 * uScale * uLine * 3.2 + .012) outline += .42;
    else outline += .30 * smoothstep(.12, .5, 1. - dot(N, normalOf(g2)));
  }
  float far = sky ? 1. : smoothstep(9., 34., dist) * uFar;
  ink = clamp(outline, 0., 1.) * mix(1., .42, far) * (.78 + .22 * noise(frag / uScale * .35));

  if (!sky) {
    bool level = abs(N.y) > .62;
    vec3 T = abs(N.x) > abs(N.z) ? vec3(0, 0, 1) : vec3(1, 0, 0), a1, a2, a3; // 三層刻線的方向
    if (level && kind != 3) { a1 = normalize(vec3(.12, 0., 1.)); a2 = normalize(vec3(1., 0., .9)); a3 = normalize(vec3(-1., 0., .8)); }
    else if (kind == 3) { a1 = T; a2 = vec3(0, 1, 0); a3 = normalize(a1 + vec3(0, 1, 0)); }
    else { a1 = vec3(0, 1, 0); a2 = normalize(vec3(0, 1, 0) + T * .9); a3 = normalize(vec3(0, 1, 0) - T * .9); }
    float facing = dot(N, V);
    if (abs(facing) < .05) facing = facing < 0. ? -.05 : .05;
    vec3 grad = dist * pixel * vec3(length(a1 - N * dot(a1, V) / facing), length(a2 - N * dot(a2, V) / facing), length(a3 - N * dot(a3, V) / facing));
    float dark = clamp(tone, 0., 1.) * mix(1., .52, far) * mix(1., .25, quiet) * mix(uOutside, 1., window);
    ink = max(ink, strokes(dot(P, a1), dot(P, level ? vec3(1, 0, 0) : T), grad.x, uLine * (.15 + 2.1 * smoothstep(.10, .85, dark)) * smoothstep(.1, .2, dark), 1.));
    ink = max(ink, strokes(dot(P, a2), dot(P, a3), grad.y, uLine * 1.9 * smoothstep(.44, 1., dark), 5.));
    ink = max(ink, strokes(dot(P, a3), dot(P, a2), grad.z, uLine * 2.1 * smoothstep(.62, 1.05, dark), 9.));
    if (kind == 4) ink = max(ink, .9 * mix(uOutside, 1., window));
    ink = max(ink, smoothstep(.3, .62, tone) * uPlan * (kind != 6 ? smoothstep(1., 1.3, tone) : 1.));
    ink *= 1. - .9 * uPlate * quiet * (1. - uPlan);
  } else { // 天空：橫線順著雲的邊彎
    vec2 q = vec2(uv.x * uSize.x / uSize.y, uv.y);
    float c1 = cloudy(q * vec2(2.1, 4.2) + vec2(uTime * .006, 0.)), c2 = cloudy(q * vec2(4.4, 9.) + 3.);
    float cloud = smoothstep(.40, .62, c1 * .72 + c2 * .34), up = smoothstep(.42, 1., uv.y);
    float dark = ((.16 + .62 * up) * (1. - cloud * .92) + cloud * .16 * smoothstep(.5, .3, c2)) * (1. - quiet);
    float y = frag.y / uScale + (c1 - .5) * 46. * (1. - up * .5), pitch = uPitch * 1.25, i = floor(y / pitch + .5);
    float width = uLine * 1.5 * smoothstep(.12, .9, dark) * (.6 + .8 * noise(vec2(uv.x * 26. + i * 5., i)));
    float shown = smoothstep(0., .02, uSky * 1.4 - hash(vec2(i, 2.)) * .36 - uv.x);
    ink = max(ink, smoothstep(.5 * width + .55 / uScale, .5 * width - .55 / uScale, abs(y - i * pitch)) * smoothstep(.08, .4, width) * shown * window);
  }

  // 蘇格拉底：另外畫好的一張圖，換成墨線印上來
  vec2 at = (uv - uGuideBox.xy) / uGuideBox.zw;
  bool inside = uGuideOn > 0. && min(at.x, at.y) > 0. && max(at.x, at.y) < 1.;
  vec4 guide = inside ? textureLod(uGuide, at, max(0., log2(1200. / max(1., uGuideBox.z * uSize.x)))) : vec4(0.);
  if (guide.a > 0.) {
    float dark = 1. - dot(guide.rgb / guide.a, vec3(.3333));
    float contour = smoothstep(.62, .85, dark);
    ink = mix(ink, max(contour, smoothstep(.07, .62, dark) * (1. - contour)), guide.a);
  }

  // 紅粉筆：粗、帶顆粒。句點外的一圈，和他走過的路
  float grit = noise(frag / uScale * .9) * .6 + noise(frag / uScale * .33) * .6;
  if (uRing.y > 0.) {
    float turn = fract(atan(css.x - uDisc.x, uDisc.y - css.y) / 6.28318 + 1.), r = uRing.x + (noise(vec2(turn * 40., 2.)) - .5) * 3.;
    float line = smoothstep(2.6, 1.4, abs(length(css - uDisc.xy) - r) / (.7 + .6 * noise(vec2(turn * 60., 7.))));
    chalk = line * smoothstep(uRing.y + .002, uRing.y - .002, turn) * smoothstep(.12, .5, grit) * (1. - guide.a);
  }
  if (kind == 6 && !sky) {
    vec2 u = vec2(P.x / 22. + .5, .5 - P.z / 15.);
    if (u.x > 0. && u.y > 0. && u.x < 1. && u.y < 1.) { // 綠：走到第幾成；藍：筆跡
      vec4 road = textureLod(uPlanMap, u, max(0., log2(dist * pixel * 100.) - .6));
      float on = road.b * smoothstep(uRoute + .004, uRoute - .004, road.g);
      chalk = max(chalk, on * smoothstep(.12, .5, grit + .1));
      ink *= 1. - on * .8;
    }
  }

  // 紙：簾紋、纖維、斑
  vec2 pp = frag / uScale;
  float grain = (noise(pp * .8) - .5) * .03 + (noise(pp * vec2(.02, .5)) - .5) * .014 + (cloudy(pp * .0022) - .5) * .045;
  vec3 plain = uPaper + grain, paper = plain - .018 * smoothstep(.96, 1., cos(pp.x * 6.2832 / 46.));
  if (uBlank > 0.) { float keep = mix(1., window, uBlank); ink *= keep; chalk *= keep; paper = mix(paper, plain, 1. - keep); }
  if (uRim > 0.) ink = max(ink, clamp(uRim * .5 * uScale - abs(rim) * uScale + .5, 0., 1.));
  vec3 printed = mix(mix(paper, uInk, clamp(ink, 0., 1.) * (.93 - .1 * noise(pp * .7))), uChalk, chalk * .9);

  // 銅版：塗了防蝕底的黑版，刻開的線露出亮面；他站在版上，所以在黑版上也是亮的
  vec3 ground = uInk + cloudy(pp * .012) * .035 + noise(vec2(pp.x * .02, pp.y * 1.4)) * .012, lit = uPaper * (.95 + .03 * noise(pp * .8));
  vec3 etched = mix(mix(ground, lit, clamp(ink, 0., 1.) * .94), uChalkLit, chalk);
  if (guide.a > 0.) etched = mix(etched, mix(mix(uPaper * .98, uInk, ink), uChalk, chalk * .95), guide.a);
  result = vec4(mix(printed, etched, plate), 1.);
}
`

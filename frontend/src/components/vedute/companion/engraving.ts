import {
  BackSide, BufferAttribute, Color, Group, Matrix4, Mesh, ShaderMaterial, Vector3, type BufferGeometry, type Object3D,
} from 'three'
import { mergeGeometries } from 'three/addons/utils/BufferGeometryUtils.js'
import { pigments, type Pigment, type PigmentName } from './pigments'

// Strokes are anchored in world space, bend around curved surfaces and follow the length of carved locks.
const vertexShader = /* glsl */ `
  varying vec3 world, surface, local; varying vec2 flow;
  void main() {
    flow = uv; local = position;
    world = (modelMatrix * vec4(position, 1.)).xyz;
    surface = normalize(normalMatrix * normal) * mat3(viewMatrix);
    gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.);
  }
`
const fragmentShader = /* glsl */ `
  varying vec3 world, surface, local; varying vec2 flow;
  uniform vec3 wash, ink, light;
  uniform float density, alpha;
  #ifdef HEM
    uniform vec3 hem;
  #endif
  float cut(float phase, float weight) {
    float aa = max(fwidth(phase), .001);
    float dist = abs(fract(phase + .5) - .5);
    float edge = min(.085 + weight * .069, .72*aa+.018);
    float stroke = 1. - smoothstep(edge - aa*.48, edge + aa*.48, dist);
    return mix(stroke, 2.*edge, smoothstep(.32, .85, aa));
  }
  void main() {
    vec3 n = normalize(surface);
    float shade = clamp(.48 - .57 * dot(n, light), 0., 1.) * density;
    float grain = fract(sin(dot(floor(world * 490.), vec3(43.1, 91.3, 14.5))) * 43758.5);
    float wobble = .09 * sin(dot(world, vec3(4.42, 5.98, 1.8))) + .035 * sin(47.*world.y + 30.*world.x);
    vec3 p = world + n * .035;
    float axis = .86*p.x + .51*p.z;
    float first = (p.y + .28*p.z - .14*p.x) / .042 + wobble;
    float second = (axis - p.y) / .060 + wobble;
    #ifdef CUT_SKIN
      first = (p.y + .22*p.z - .11*p.x)/.039 + wobble;
      shade *= smoothstep(.15,.76,shade+.18);
    #endif
    #ifdef CUT_STONE
      first = p.y/.033 + wobble;
      if (n.y>.6) {
        float contact = 1. - smoothstep(.14,.62,length(vec2(abs(p.x)-.29,p.z-.08)));
        shade = contact*.70;
        first = (p.z+.25*p.x)/.034 + wobble;
      } else shade = .39 + shade*.6;
    #endif
    #ifdef CUT_HAIR
      first = (p.x + p.z*.68 + .035*sin(p.y*17.))/.055 + wobble;
    #endif
    #ifdef CUT_LOCK
      first = flow.y * 8. + .2*sin(7.*flow.x) + flow.x*.8;
      shade = .14 + .6*shade;
    #endif
    #ifdef CUT_STRAW
      // Plaited straw is sewn in a spiral: coils follow the profile, short slanted stitches cross them.
      first = flow.y*18. + wobble*.6;
      second = flow.x*110. + abs(fract(first*.5) - .5)*2.;
      shade = .2 + .55*shade;
    #endif
    float h = cut(first, shade) * smoothstep(.10,.46,shade);
    #if !defined(CUT_HAIR) && !defined(CUT_LOCK)
      h = max(h, cut(second, shade) * smoothstep(.38,.78,shade));
      h = max(h, cut((p.y + axis)/.052, shade) * smoothstep(.58,1.,shade));
      h = max(h, cut((p.z - .44*p.x)/.04, shade) * smoothstep(.78,1.25,shade));
    #endif
    float d = shade * .128 + h * .75 + grain * .036;
    #ifdef CUT_STONE
      if (n.y>.6) {
        float r = length(world.xz);
        d += (1.-smoothstep(.003,.014,abs(r-1.63)))*.75;
        d += (1.-smoothstep(.002,.012,abs(r-1.59)))*.45;
      }
    #endif
    #ifdef HEM
      float y = local.y;
      float phi = flow.x * 6.283185;
      float fall = sin(phi*5.)*.07 + .34*sin(phi*3. + .65*y);
      float pleat = phi*3.18 + fall;
      float lengthwise = smoothstep(.89,1.10,y)*(1.-smoothstep(1.45,2.14+.24*sin(phi*7.),y));
      float groove = cut(pleat, .06) + .42*cut(pleat+.065, .02);
      d += (.4*groove + .075*pow(.5 + .5*cos(pleat*6.283185),6.))*lengthwise;
      d += .45*cut(2.3*y+.55*sin(phi-.8),.1)*smoothstep(2.,2.48,y);
      if (y>.738 && y<.88) {
        // A repeating angular fret wrapped around the hem: one recessed key per repeat.
        vec2 g = vec2(fract(flow.x*22.),(y-.738)/.142);
        float dist = min(abs(g.y-.055),abs(g.y-.945));
        float motif = min(max(abs(g.y-.23),g.x-.70),max(abs(g.x-.70),abs(g.y-.39)-.16));
        motif=min(motif,max(abs(g.y-.55),abs(g.x-.525)-.175));
        motif=min(motif,max(abs(g.x-.14),abs(g.y-.50)-.27));
        motif=min(motif,max(abs(g.y-.77),abs(g.x-.5)-.36));
        motif=min(motif,max(abs(g.x-.86),abs(g.y-.50)-.27));
        motif=min(motif,max(abs(g.y-.23),.86-g.x));
        float pattern = 1.-smoothstep(.024,.08,min(dist,motif));
        gl_FragColor=vec4(mix(mix(wash,hem,pattern),ink,d*.6),1.);
        return;
      }
    #endif
    gl_FragColor = vec4(mix(wash,ink,d), alpha);
  }
`

const cuts = {
  skin: { CUT_SKIN: '' },
  hair: { CUT_HAIR: '' },
  lock: { CUT_LOCK: '' },
  stone: { CUT_STONE: '' },
  straw: { CUT_STRAW: '' },
}

// The shaders write display values directly, so keep the colours as authored.
const paint = (color: string) => ({ value: new Color(color).convertLinearToSRGB() })

/** What a finished part needs from the page: the shared lamp and the value of a colour token. */
export type Studio = { light: Vector3; color: (token: string) => string }

function surfaceMaterial(name: PigmentName, { light, color }: Studio) {
  const { wash, hatch, cut, hem, opacity = 1 }: Pigment = pigments[name]
  return new ShaderMaterial({
    vertexShader,
    fragmentShader,
    defines: { ...(cut && cuts[cut]), ...(hem && { HEM: '' }) },
    transparent: opacity < 1,
    depthWrite: opacity === 1,
    uniforms: {
      wash: paint(color(wash)), ink: paint(color('color-ink')), light: { value: light }, density: { value: hatch }, alpha: { value: opacity },
      ...(hem && { hem: paint(color(hem)) }),
    },
  })
}

// Expand in camera space, so flattened shapes such as the sash still get an even rim.
function outlineMaterial({ color }: Studio) {
  return new ShaderMaterial({
    side: BackSide,
    uniforms: { ink: paint(color('color-ink')) },
    vertexShader: /* glsl */ `
      attribute float rim;
      void main() {
        vec4 eye = modelViewMatrix * vec4(position,1.);
        eye.xy += normalize(normalMatrix * normal).xy * rim * .014;
        gl_Position = projectionMatrix * eye;
      }
    `,
    fragmentShader: 'uniform vec3 ink; void main(){ gl_FragColor = vec4(ink,1.); }',
  })
}

function merge(geometries: BufferGeometry[]) {
  const merged = mergeGeometries(geometries)
  if (!merged) throw new Error('Part geometries cannot be merged')
  return merged
}

/** Engraves a finished part: one mesh per pigment plus a single outline, however many shapes it was built from. */
export function print(part: Object3D, studio: Studio) {
  part.updateMatrixWorld(true)
  const toPart = new Matrix4().copy(part.matrixWorld).invert()
  const surfaces = new Map<PigmentName, BufferGeometry[]>()
  const rims: BufferGeometry[] = []
  for (const node of part.getObjectsByProperty('isMesh', true) as Mesh<BufferGeometry>[]) {
    const pigment = node.userData.pigment as PigmentName
    const geometry = node.geometry.applyMatrix4(new Matrix4().multiplyMatrices(toPart, node.matrixWorld))
    const { count } = geometry.getAttribute('position')
    if (!geometry.index) geometry.setIndex(Array.from({ length: count }, (_, i) => i))
    if (!geometry.hasAttribute('uv')) geometry.setAttribute('uv', new BufferAttribute(new Float32Array(count * 2), 2))
    surfaces.set(pigment, [...(surfaces.get(pigment) ?? []), geometry])
    const { rim } = pigments[pigment]
    if (rim) {
      const outline = geometry.clone()
      outline.setAttribute('rim', new BufferAttribute(new Float32Array(count).fill(rim), 1))
      rims.push(outline)
    }
  }
  const printed = new Group()
  for (const [pigment, geometries] of surfaces) {
    const surface = new Mesh(merge(geometries), surfaceMaterial(pigment, studio))
    surface.name = pigment
    printed.add(surface)
  }
  if (rims.length) {
    const outline = new Mesh(merge(rims), outlineMaterial(studio))
    outline.name = 'outline'
    printed.add(outline)
  }
  return printed
}

export function release(tree: Object3D) {
  for (const node of tree.getObjectsByProperty('isMesh', true) as Mesh<BufferGeometry, ShaderMaterial>[]) {
    node.geometry.dispose()
    node.material.dispose()
  }
}

import { BackSide, Color, Mesh, ShaderMaterial } from 'three'
import { linework } from './linework.js'
import { skin } from './shapes.js'

// The source palette identifies the different surfaces of the restored model.
// Each recipe specifies paper wash, hatch density, and outline weight.
const ink = '#1f1a16'
const recipes = {
  '#4a4038': ['#4a4038', 0, 0],
  '#f0e4c4': ['#f0e4c4', 0, 0],
  '#9b7858': ['#85694c', 0, 0],
  [skin]: ['#f0dcc0', 0.64, 1],
  '#d4d0c4': ['#fff9ea', 0.76, 0.78],
  '#eee2c9': ['#faf3de', 0.83, 0.95],
  '#879687': ['#81a08a', 1.12, 1],
  '#c5a66b': ['#b0862f', 0.4, 0.6],
  '#b39861': ['#c59940', 0.48, 0.7],
  '#d5aa60': ['#ba9143', 0.65, 0.65],
  '#293b44': ['#34557a', 1.3, 1],
  '#41414b': ['#53627a', 1.1, 1],
  '#715542': ['#866448', 1.12, 0.8],
  '#8b6c4e': ['#ad8553', 0.9, 0.75],
  '#fff9f0': ['#fffcf2', 0, 0.75],
  '#685341': ['#75552a', 0.7, 0.7],
  '#29252b': [ink, 0, 0],
  '#ffffff': ['#ffffff', 0, 0],
  '#e89987': ['#c97456', 0, 0],
  '#d8937e': ['#dba58b', 0.65, 0],
  '#754b46': [ink, 0, 0],
  '#735a36': ['#705025', 0.8, 0.6],
  '#ded8cd': ['#e8e1cf', 1, 1],
}

// Like the Forum's copperplate shader, the strokes are anchored in world
// space. Bend them around curved cheeks and follow the UVs of carved locks.
const vertex = /* glsl */ `
  varying vec3 world, surface, local; varying vec2 flow;
  void main() {
    flow = uv; local = position;
    world = (modelMatrix * vec4(position, 1.)).xyz;
    surface = normalize(normalMatrix * normal) * mat3(viewMatrix);
    gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.);
  }
`
const fragment = /* glsl */ `
  varying vec3 world, surface, local; varying vec2 flow;
  uniform vec3 wash, ink;
  uniform float density, alpha, hair, stone, strand, robe, flesh;
  float cut(float phase, float weight) {
    float aa = max(fwidth(phase), .001);
    float dist = abs(fract(phase + .5) - .5);
    float edge = min(.085 + weight * .069, .72*aa+.018);
    float stroke = 1. - smoothstep(edge - aa*.48, edge + aa*.48, dist);
    return mix(stroke, 2.*edge, smoothstep(.32, .85, aa));
  }
  void main() {
    vec3 n = normalize(surface);
    float light = dot(n, normalize(vec3(-.72, 1., .68)));
    float shade = clamp(.48 - .57 * light, 0., 1.) * density;
    float grain = fract(sin(dot(floor(world * 490.), vec3(43.1, 91.3, 14.5))) * 43758.5);
    float wobble = .09 * sin(dot(world, vec3(4.42, 5.98, 1.8))) + .035 * sin(47.*world.y + 30.*world.x);
    vec3 p = world + n * .035;
    float axis = .86*p.x + .51*p.z;
    float bend = .28*p.z - .14*p.x;
    float first = (p.y + bend) / .039 + wobble;
    float second = (axis - p.y) / .060 + wobble;
    if(flesh > .5) {
      first = (p.y + .22*p.z - .11*p.x)/.035 + wobble;
      shade *= smoothstep(.15,.76,shade+.18);
    }
    if (stone > .5) {
      first = p.y/.033 + wobble;
      if(n.y>.6) {
        float contact = 1. - smoothstep(.14,.62,length(vec2(abs(p.x)-.29,p.z-.08)));
        shade = contact*.70;
        first = (p.z+.25*p.x)/.034 + wobble;
      } else shade = .39 + shade*.6;
    }
    if (hair > .5) {
      first = (p.x + p.z*.68 + .035*sin(p.y*17.))/.032 + wobble;
      if (strand > .5) {
        first = flow.y * 15. + .2*sin(7.*flow.x) + flow.x*.8;
        shade = .16 + .66*shade;
      }
    }
    float h = cut(first, shade) * smoothstep(.10,.46,shade);
    h = max(h, cut(second, shade) * smoothstep(.38,.78,shade));
    h = max(h, cut((p.y + axis)/.052, shade) * smoothstep(.58,1.,shade));
    h = max(h, cut((p.z - .44*p.x)/.04, shade) * smoothstep(.78,1.25,shade));
    float d = shade * .128 + h * .75 + grain * .036;
    if (stone>.5 && n.y>.6) {
      float r = length(world.xz);
      d += (1.-smoothstep(.003,.014,abs(r-1.63)))*.75;
      d += (1.-smoothstep(.002,.012,abs(r-1.59)))*.45;
    }
    // 0 = other garment, 1 = classic robe, 2 = gold-trimmed robe.
    if (robe>.5) {
      float y = local.y;
      float phi = flow.x * 6.283185;
      float fall = sin(phi*5.)*.07 + .34*sin(phi*3. + .65*y);
      float pleat = phi*3.18 + fall;
      float lengthwise = smoothstep(.89,1.10,y)*(1.-smoothstep(1.45,2.14+.24*sin(phi*7.),y));
      float groove = cut(pleat, .06) + .42*cut(pleat+.065, .02);
      d += (.4*groove + .075*pow(.5 + .5*cos(pleat*6.283185),6.))*lengthwise;
      d += .45*cut(2.3*y+.55*sin(phi-.8),.1)*smoothstep(2.,2.48,y);

      if (y>.738 && y<.88) {
        // A repeating angular fret wrapped around the lathed hem.
        vec2 g = vec2(fract(flow.x*22.),(y-.738)/.142);
        float dist = min(abs(g.y-.055),abs(g.y-.945));
        // Follow a single recessed key from the left edge to the right.
        float motif = min(max(abs(g.y-.23),g.x-.70),max(abs(g.x-.70),abs(g.y-.39)-.16));
        motif=min(motif,max(abs(g.y-.55),abs(g.x-.525)-.175));
        motif=min(motif,max(abs(g.x-.14),abs(g.y-.50)-.27));
        motif=min(motif,max(abs(g.y-.77),abs(g.x-.5)-.36));
        motif=min(motif,max(abs(g.x-.86),abs(g.y-.50)-.27));
        motif=min(motif,max(abs(g.y-.23),.86-g.x));
        float pattern = 1.-smoothstep(.024,.08,min(dist,motif));
        vec3 pigment = robe > 1.5 ? vec3(.69,.52,.19) : vec3(.23,.39,.33);
        gl_FragColor=vec4(mix(mix(wash,pigment,pattern),ink,d*.6),1.);
        return;
      }
    }
    gl_FragColor = vec4(mix(wash,ink,d), alpha);
  }
`

// Expand in camera space, so a flattened mesh (e.g. the sash) still gets
// an even rim. Each shell shares its owner's geometry and disposal lifetime.
function outline(width) {
  return new ShaderMaterial({
    side: BackSide,
    uniforms: { width: { value: width }, ink: { value: new Color(ink).convertLinearToSRGB() } },
    vertexShader: /* glsl */ `
      uniform float width;
      void main() {
        vec4 eye = modelViewMatrix * vec4(position,1.);
        vec3 n = normalize(normalMatrix * normal);
        eye.xy += n.xy * width * .014;
        gl_Position = projectionMatrix * eye;
      }
    `,
    fragmentShader: 'uniform vec3 ink; void main(){ gl_FragColor = vec4(ink,1.); }',
  })
}

export function engrave(root) {
  linework(root)
  const surfaces = root.getObjectsByProperty('isMesh', true)
  for (const object of surfaces) {
    // The print gets drawn folds on the lathed fabric instead of raised ridges.
    if (object.name === 'pleat') {
      object.visible = false
      continue
    }
    const original = object.material
    const color = '#' + original.color.getHexString()
    const [wash, density, weight] = recipes[color] ?? [color, 0.85, 0.75]
    const hair = color === '#d4d0c4'
    const stone = color === '#ded8cd'
    const robe = object.geometry.type === 'LatheGeometry' && root.name.startsWith('robe_')
    object.material = new ShaderMaterial({
      vertexShader: vertex,
      fragmentShader: fragment,
      transparent: original.transparent,
      depthWrite: original.depthWrite,
      uniforms: {
        ink: { value: new Color(ink).convertLinearToSRGB() },
        wash: { value: new Color(wash).convertLinearToSRGB() },
        alpha: { value: original.opacity },
        density: { value: density },
        hair: { value: Number(hair) },
        stone: { value: Number(stone) },
        strand: { value: Number(object.geometry.type === 'TubeGeometry') },
        robe: { value: robe ? (root.name === 'robe_trim' ? 2 : 1) : 0 },
        flesh: { value: Number(color === skin) },
      },
    })
    original.dispose()
    if (weight) object.add(new Mesh(object.geometry, outline(weight)))
  }
}

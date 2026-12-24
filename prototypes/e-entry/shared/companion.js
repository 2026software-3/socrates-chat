import{BackSide as e,BoxGeometry as t,BufferAttribute as n,BufferGeometry as r,CatmullRomCurve3 as i,Color as a,CylinderGeometry as o,Float32BufferAttribute as s,Group as c,LatheGeometry as l,Matrix4 as u,Mesh as d,ShaderMaterial as f,Shape as p,ShapeGeometry as m,SphereGeometry as h,SplineCurve as ee,TorusGeometry as te,TubeGeometry as g,Vector2 as _,Vector3 as v}from"three";import{mergeGeometries as ne}from"three/addons/utils/BufferGeometryUtils.js";const y=[-1,1];function b(e,{position:t,rotation:n,scale:r}){t&&e.position.fromArray(t),n&&e.rotation.fromArray(n),r&&e.scale.fromArray(r)}function x(e,t={}){let n=new c;return b(n,t),e.add(n),n}function S(e,t,n,r={}){let i=new d(t);return i.userData.pigment=n,b(i,r),e.add(i),i}function C(e,t,n,r,i){let a=Math.max(...r),o=a>.45?32:a>.25?24:a>.18?20:10;return S(e,new h(1,o,Math.round(o*.7)),t,{position:n,scale:r,rotation:i})}function w(e,t,n,r,i={}){return S(e,new te(n,r,6,n>.4?48:28),t,i)}function T(e,t,n,r={},i=40){return S(e,new l(n.map(([e,t])=>new _(e,t)),i),t,r)}const E=(e,t=!1)=>new i(e.map(e=>new v(...e)),t);function D(e,t,n,r,i=!1){let a=Math.min(40,r.length*5);return S(e,new g(E(r,i),a,n,6,i),t)}function O(e,t,n,r){let i=E(r),a=n>.02?18:14,o=n>.02?8:4,s=new g(i,a,n,o),c=s.getAttribute(`position`),l=new v;for(let e=0;e<=a;e++){let t=i.getPointAt(e/a),n=.04+.96*Math.max(0,Math.sin(Math.PI*e/a))**.55;for(let r=0;r<=o;r++){let i=e*(o+1)+r;l.fromBufferAttribute(c,i).lerp(t,1-n),c.setXYZ(i,l.x,l.y,l.z)}}return s.computeVertexNormals(),S(e,s,t)}const k=[0,3.65,0],A=[1.08,1,1],j={x:.35,y:.05,size:.88},M=e=>[e*.29,0,0];function N(e,t){return x(e,{position:[.64*t,2.39,0],rotation:[0,0,.17*t]})}const P=(e,t)=>.92*Math.sqrt(Math.max(0,1-e*e-(t/1.03)**2));function F(e,t){let n=t*j.x,r=x(e,{position:[n,j.y,P(n,j.y)],rotation:[0,t*.12,0]});r.scale.setScalar(j.size),C(r,`eye`,[0,0,0],[.155,.205,.045]),C(r,`iris`,[0,0,.041],[.084,.137,.03]),C(r,`ink`,[0,-.008,.063],[.043,.097,.014]),C(r,`white`,[-.022,.044,.078],[.023,.03,.009]);let i=x(r,{position:[0,t<0?.335:.285,-.025],rotation:[0,0,-t*.17]});O(i,`lock`,.053,[[-.19*t,.008,.017],[-.06*t,.037,.005],[.088*t,.024,-.018],[.22*t,-.052,-.094]]),O(i,`softInk`,.006,[[-.18*t,.012,.04],[-.06*t,.025,.055],[.088*t,.009,.021],[.2*t,-.036,-.06]])}function I(e){let t=.17,n=e=>new p().moveTo(-.17,.024).bezierCurveTo(-.0816,e,t*.48,e,t,.024).getPoints(16),i=n(-.039),a=n(-.063),o=[],c=[];i.forEach((e,t)=>{for(let{x:n,y:r}of[e,a[t]])o.push(n,r-.43,P(n,r-.43)+.008);let n=2*t;t&&c.push(n-2,n-1,n,n,n-1,n+1)});let l=new r;l.setAttribute(`position`,new s(o,3)),l.setIndex(c),l.computeVertexNormals(),S(e,l,`ink`)}function L(e){let t=(t,n,r)=>C(e,`hair`,t,n,r);t([0,-.01,-.64],[.9,.74,.34]);for(let e of y)t([.92*e,.16,-.23],[.16,.4,.46],[0,0,-.16*e]),t([.49*e,-.51,.59],[.23,.39,.27],[0,-.2*e,-.22*e]),t([.3*e,-.77,.52],[.29,.32,.32],[0,0,-.25*e]),t([.16*e,-.325,.88],[.2,.071,.085],[0,0,-.18*e]);t([0,-.9,.43],[.4,.3,.32]);for(let t of[-.6,-.36,-.12,.12,.36,.6]){let n=e=>-.64-.35*Math.sqrt(Math.max(0,1-(t/.9)**2-((e+.01)/.74)**2)),r=Math.sign(t)*.05;O(e,`lock`,.075,[[t*.86,.36,n(.36)],[t+r,.08,n(.08)],[t-r,-.2,n(-.2)],[t*.94+r,-.44,n(-.44)],[t*.86-r,-.68,-.68]])}O(e,`lock`,.065,[[0,-.635,.66],[.012,-.726,.797],[-.014,-.8,.827],[0,-.905,.8]]);let n=[[.062,[[.006,-.313,.936],[.105,-.304,.97],[.245,-.361,.93],[.35,-.36,.88],[.377,-.301,.86]]],[.103,[[.72,-.28,.57],[.655,-.41,.736],[.555,-.59,.818],[.608,-.71,.78],[.532,-.79,.772]]],[.102,[[.48,-.403,.79],[.415,-.586,.847],[.49,-.74,.823],[.374,-.9,.784],[.431,-.998,.699]]],[.108,[[.32,-.536,.748],[.254,-.7,.855],[.317,-.862,.811],[.225,-1.044,.76],[.276,-1.113,.676]]],[.105,[[.07,-.637,.693],[.124,-.755,.79],[.077,-.9,.825],[.113,-1.083,.763],[.044,-1.174,.605]]],[.075,[[.93,.06,.24],[.94,-.08,.3],[.88,-.22,.38],[.85,-.34,.45],[.74,-.44,.58]]],[.07,[[.95,.02,.17],[.93,-.14,.22],[.9,-.28,.3],[.81,-.42,.42],[.72,-.56,.5]]],[.089,[[.82,.5,-.066],[.938,.478,.086],[1.003,.35,.066],[.93,.236,.17],[.965,.117,.17]]],[.095,[[.97,.47,-.2],[1.08,.3,-.16],[1.03,.12,-.24],[1.06,-.06,-.2],[.96,-.24,-.26]]],[.095,[[.9,.46,-.46],[1.03,.26,-.46],[.97,.06,-.52],[.99,-.14,-.46],[.86,-.34,-.5]]]];for(let t of y)for(let[r,i]of n)O(e,`lock`,r,i.map(([e,n,r])=>[t*e,n,r]))}function re(e){let t=x(e,{position:k,scale:A});C(t,`skin`,[0,0,0],[1,1.03,.92]);for(let n of y){C(t,`skin`,[.97*n,-.02,0],[.145,.21,.135]),C(t,`innerEar`,[.994*n,-.02,.11],[.07,.12,.025]),S(t,new h(1,20,12),`blush`,{position:[.56*n,-.27,.755],rotation:[0,.52*n,0],scale:[.17,.075,.016]}),F(t,n);let r=N(e,n);C(r,`skin`,[0,-.74,.025],[.162,.24,.175]),C(r,`skin`,[-.125*n,-.73,.1],[.07,.11,.085]),C(x(e,{position:M(n)}),`skin`,[0,.65,0],[.15,.36,.17])}C(t,`skin`,[0,-.17,P(0,-.17)+.034],[.155,.155,.155]),I(t);for(let[e,n]of[[.47,.29],[.525,.19]])O(t,`crease`,.005,Array.from({length:8},(t,r)=>{let i=(r/7-.5)*2*n,a=e+.013*Math.cos(12*i);return[i,a,P(i,a)+.001]}));L(t),C(e,`skin`,[0,2.65,0],[.19,.24,.19])}const R=(e=>e)({skin:{wash:`companion-skin`,hatch:.6,rim:1,cut:`skin`},innerEar:{wash:`companion-inner-ear`,hatch:.5,rim:0},blush:{wash:`companion-blush`,hatch:0,rim:0,opacity:.42},hair:{wash:`companion-hair`,hatch:.5,rim:.78,cut:`hair`},lock:{wash:`companion-hair`,hatch:.62,rim:.78,cut:`lock`},eye:{wash:`companion-eye`,hatch:0,rim:.75},iris:{wash:`companion-iris`,hatch:.6,rim:.7},ink:{wash:`color-ink`,hatch:0,rim:0},softInk:{wash:`color-ink-soft`,hatch:0,rim:0},crease:{wash:`companion-crease`,hatch:0,rim:0},white:{wash:`color-surface`,hatch:0,rim:0},linen:{wash:`companion-linen`,hatch:.75,rim:.95},linenSageHem:{wash:`companion-linen`,hatch:.75,rim:.95,hem:`color-aerugo`},linenGoldHem:{wash:`companion-linen`,hatch:.75,rim:.95,hem:`color-ochra-graphic`},shirt:{wash:`companion-eye`,hatch:.6,rim:.75},lapel:{wash:`companion-lapel`,hatch:.7,rim:.75},sage:{wash:`companion-sage`,hatch:.9,rim:1},ivory:{wash:`color-ochra-wash`,hatch:0,rim:0},leather:{wash:`companion-leather`,hatch:.9,rim:.8},strap:{wash:`companion-strap`,hatch:.8,rim:.75},rubber:{wash:`companion-rubber`,hatch:.6,rim:.75},navy:{wash:`companion-navy`,hatch:.9,rim:1},glass:{wash:`color-caeruleum`,hatch:1.1,rim:1},gold:{wash:`color-ochra-graphic`,hatch:.4,rim:.65},bronze:{wash:`companion-bronze`,hatch:.7,rim:.6},leaf:{wash:`companion-leaf`,hatch:.55,rim:.7},olive:{wash:`companion-olive`,hatch:.4,rim:.6},straw:{wash:`companion-straw`,hatch:.7,rim:.8,cut:`straw`},stone:{wash:`color-paper`,hatch:1,rim:1,cut:`stone`}}),ie={skin:{CUT_SKIN:``},hair:{CUT_HAIR:``},lock:{CUT_LOCK:``},stone:{CUT_STONE:``},straw:{CUT_STRAW:``}},z=e=>({value:new a(e).convertLinearToSRGB()});function ae(e,{light:t,color:n}){let{wash:r,hatch:i,cut:a,hem:o,opacity:s=1}=R[e];return new f({vertexShader:`
  varying vec3 world, surface, local; varying vec2 flow;
  void main() {
    flow = uv; local = position;
    world = (modelMatrix * vec4(position, 1.)).xyz;
    surface = normalize(normalMatrix * normal) * mat3(viewMatrix);
    gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.);
  }
`,fragmentShader:`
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
`,defines:{...a&&ie[a],...o&&{HEM:``}},transparent:s<1,depthWrite:s===1,uniforms:{wash:z(n(r)),ink:z(n(`color-ink`)),light:{value:t},density:{value:i},alpha:{value:s},...o&&{hem:z(n(o))}}})}function oe({color:t}){return new f({side:e,uniforms:{ink:z(t(`color-ink`))},vertexShader:`
      attribute float rim;
      void main() {
        vec4 eye = modelViewMatrix * vec4(position,1.);
        eye.xy += normalize(normalMatrix * normal).xy * rim * .014;
        gl_Position = projectionMatrix * eye;
      }
    `,fragmentShader:`uniform vec3 ink; void main(){ gl_FragColor = vec4(ink,1.); }`})}function B(e){let t=ne(e);if(!t)throw Error(`Part geometries cannot be merged`);return t}function V(e,t){e.updateMatrixWorld(!0);let r=new u().copy(e.matrixWorld).invert(),i=/* @__PURE__ */ new Map,a=[];for(let t of e.getObjectsByProperty(`isMesh`,!0)){let e=t.userData.pigment,o=t.geometry.applyMatrix4(new u().multiplyMatrices(r,t.matrixWorld)),{count:s}=o.getAttribute(`position`);o.index||o.setIndex(Array.from({length:s},(e,t)=>t)),o.hasAttribute(`uv`)||o.setAttribute(`uv`,new n(new Float32Array(s*2),2)),i.set(e,[...i.get(e)??[],o]);let{rim:c}=R[e];if(c){let e=o.clone();e.setAttribute(`rim`,new n(new Float32Array(s).fill(c),1)),a.push(e)}}let o=new c;for(let[e,n]of i){let r=new d(B(n),ae(e,t));r.name=e,o.add(r)}if(a.length){let e=new d(B(a),oe(t));e.name=`outline`,o.add(e)}return o}function H(e){for(let t of e.getObjectsByProperty(`isMesh`,!0))t.geometry.dispose(),t.material.dispose()}const U=.9+.1*j.size,W=e=>t=>{let n=x(t,{position:[0,j.y,1.04]});for(let t of y){let r=x(n,{position:[j.x*t,0,0]});r.scale.setScalar(U),e(r),D(n,`bronze`,.017,[[(j.x+.23*U)*t,.05,0],[.79*t,.05,-.31],[1.06*t,.01,-.72],[1.1*t,-.06,-1]])}let r=j.x-.235*U;D(n,`bronze`,.017,[[-r,.035,0],[0,.075,.035],[r,.035,0]])},G=W(e=>{w(e,`bronze`,.235,.019)}),K=W(e=>{D(e,`bronze`,.034,[[-.23,-.12,0],[-.23,.12,0],[-.15,.17,0],[.15,.17,0],[.23,.12,0],[.23,-.12,0],[.14,-.17,0],[-.14,-.17,0]],!0),C(e,`glass`,[0,0,0],[.232,.17,.018])});function q(e){for(let t of y){let n=x(e,{position:[1.02*t,-.18,.14]});C(n,`gold`,[0,0,0],[.051,.051,.051]),w(n,`gold`,.11,.023,{position:[.025*t,-.13,0],rotation:[0,.28*t,0]})}}const J=[Math.PI/2,0,0];function Y(e,t,n,r){let i=new ee(n.map(([e,t])=>new _(e,t))).getPoints(28);for(let e of i)e.x=Math.max(0,e.x);return S(e,new l(i,44),t,{scale:[1,1,r]}),i}function X(e){for(let t of y){let n=N(e,t);C(n,`skin`,[0,-.32,0],[.21,.49,.235]),C(n,`linen`,[0,-.1,0],[.245,.26,.26])}}const se=[[0,.6],[.62,.6],[.71,.66],[.69,.85],[.59,1.42],[.53,1.85],[.55,2.28],[.52,2.43],[.37,2.54],[.18,2.58],[0,2.58]];function Z(e,t){Y(e,t,se,.69),w(e,`sage`,.694,.028,{position:[0,.7,0],rotation:J,scale:[1,.69,1]}),C(e,`sage`,[.22,2.16,.37],[.14,.57,.055],[0,0,-.58]),C(e,`sage`,[.5,2.37,-.005],[.17,.25,.37],[0,0,-.35]),X(e);let n=x(e,{position:[.398,2.29,.433],rotation:[0,.17,0]});C(n,`gold`,[0,0,0],[.091,.091,.03]),w(n,`softInk`,.074,.007,{position:[0,0,.019]});for(let e=0;e<8;e++){let t=e*Math.PI/4;C(n,`ivory`,[Math.sin(t)*.04,Math.cos(t)*.04,.028],[.009,.021,.005],[0,0,-t])}C(n,`softInk`,[0,0,.032],[.016,.016,.01])}const ce=e=>Z(e,`linenSageHem`);function Q(e){Z(e,`linenGoldHem`),w(e,`gold`,.25,.023,{position:[0,2.565,0],rotation:J,scale:[1,.75,1]});for(let t of y)D(e,`gold`,.014,[[.43*t,2.36,.235],[.4*t,1.95,.258],[.42*t,1.4,.294],[.5*t,.76,.35]])}function le(e){Y(e,`linen`,[[0,.72],[.5,.72],[.56,.76],[.54,1],[.49,1.5],[.47,1.8],[.51,2.25],[.5,2.43],[.37,2.54],[.18,2.58],[0,2.58]],.67),w(e,`strap`,.484,.02,{position:[0,1.62,0],rotation:J,scale:[1,.68,1]}),D(e,`softInk`,.009,[[0,2.42,.335],[0,2.3,.347],[0,2.14,.343]]);for(let t of y)D(e,`strap`,.016,[[0,1.62,.34],[.05*t,1.5,.353],[.08*t,1.32,.352]]);X(e)}function ue(e,t){function n(e,n){let r=0;for(let e=1;e<t.length;e++){let i=t[e-1],a=t[e],o=(n-i.y)/(a.y-i.y);o>=0&&o<=1&&(r=Math.max(r,i.x+o*(a.x-i.x)))}return .65*Math.sqrt(Math.max(.002,r*r-e*e))+.016}function r(t,r,i=0){let a=new m(new p(t.map(([e,t])=>new _(e,t)))).toNonIndexed(),o=a.getAttribute(`position`),c=[];function l(e,t,r,a){if(!a){for(let{x:a,y:o}of[e,t,r])c.push(a,o,n(a,o)+i);return}let o=e.clone().lerp(t,.5),s=t.clone().lerp(r,.5),u=r.clone().lerp(e,.5);l(e,o,u,a-1),l(o,t,s,a-1),l(u,s,r,a-1),l(o,s,u,a-1)}let u=e=>new _().set(o.getX(e),o.getY(e));for(let e=0;e<o.count;e+=3)l(u(e),u(e+1),u(e+2),3);a.deleteAttribute(`uv`),a.deleteAttribute(`normal`),a.setAttribute(`position`,new s(c,3)),a.computeVertexNormals(),S(e,a,r)}let i=(e,t)=>[e,t,n(e,t)+.008];r([[-.17,2.55],[.17,2.55],[.1,1.94],[-.1,1.94]],`shirt`);for(let t of y)r([[.19*t,2.53],[.34*t,2.35],[.22*t,2.25],[.27*t,2.18],[0,1.99]],`lapel`,.014),D(e,`lapel`,.017,[i(.3*t,1.78),i(.44*t,1.8)]);for(let t of[1.86,1.67])C(e,`gold`,[0,t,n(0,t)+.005],[.027,.027,.013]);D(e,`softInk`,.005,[-.38,-.2,0,.2,.38].map(e=>i(e,1.49)))}function de(e){let t=Y(e,`linen`,[[0,1.38],[.4,1.38],[.55,1.43],[.58,1.6],[.57,1.98],[.55,2.32],[.51,2.46],[.37,2.56],[.21,2.59],[0,2.59]],.65);w(e,`linen`,.22,.055,{position:[0,2.58,0],rotation:J,scale:[1,.7,1]}),ue(e,t),C(e,`sage`,[0,1.43,0],[.52,.25,.32]);for(let t of y){S(e,new h(1,28,20,0,Math.PI*2,0,Math.acos((.54-.99)/.64)),`sage`,{position:[.29*t,.99,0],scale:[.23,.64,.245]});let n=N(e,t);C(n,`linen`,[0,-.32,0],[.21,.49,.235]),S(n,new o(.168,.17,.075,24),`lapel`,{position:[0,-.64,0]})}}function fe(e){let t=(e,t)=>{let n=t*Math.PI;return new v(e*Math.sin(n)*.98,.62+.05*t,Math.cos(n)*(t<.5?.83:.88))};for(let n of y){D(e,`bronze`,.017,Array.from({length:9},(e,r)=>t(n,.05+r/8*.95).toArray()));for(let r=0;r<12;r++){let i=.05+r*.077,a=t(n,i),o=t(n,Math.max(0,i-.04)).sub(t(n,i+.04)).normalize(),s=new v(a.x,0,a.z).normalize(),c=o.addScaledVector(new v(0,1,0),r%2?.75:-.5).addScaledVector(s,.22).normalize(),l=s.addScaledVector(c,-s.dot(c)).normalize(),d=x(e,{position:a.addScaledVector(l,.02).addScaledVector(c,.1).toArray()});d.setRotationFromMatrix(new u().makeBasis(new v().crossVectors(c,l),c,l)),C(d,`leaf`,[0,0,0],[.056,.15,.018])}for(let r of[.16,.39,.62]){let i=t(n,r);C(e,`olive`,[i.x*1.06,i.y-.07,i.z*1.06],[.045,.058,.045])}}}function pe(e){T(e,`navy`,[[.8,.6],[.97,.57],[.985,.62],[.95,.84],[.84,1.06],[.5,1.12]],{scale:[1,1,.9]});let n=x(e,{position:[0,1.13,0],rotation:[-.1,0,0]});S(n,new t(1.8,.065,1.8),`navy`,{rotation:[0,Math.PI/4,0]}),C(n,`gold`,[0,.05,0],[.07,.04,.07]),D(n,`gold`,.018,[[0,.06,0],[.5,.05,.12],[.98,.05,.24],[1.06,-.02,.26],[1.06,-.2,.26]]),C(n,`gold`,[1.06,-.22,.26],[.045,.045,.045]),T(n,`gold`,[[0,-.5],[.075,-.5],[.06,-.36],[.035,-.23],[0,-.22]],{position:[1.06,0,.26]},12)}function me(e){let t=x(e,{position:[0,.6,-.04],rotation:[-.12,0,0],scale:[1,1,.92]}),n=[0,Math.PI,0];T(t,`straw`,[[.8,0],[1.05,0],[1.3,-.02],[1.5,.03],[1.52,.06],[1.3,.02],[1.05,.04],[.98,.07]],{rotation:n},48),T(t,`straw`,[[.98,.04],[.97,.2],[.94,.36],[.88,.5],[.78,.61],[.63,.69],[.43,.74],[.22,.76],[0,.765]],{rotation:n}),T(t,`sage`,[[.97,.07],[1.005,.08],[.985,.3],[.94,.31]])}const $=e=>t=>{for(let n of y)e(x(t,{position:M(n)}),n)},he=$(e=>{C(e,`leather`,[0,.265,.13],[.235,.065,.36]),C(e,`skin`,[0,.34,.13],[.21,.105,.32]);for(let t of[.12,.3])C(e,`strap`,[0,.42,t],[.22,.035,.055]);w(e,`strap`,.156,.03,{position:[0,.5,0],rotation:[Math.PI/2,0,0]})}),ge=$(e=>{C(e,`rubber`,[0,.3,.13],[.265,.1,.39]),C(e,`navy`,[0,.38,.1],[.265,.17,.37]);for(let t=0;t<3;t++)C(e,`rubber`,[0,.53-.017*t,.16+.07*t],[.125,.02,.02])}),_e=$((e,t)=>{C(e,`strap`,[0,.265,.13],[.25,.065,.385]),C(e,`leather`,[0,.375,.13],[.24,.165,.36]),T(e,`leather`,[[.2,.36],[.208,.46],[.212,.56],[.23,.72],[.246,.86],[.2,.88]],{},28),T(e,`strap`,[[.235,.79],[.256,.8],[.262,.89],[.235,.9]],{},28),w(e,`strap`,.212,.02,{position:[0,.5,0],rotation:[Math.PI/2+.12,0,0]}),C(e,`gold`,[.215*t,.5,.03],[.022,.042,.042])}),ve=$((e,t)=>{C(e,`skin`,[0,.315,.115],[.205,.115,.32]);for(let n=0;n<4;n++)C(e,`skin`,[t*(-.1+.07*n),.27,.42-.025*n],[.045,.045,.06])}),ye={clothes:{robe_classic:ce,robe_trim:Q,top_06:de},shoes:{sandals:he,sneakers:ge,boots:_e},accessory:{round:G,sunglasses:K,hoop:q},hat:{olive_wreath:fe,mortarboard:pe,straw_hat:me}},be={clothes:le,shoes:ve},xe=[`clothes`,`shoes`,`accessory`,`hat`],Se={clothes:[`robe_classic`,`robe_trim`,`top_06`],shoes:[`sandals`,`sneakers`,`boots`],accessory:[`round`,`sunglasses`,`hoop`],hat:[`olive_wreath`,`mortarboard`,`straw_hat`]},Ce={clothes:`robe_classic`,shoes:`sandals`,accessory:null,hat:null},we=(e,t)=>Se[e].includes(t);function Te(e){let t=new c;t.rotation.y=-.12;let n={position:k,scale:A},r={base:x(t),shoes:x(t),clothes:x(t),accessory:x(t,n),hat:x(t,n)},i={clothes:null,shoes:null,accessory:null,hat:null};function a(t,n,i){if(H(r[t]),r[t].clear(),!i)return;let a=new c;i(a);let o=V(a,e);o.name=n,r[t].add(o)}function o(e,t){if(t!==null&&!we(e,t))throw RangeError(`Unknown ${e} part: ${t}`);i[e]===t&&r[e].children.length||(i[e]=t,a(e,t??`empty`,t===null?be[e]:ye[e][t]))}a(`base`,`figure`,re);for(let e of xe)o(e,Ce[e]);return{root:t,slots:r,outfit:i,equip:o,dispose:()=>H(t)}}export{Te as createCompanion,H as release};
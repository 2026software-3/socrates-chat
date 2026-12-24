// 在 socrates.bin 後面附加每個頂點的 AO（uint8）。用法：node ao.mjs in.bin out.bin
import fs from 'fs';import * as T from 'three';import {MeshBVH} from 'three-mesh-bvh';
const b=fs.readFileSync(process.argv[2]);const [nv,ni]=new Uint32Array(b.buffer.slice(b.byteOffset,b.byteOffset+16));
const Q=new Uint16Array(b.buffer.slice(b.byteOffset+16,b.byteOffset+16+nv*6));const I=new Uint16Array(b.buffer.slice(b.byteOffset+16+nv*6,b.byteOffset+16+nv*6+ni*2));
const g=new T.BufferGeometry();g.setAttribute('position',new T.BufferAttribute(Float32Array.from(Q,v=>v/65535),3));g.setIndex(new T.BufferAttribute(new Uint32Array(I),1));g.computeVertexNormals();
const N=g.attributes.normal,P=g.attributes.position;const bvh=new MeshBVH(g);const ao=new Uint8Array(nv);const n=new T.Vector3(),p=new T.Vector3(),d=new T.Vector3(),ray=new T.Ray();const R=96;
const dirs=[];for(let i=0;i<R;i++){const z=1-(2*i+1)/R,a=i*2.399963;const s=Math.sqrt(1-z*z);dirs.push(new T.Vector3(s*Math.cos(a),s*Math.sin(a),z))}
for(let i=0;i<nv;i++){n.fromBufferAttribute(N,i);p.fromBufferAttribute(P,i).addScaledVector(n,.002);let o=0,w=0;for(const q of dirs){const c=q.dot(n);if(c<=.05)continue;w+=c;ray.origin.copy(p);ray.direction.copy(q);const h=bvh.raycastFirst(ray,T.DoubleSide);if(h&&h.distance<.22)o+=c*(1-h.distance/.22)}ao[i]=Math.round(255*(1-o/w))}
fs.writeFileSync(process.argv[3],Buffer.concat([b.subarray(0,16+nv*6+ni*2),Buffer.from(ao)]));console.log('ok',nv);

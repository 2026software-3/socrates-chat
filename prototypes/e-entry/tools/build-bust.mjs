import fs from 'fs';import {MeshoptSimplifier as M} from 'meshoptimizer';
await M.ready;
const b=fs.readFileSync(process.argv[2]);const n=b.readUInt32LE(80);
const map=new Map(),pos=[],idx=new Uint32Array(n*3);
for(let i=0;i<n;i++)for(let j=0;j<3;j++){const o=84+i*50+12+j*12;const x=b.readFloatLE(o),y=b.readFloatLE(o+4),z=b.readFloatLE(o+8);const k=x+','+y+','+z;let id=map.get(k);if(id===undefined){id=pos.length/3;map.set(k,id);pos.push(x,y,z)}idx[i*3+j]=id}
const P=new Float32Array(pos);const mn=[1e9,1e9,1e9],mx=[-1e9,-1e9,-1e9];for(let i=0;i<P.length;i++){mn[i%3]=Math.min(mn[i%3],P[i]);mx[i%3]=Math.max(mx[i%3],P[i])}
console.log('tris',n,'verts',P.length/3,mn,mx);
const target=+process.argv[4]*3;const [ni,err]=M.simplify(idx,P,3,target,0.02,[]);
const used=new Map(),out=[];const I=new Uint32Array(ni.length);ni.forEach((v,i)=>{let k=used.get(v);if(k===undefined){k=used.size;used.set(v,k);out.push(v)}I[i]=k});
const s=1/Math.max(mx[0]-mn[0],mx[1]-mn[1],mx[2]-mn[2]);
const Q=new Uint16Array(out.length*3);out.forEach((v,i)=>{for(let a=0;a<3;a++)Q[i*3+a]=Math.round((P[v*3+a]-mn[a])*s*65535)});
const small=out.length<65536;const ib=small?new Uint16Array(I):I;
const h=new Uint32Array([out.length,I.length,small?2:4,0]);
fs.writeFileSync(process.argv[3],Buffer.concat([Buffer.from(h.buffer),Buffer.from(Q.buffer),Buffer.from(ib.buffer)]));
console.log('out',I.length/3,out.length,err,fs.statSync(process.argv[3]).size);

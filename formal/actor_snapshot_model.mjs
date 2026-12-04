// Bounded reference model for exact actor-cohort aggregation. Not a runtime or
// Rust memory-model proof. IDs stand for distinct admitted actor incarnations.
import assert from 'node:assert/strict';
const MAX=3, expected=['a','b','c'];
const receipt=(id,hits,overrides={})=>({id,map:'m',session:'s',ready:true,hits,...overrides});
function aggregate(rows,mutant='') {
  const seen=new Set(), out=[0,0];
  for(const r of rows) {
    if((mutant!=='foreign' && !expected.includes(r.id)) ||
       (mutant!=='replay' && seen.has(r.id)) ||
       (mutant!=='map' && r.map!=='m') || (mutant!=='session' && r.session!=='s') ||
       (mutant!=='pending' && !r.ready) || r.hits.length!==2) return null;
    seen.add(r.id);
    for(let i=0;i<2;i++) out[i]=mutant==='wrap'?(out[i]+r.hits[i])%(MAX+1):Math.min(MAX,out[i]+r.hits[i]);
  }
  if(mutant!=='missing' && seen.size!==expected.length)return null;
  return {out,complete:mutant==='sentinel'||out.every(x=>x<MAX)};
}
const perms=[[0,1,2],[0,2,1],[1,0,2],[1,2,0],[2,0,1],[2,1,0]];
let cases=0;
for(let n=0;n<4**6;n++){
  let x=n;const values=Array.from({length:6},()=>{const v=x%4;x=Math.floor(x/4);return v;});
  const rows=expected.map((id,i)=>receipt(id,values.slice(i*2,i*2+2)));
  const sums=[values[0]+values[2]+values[4],values[1]+values[3]+values[5]];
  const oracle={out:sums.map(s=>Math.min(MAX,s)),complete:sums.every(s=>s<MAX)};
  for(const p of perms){assert.deepEqual(aggregate(p.map(i=>rows[i])),oracle);cases++;}
}
const good=expected.map(id=>receipt(id,[1,0]));
const controls=[['foreign',[good[0],good[1],receipt('d',[1,0])]],['replay',[...good,good[0]]],['map',[good[0],good[1],receipt('c',[1,0],{map:'other'})]],['session',[good[0],good[1],receipt('c',[1,0],{session:'other'})]],['pending',[good[0],good[1],receipt('c',[1,0],{ready:false})]],['missing',good.slice(0,2)]];
for(const [m,rows] of controls){assert.equal(aggregate(rows),null);assert.notEqual(aggregate(rows,m),null);}
const overflow=[receipt('a',[3,0]),good[1],good[2]];
assert.notDeepEqual(aggregate(overflow,'wrap'),aggregate(overflow));
assert.notDeepEqual(aggregate(good,'sentinel'),aggregate(good));
console.log(`${cases} cohort/permutation cases; 8/8 deliberate defects detected`);

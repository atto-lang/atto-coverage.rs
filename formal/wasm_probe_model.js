// Independent bounded execution of the scalar Wasm probe instruction sequence.
// This does not compile the Rust emitter or qualify an Atto compiler.
const assert = require('node:assert/strict');
const uleb = v => { const b=[]; do {const n=v&127;v>>>=7;b.push(n|(v?128:0));}while(v);return b; };
const sleb = v => { const b=[]; for(;;){const n=v&127;v>>=7;const end=(v===0&&(n&64)===0)||(v===-1&&(n&64)!==0);b.push(n|(end?0:128));if(end)return b;} };
const sec=(id,b)=>[id,...uleb(b.length),...b];
const name=s=>[...uleb(Buffer.byteLength(s)),...Buffer.from(s)];
const probe=i=>[0x23,...uleb(i),0x41,0x7f,0x47,0x04,0x40,0x23,...uleb(i),0x41,1,0x6a,0x24,...uleb(i),0x0b];
function artifact(a,b,enabled){
 const types=[1,0x60,0,1,0x7f], funcs=[4,0,0,0,0];
 const globals=[2,0x7f,1,0x41,...sleb(a),0x0b,0x7f,1,0x41,...sleb(b),0x0b];
 const exports=[4,...name('hit0'),0,0,...name('hit1'),0,1,...name('get0'),0,2,...name('get1'),0,3];
 // An existing operand is left on the stack across the instrumentation.
 const bodies=[0,1].map(i=>[0,0x41,42,...(enabled?probe(i):[]),0x0b]);
 bodies.push([0,0x23,0,0x0b],[0,0x23,1,0x0b]);
 const code=[4,...bodies.flatMap(x=>[...uleb(x.length),...x])];
 return Uint8Array.from([0,97,115,109,1,0,0,0,...sec(1,types),...sec(3,funcs),...sec(6,globals),...sec(7,exports),...sec(10,code)]);
}
const seeds=[0,1,2147483647,2147483648,4294967293,4294967294,4294967295];
let cases=0;
for(const a of seeds)for(const b of seeds)for(let mask=0;mask<32;mask++){
 const x=new WebAssembly.Instance(new WebAssembly.Module(artifact(a|0,b|0,true))).exports;
 const y=new WebAssembly.Instance(new WebAssembly.Module(artifact(a|0,b|0,false))).exports;
 const counts=[a,b];
 for(let j=0;j<5;j++){
  const i=(mask>>j)&1;
  assert.equal(x['hit'+i](),y['hit'+i]());
  counts[i]=Math.min(4294967295,counts[i]+1);
  assert.equal(x.get0()>>>0,counts[0]);assert.equal(x.get1()>>>0,counts[1]);
  assert.equal(y.get0()>>>0,a);assert.equal(y.get1()>>>0,b);
 }
 assert.equal(Object.values(x).every(v=>typeof v==='function'),true);
 cases++;
}
console.log(`${cases}/${cases} actual Wasm bounded probe schedules passed; ${cases*5} hit comparisons`);

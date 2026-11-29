// AttoCoverage guest runner (embedded in `atto coverage run`).
// Usage: node --input-type=module -e RUNNER < GUEST.wasm
// Executes `main`, then prints one JSON line:
//   {"ret","trap","panic","stdout","counters":[...]}  (counters dense by ordinal)
// Fails closed (exit 4) on any host import this runner does not implement,
// so an un-runnable guest can never produce coverage evidence.
import { readFileSync } from 'node:fs';
const bytes = readFileSync(0);
const mod = new WebAssembly.Module(bytes);
let mem;
const out = [];
const dec = new TextDecoder();
const atto = {
  print_i64: v => out.push(String(v)),
  print_bool: v => out.push(v ? 'true' : 'false'),
  print_f64: v => out.push(String(v)),
  print_newline: () => out.push('\n'),
  print_str: h => {
    const u = BigInt.asUintN(64, h);
    out.push(dec.decode(new Uint8Array(mem.buffer, Number(u >> 32n), Number(u & 0xffffffffn))));
  },
};
for (const i of WebAssembly.Module.imports(mod)) {
  if (i.module !== 'atto' || !Object.hasOwn(atto,i.name)) {
    console.log(JSON.stringify({ unsupported: `${i.module}.${i.name}` }));
    process.exit(4);
  }
}
const inst = new WebAssembly.Instance(mod, { atto });
mem = inst.exports.memory;
if (typeof inst.exports.main !== 'function') {
  console.log(JSON.stringify({ unsupported: 'export main' }));
  process.exit(4);
}
let ret = null, trap = null;
try { ret = String(inst.exports.main()); } catch (e) { trap = String(e && e.message || e).slice(0, 200); }
const names=Object.keys(inst.exports).filter(n=>n.startsWith('__atto_cov_'));
const counters=[];
for(let i=0;i<names.length;i++){
  const g=inst.exports[`__atto_cov_${i}`];
  if(!(g instanceof WebAssembly.Global)) throw Error('invalid or sparse coverage counter');
  const v=g.value;
  // i32 globals are exposed as signed Numbers; i64 producers use a nonnegative BigInt.
  if(typeof v==='bigint'){
    if(v<0n || v>0xffffffffn) throw Error('coverage counter outside u32 range');
    counters.push(Number(v));
  }else if(typeof v==='number' && Number.isInteger(v) && v>=-2147483648 && v<=2147483647){
    counters.push(v>>>0);
  }else{
    throw Error('invalid coverage counter representation');
  }
}
console.log(JSON.stringify({ ret, trap, panic: inst.exports.panic_code ? inst.exports.panic_code.value : 0, stdout: out.join(''), counters }));

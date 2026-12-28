// Actual engine validation plus bounded classic scalar signature enumeration.
import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';
const source = readFileSync(new URL('../runner/run-wasm.mjs', import.meta.url), 'utf8');
const begin = source.indexOf('function requireScalarAbi(');
const end = source.indexOf('\nfunction guest(', begin);
assert.ok(begin >= 0 && end > begin);
const abi = new Function(source.slice(begin,end) + '\nreturn requireScalarAbi;')();
const sec = (id,data) => [id,data.length,...data];
function fixture(params,results,importMain=false) {
  const type = [1,0x60,params.length,...params,results.length,...results];
  const imports = importMain ? sec(2,[1,1,97,1,98,0,0]) : [];
  const functions = importMain ? [] : sec(3,[1,0]);
  // unreachable validates for any declared result types.
  const code = importMain ? [] : sec(10,[1,3,0,0,11]);
  return Uint8Array.from([0,97,115,109,1,0,0,0,...sec(1,type),...imports,...functions,...sec(7,[1,4,109,97,105,110,0,0]),...code]);
}
const types = [0x7e,0x7f,0x7c,0x6f];
const vectors = [[]];
for (const a of types) { vectors.push([a]); for (const b of types) vectors.push([a,b]); }
let configurations=0, accepted=0, rejected=0;
for (const params of vectors) for (const results of vectors) for (const arity of [0,1,2]) for (const imported of [false,true]) {
  const bytes = fixture(params,results,imported);
  assert.ok(WebAssembly.validate(bytes));
  const expect = !imported && params.length===arity && params.every(t=>t===0x7e) && results.length===1 && results[0]===0x7e;
  if (expect) { abi(bytes,arity); accepted++; }
  else { assert.throws(()=>abi(bytes,arity)); rejected++; }
  configurations++;
}
// A valid imported-function prefix must not be confused with the defined main index.
const prefix = Uint8Array.from([0,97,115,109,1,0,0,0,...sec(1,[2,0x60,0,0,0x60,1,0x7e,1,0x7e]),...sec(2,[1,1,97,1,98,0,0]),...sec(3,[1,1]),...sec(7,[1,4,109,97,105,110,0,1]),...sec(10,[1,4,0,0x20,0,11])]);
assert.ok(WebAssembly.validate(prefix)); abi(prefix,1); assert.throws(()=>abi(prefix,0));
const good=fixture([0x7e],[0x7e]);
for (let i=0;i<good.length;i++) assert.throws(()=>{ const prefix=good.subarray(0,i); new WebAssembly.Module(prefix); abi(prefix,1); });
// Actual externref identity can satisfy JS arity/BigInt checks but not i64 ABI.
const refIdentity=Uint8Array.from([0,97,115,109,1,0,0,0,...sec(1,[1,0x60,1,0x6f,1,0x6f]),...sec(3,[1,0]),...sec(7,[1,4,109,97,105,110,0,0]),...sec(10,[1,4,0,0x20,0,11])]);
const refMain=new WebAssembly.Instance(new WebAssembly.Module(refIdentity)).exports.main;
assert.equal(refMain.length,1); assert.equal(refMain(42n),42n); assert.throws(()=>abi(refIdentity,1));
console.log(JSON.stringify({configurations,accepted,rejected,valid_import_prefix:1,truncated_prefixes:good.length}));

// Independent finite classic-Wasm function-index/type-selection oracle.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
const source = readFileSync(new URL('../runner/run-wasm.mjs', import.meta.url), 'utf8');
const begin = source.indexOf('function requireScalarAbi(');
const end = source.indexOf('\nfunction guest(', begin);
assert.ok(begin >= 0 && end > begin);
const abi = new Function(source.slice(begin, end) + '\nreturn requireScalarAbi;')();
const i64 = 0x7e, i32 = 0x7f;
const signatures = [[], [i64], [i64, i64], [i32]];
const section = (id, data) => [id, data.length, ...data];
const signature = k => [0x60, signatures[k].length, ...signatures[k], 1, i64];
function fixture(types, slots, imports, main) {
  const importsSection = imports ? section(2, [imports, ...Array.from({length: imports}, (_, i) => [1, 97, 1, 98+i, 0, i%3]).flat()]) : [];
  return Uint8Array.from([0,97,115,109,1,0,0,0,
    ...section(1, [3, ...types.flatMap(signature)]), ...importsSection,
    ...section(3, [2, ...slots]), ...section(7, [1,4,109,97,105,110,0,main]),
    ...section(10, [2,3,0,0,11,3,0,0,11])]);
}
let checks = 0, accepted = 0, rejected = 0, noOffsetWitness = 0;
for (let a=0; a<4; a++) for (let b=0; b<4; b++) for (let c=0; c<4; c++) {
  const types = [a,b,c];
  for (let x=0; x<3; x++) for (let y=0; y<3; y++) {
    const slots = [x,y];
    for (let imports=0; imports<=2; imports++) {
      for (let main=0; main<imports+2; main++) {
        const bytes = fixture(types, slots, imports, main);
        assert.ok(WebAssembly.validate(bytes));
        const declarations = Array.from({length: imports}, () => null).concat(slots.map(s => signatures[types[s]]));
        const selected = declarations[main];
        for (let arity=0; arity<=2; arity++) {
          const want = selected !== null && selected.length === arity && selected.every(t => t === i64);
          if (want) { abi(bytes, arity); accepted++; }
          else { assert.throws(() => abi(bytes, arity)); rejected++; }
          const wrong = slots[main] === undefined ? null : signatures[types[slots[main]]];
          const mutant = wrong !== null && wrong.length === arity && wrong.every(t => t === i64);
          if (mutant !== want) noOffsetWitness++;
          checks++;
        }
      }
    }
  }
}
assert.equal(checks, 15552);
assert.ok(noOffsetWitness > 0);
console.log(JSON.stringify({checks, accepted, rejected, noOffsetWitness}));

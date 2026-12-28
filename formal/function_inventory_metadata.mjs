import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
const source = readFileSync(new URL('../runner/run-wasm.mjs', import.meta.url), 'utf8');
const start = source.indexOf('function readFunctionInventory(bytes) {');
const end = source.indexOf('\nfunction guest(', start);
assert.ok(start >= 0 && end > start);
const parse = new Function(source.slice(start, end) + '\nreturn readFunctionInventory;')();
const enc = new TextEncoder();
function leb(n) {
  const bytes = [];
  do { const b = n % 128; n = Math.floor(n / 128); bytes.push(b + (n ? 128 : 0)); } while (n);
  return bytes;
}
function inventory(rows) {
  return Uint8Array.from([...leb(rows.length), ...rows.flatMap(row => [...leb(row.length), ...row])]);
}
let checks = 0;
function verify(bytes, expected) {
  if (expected === null) assert.throws(() => parse(bytes));
  else assert.equal(parse(bytes), expected);
  checks++;
}
// Exhaust all Unicode scalar values in the BMP, including both control blocks.
for (let cp = 0; cp <= 0xffff; cp++) {
  if (cp >= 0xd800 && cp <= 0xdfff) continue;
  const isControl = cp <= 31 || (cp >= 127 && cp <= 159);
  verify(inventory([[...enc.encode(String.fromCodePoint(cp))]]), isControl ? null : 1);
}
for (const n of [0,1,2,127,128,255,256,511,512,513]) {
  verify(inventory([Array(n).fill(97)]), n >= 1 && n <= 512 ? 1 : null);
}
for (const n of [0,1,2,127,128,4095,4096,4097]) {
  verify(inventory(Array.from({length:n}, () => [97])), n >= 1 && n <= 4096 ? n : null);
}
const valid = inventory([[97], [...enc.encode('日本語')], [...enc.encode('\ufeff')]]);
verify(valid, 3);
for (let i = 0; i < valid.length; i++) verify(valid.subarray(0,i), null);
for (const tail of [0,1,255]) verify(Uint8Array.from([...valid,tail]), null);
for (const bad of [[0x81,0,1,97],[1,0x81,0,97],[0xff,0xff,0xff,0xff,0x10],
    [1,1,0xff],[1,2,0xc0,0x80],[1,3,0xed,0xa0,0x80],[1,4,0xf4,0x90,0x80,0x80]]) {
  verify(Uint8Array.from(bad), null);
}
console.log(JSON.stringify({checks, scope:'bounded metadata parser only'}));

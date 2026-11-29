// Executable ABI oracle for the Node runner; no Rust collector qualification.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
const runner = new URL('../runner/run-wasm.mjs', import.meta.url);
function execute(bytes, valid = true) {
  const r = spawnSync(process.execPath, [runner.pathname], {input:bytes, encoding:'utf8', timeout:5000});
  assert.ifError(r.error);
  if (!valid) { assert.notEqual(r.status, 0); return; }
  assert.equal(r.status, 0, r.stderr);
  return JSON.parse(r.stdout);
}
const cases = [
  ['full', '', [3,3,1,1,1,1,1,1,1,1,1,1,1]],
  ['pay', '127\n', [1,1,1,1,1,1,0,0,1,1,1,1,1,1,1,1,1,0,0,0,0,1,1,1,1,1,1,1,1]],
];
for (const [name, stdout, counters] of cases) {
  const out = execute(readFileSync(new URL(`../tests/fixtures/${name}.wasm`, import.meta.url)));
  assert.deepEqual(out, {ret:'0', trap:null, panic:0, stdout, counters});
}
// One exported integer counter with an explicit Wasm global type and value.
const leb = n => { const b=[]; for(;;){const x=Number(n&127n);n>>=7n;const end=(n===0n&&!(x&64))||(n===-1n&&!!(x&64));b.push(x|(end?0:128));if(end)return b;} };
const sec = (id, body) => [id, body.length, ...body];
const str = s => [s.length, ...Buffer.from(s)];
function module(type, value) {
  return Uint8Array.from([0,97,115,109,1,0,0,0,
    ...sec(1,[1,0x60,0,1,0x7f]), ...sec(3,[1,0]),
    ...sec(6,[1,type,1,type===0x7f?0x41:0x42,...leb(value),0x0b]),
    ...sec(7,[2,...str('main'),0,0,...str('__atto_cov_0'),3,0]),
    ...sec(10,[1,4,0,0x41,0,0x0b])]);
}
for (const [type, value, expected] of [
  [0x7f,0n,0], [0x7f,2147483647n,2147483647], [0x7f,-2147483648n,2147483648], [0x7f,-1n,4294967295],
  [0x7e,0n,0], [0x7e,2147483648n,2147483648], [0x7e,4294967294n,4294967294], [0x7e,4294967295n,4294967295],
]) assert.deepEqual(execute(module(type,value)).counters,[expected]);
for (const n of [-1n,4294967296n]) execute(module(0x7e,n),false);
console.log('2 compiler-generated fixture executions, 8 integer ABI boundary checks, 2 rejection checks passed');

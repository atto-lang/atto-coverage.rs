// Host-only bounded Wasm runner. The worker can be terminated even if guest
// main or start never returns. JS heap limits do not bound Wasm linear memory.
import { readFileSync } from 'node:fs';
import { Worker } from 'node:worker_threads';
const bytes = readFileSync(0);
const MAX_OUTPUT = 1024 * 1024;
const MAX_COUNTERS = 1_000_000;
const TIMEOUT_MS = 10_000;
function guest(bytes, maxOutput, maxCounters) {
  const mod = new WebAssembly.Module(bytes);
  let mem, outputBytes = 0, outputExceeded = false;
  const out = [];
  function append(s) {
    const n = Buffer.byteLength(s);
    if (n > maxOutput - outputBytes) {
      outputExceeded = true;
      throw Error('guest output budget exceeded');
    }
    if (n === 0) return; // zero-byte output must not grow the host buffer
    outputBytes += n;
    out.push(s);
  }
  const dec = new TextDecoder();
  const atto = {
    print_i64: v => append(String(v)),
    print_bool: v => append(v ? 'true' : 'false'),
    print_f64: v => append(String(v)),
    print_newline: () => append('\n'),
    print_str: h => {
      const u = BigInt.asUintN(64, h);
      const len = Number(u & 0xffffffffn);
      if (len > maxOutput - outputBytes) {
        outputExceeded = true;
        throw Error('guest string output budget exceeded');
      }
      const ptr = Number(u >> 32n);
      if (!(mem instanceof WebAssembly.Memory)) throw Error('guest memory unavailable');
      const size = mem.buffer.byteLength;
      if (ptr > size || len > size - ptr) throw Error('guest string outside memory');
      append(dec.decode(new Uint8Array(mem.buffer, ptr, len)));
    },
  };
  for (const i of WebAssembly.Module.imports(mod)) {
    if (i.module !== 'atto' || i.kind !== 'function' || !Object.hasOwn(atto, i.name))
      throw Error('unsupported guest import');
  }
  const inst = new WebAssembly.Instance(mod, { atto });
  mem = inst.exports.memory;
  if (typeof inst.exports.main !== 'function') throw Error('missing main');
  let ret = null, trap = null;
  try { ret = String(inst.exports.main()); }
  catch (e) { trap = String(e && e.message || e).slice(0, 200); }
  if (outputExceeded) throw Error('guest output budget exceeded');
  const names = Object.keys(inst.exports).filter(n => n.startsWith('__atto_cov_'));
  if (names.length > maxCounters) throw Error('counter budget exceeded');
  const counters = [], globals = [];
  for (let i = 0; i < names.length; i++) {
    const g = inst.exports[`__atto_cov_${i}`];
    // Current canonical compiler exports i64 globals. Reject Number-valued
    // globals: i32 and integral f32/f64 cannot be distinguished by JS value.
    if (!(g instanceof WebAssembly.Global) || typeof g.value !== 'bigint')
      throw Error('invalid or sparse i64 coverage counter');
    const v = g.value;
    if (v < 0n || v > 4294967295n) throw Error('coverage counter outside u32 range');
    counters.push(Number(v));
    globals.push(g);
  }
  // Capture the original values first. After guest execution, require mutable,
  // independent counter storage. Distinct JS wrappers may alias one Wasm global.
  // The instance is discarded after this check; no guest code runs again.
  for (let i = 0; i < globals.length; i++) globals[i].value = BigInt(i + 1);
  for (let i = 0; i < globals.length; i++) {
    if (globals[i].value !== BigInt(i + 1)) throw Error('aliased coverage counters');
  }
  const panicGlobal = inst.exports.panic_code;
  const panic = panicGlobal === undefined ? 0 : panicGlobal.value;
  if (!Number.isSafeInteger(panic)) throw Error('invalid panic code');
  return { ret, trap, panic, stdout: out.join(''), counters };
}
const source = `import { parentPort, workerData } from 'node:worker_threads';
try { parentPort.postMessage({ok: (${guest.toString()})(workerData.bytes, workerData.maxOutput, workerData.maxCounters)}); }
catch(e) { parentPort.postMessage({error: String(e?.message || e).slice(0,200)}); }`;
const worker = new Worker(new URL('data:text/javascript,' + encodeURIComponent(source)), {
  workerData: { bytes, maxOutput: MAX_OUTPUT, maxCounters: MAX_COUNTERS },
  execArgv: [], resourceLimits: { maxOldGenerationSizeMb: 128, maxYoungGenerationSizeMb: 16, stackSizeMb: 4 },
});
let finished = false;
const timer = setTimeout(() => fail('guest deadline exceeded', 124), TIMEOUT_MS);
function fail(message, code = 4) {
  if (finished) return;
  finished = true;
  clearTimeout(timer);
  process.stderr.write(String(message).slice(0, 200) + '\n');
  // Do not wait on a guest that is stuck in native Wasm execution.
  process.exit(code);
}
worker.once('error', e => fail(e.message));
worker.once('exit', () => { if (!finished) fail('worker exited without receipt'); });
worker.once('message', message => {
  if (!message || !message.ok) return fail(message?.error || 'invalid worker receipt');
  const json = JSON.stringify(message.ok);
  // Worst-case JSON string escaping + dense decimal u32 counters + metadata.
  if (Buffer.byteLength(json) > 18 * 1024 * 1024) return fail('receipt budget exceeded');
  finished = true;
  clearTimeout(timer);
  process.stdout.write(json + '\n', () => process.exit(0));
});

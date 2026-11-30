// Host-only bounded Wasm runner. The worker can be terminated even if guest
// main or start never returns. JS heap limits do not bound Wasm linear memory.
import { readFileSync } from 'node:fs';
import { Worker } from 'node:worker_threads';
const bytes = readFileSync(0);
const MAX_OUTPUT = 1024 * 1024;
const MAX_COUNTERS = 1_000_000;
const TIMEOUT_MS = 10_000;
function readFunctionInventory(bytes) {
  let pos = 0;
  function u32() {
    let value = 0;
    for (let i = 0; i < 5; i++) {
      if (pos >= bytes.length) throw Error('truncated function inventory');
      const b = bytes[pos++];
      if (i === 4 && b > 15) throw Error('inventory uleb overflow');
      value += (b & 127) * 2 ** (7 * i);
      if (!(b & 128)) {
        if (i > 0 && b === 0) throw Error('noncanonical inventory uleb');
        return value;
      }
    }
    throw Error('inventory uleb overflow');
  }
  const count = u32();
  if (count < 1 || count > 4096) throw Error('invalid function inventory count');
  // Rust's str::from_utf8 retains an initial BOM and rejects invalid UTF-8.
  const decoder = new TextDecoder('utf-8', {fatal: true, ignoreBOM: true});
  for (let i = 0; i < count; i++) {
    const length = u32();
    if (length < 1 || length > 512 || length > bytes.length - pos)
      throw Error('invalid function inventory symbol length');
    const symbol = decoder.decode(bytes.subarray(pos, pos + length));
    if (/[\u0000-\u001f\u007f-\u009f]/u.test(symbol))
      throw Error('invalid function inventory symbol');
    pos += length;
  }
  if (pos !== bytes.length) throw Error('trailing function inventory bytes');
  return count;
}
function guest(bytes, maxOutput, maxCounters) {
  const mod = new WebAssembly.Module(bytes);
  const metadata = WebAssembly.Module.customSections(mod, 'atto.coverage.functions.v1');
  if (metadata.length > 1) throw Error('duplicate function inventory');
  const functionMode = metadata.length === 1;
  const inventoryCount = functionMode ? readFunctionInventory(new Uint8Array(metadata[0])) : 0;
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
  const names = Object.keys(inst.exports).filter(n => n.startsWith('__atto_cov_'));
  if (names.length > maxCounters || (functionMode && (names.length === 0 || names.length > 4096)))
    throw Error('counter budget exceeded');
  // Importing an exported Wasm function into this exact () -> i32 signature
  // validates its Wasm type; JS Number alone cannot distinguish floats.
  const signature = functionMode ? new WebAssembly.Module(Uint8Array.from([
    0,97,115,109,1,0,0,0, 1,5,1,96,0,1,127, 2,7,1,1,109,1,102,0,0
  ])) : null;
  const getters = [];
  if (functionMode) {
    if (inventoryCount !== names.length) throw Error('function counter count mismatch');
    for (let i=0;i<names.length;i++) {
      const getter=inst.exports['__atto_cov_fn_'+i];
      if(typeof getter!=='function')throw Error('invalid or sparse function counter');
      new WebAssembly.Instance(signature,{m:{f:getter}});
      if(getter()!==0)throw Error('nonzero initial function counter');
      getters.push(getter);
    }
  }
  let ret = null, trap = null;
  try { ret = String(inst.exports.main()); }
  catch (e) { trap = String(e && e.message || e).slice(0, 200); }
  if (outputExceeded) throw Error('guest output budget exceeded');
  const counters = [];
  for (let i = 0; i < names.length; i++) {
    if (functionMode) {
      const v=getters[i]();
      if(!Number.isInteger(v)||v < -2147483648 || v > 2147483647)throw Error('invalid i32 function counter');
      counters.push(v>>>0);
      continue;
    }
    const g = inst.exports[`__atto_cov_${i}`];
    // Current canonical compiler exports i64 globals. Reject Number-valued
    // globals: i32 and integral f32/f64 cannot be distinguished by JS value.
    if (!(g instanceof WebAssembly.Global) || typeof g.value !== 'bigint')
      throw Error('invalid or sparse i64 coverage counter');
    const v = g.value;
    if (v < 0n || v > 4294967295n) throw Error('coverage counter outside u32 range');
    counters.push(Number(v));
  }
  const panicGlobal = inst.exports.panic_code;
  const panic = panicGlobal === undefined ? 0 : panicGlobal.value;
  if (!Number.isSafeInteger(panic)) throw Error('invalid panic code');
  return { ret, trap, panic, stdout: out.join(''), counters, profile:functionMode?'functions-v1':'legacy-i64' };
}
const source = `import { parentPort, workerData } from 'node:worker_threads';
const readFunctionInventory = (${readFunctionInventory.toString()});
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

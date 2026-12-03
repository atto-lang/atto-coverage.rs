// Host-only bounded Wasm runner. The worker can be terminated even if guest
// main or start never returns. JS heap limits do not bound Wasm linear memory.
import { readFileSync } from 'node:fs';
import { Worker } from 'node:worker_threads';
const bytes = readFileSync(0);
const MAX_OUTPUT = 1024 * 1024;
const MAX_COUNTERS = 1_000_000;
const TIMEOUT_MS = 10_000;
// Optional, explicit host-only scalar input profile. Legacy execution is unchanged.
const rawInputs = process.env.ATTO_COVERAGE_SCALAR_INPUTS_JSON;
let scalarInputs = null;
if (rawInputs !== undefined) {
  if (Buffer.byteLength(rawInputs) > 1024) throw Error('scalar input budget exceeded');
  scalarInputs = JSON.parse(rawInputs);
  if (!Array.isArray(scalarInputs) || scalarInputs.length > 16 ||
      scalarInputs.some(v => typeof v !== 'string' || v.length > 20 ||
        !/^(0|-?[1-9][0-9]*)$/.test(v) || BigInt(v).toString() !== v ||
        BigInt(v) < -9223372036854775808n || BigInt(v) > 9223372036854775807n)) {
    throw Error('invalid canonical i64 scalar inputs');
  }
}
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
// The full-site ABI carries only a canonical dense counter count, not site IDs.
function readSiteInventory(bytes, maxCounters) {
  let count = 0;
  for (let i = 0; i < 5; i++) {
    if (i >= bytes.length) throw Error('truncated site inventory');
    const b = bytes[i];
    if (i === 4 && b > 15) throw Error('site inventory uleb overflow');
    count += (b & 127) * 2 ** (7 * i);
    if (!(b & 128)) {
      if ((i > 0 && b === 0) || bytes.length !== i + 1 ||
          count < 1 || count > maxCounters) throw Error('invalid site inventory');
      return count;
    }
  }
  throw Error('site inventory uleb overflow');
}
// Narrow classic-Wasm signature admission. Call only after engine validation.
// This checks the exported, defined main type, not merely JS argument coercion.
function requireScalarAbi(bytes, arity) {
  if (!Number.isInteger(arity) || arity < 0 || arity > 16 || bytes.length < 8)
    throw Error('invalid scalar ABI request');
  let pos = 8, end = bytes.length;
  const fail = () => { throw Error('unsupported or mismatched scalar Wasm ABI'); };
  function byte() { if (pos >= end) fail(); return bytes[pos++]; }
  function u32() {
    let n = 0;
    for (let i = 0; i < 5; i++) {
      const b = byte();
      if (i === 4 && b > 15) fail();
      n += (b & 127) * 2 ** (7 * i);
      if (!(b & 128)) return n;
    }
    fail();
  }
  function count(limit) { const n = u32(); if (n > limit) fail(); return n; }
  function name() {
    const n = u32(); if (n > end - pos) fail();
    const out = bytes.subarray(pos, pos + n); pos += n; return out;
  }
  const types = [], imported = [], defined = [];
  let main = null;
  const seen = new Set();
  while (pos < bytes.length) {
    end = bytes.length;
    const id = byte(), len = u32();
    if (len > end - pos) fail();
    end = pos + len;
    if (![1, 2, 3, 7].includes(id)) { pos = end; continue; }
    if (seen.has(id)) fail(); seen.add(id);
    const n = count(100000);
    for (let i = 0; i < n; i++) {
      if (id === 1) {
        if (byte() !== 0x60) fail();
        const p = count(1024); let allI64 = true;
        for (let j = 0; j < p; j++) {
          const t = byte(); if (![0x7f,0x7e,0x7d,0x7c,0x7b,0x70,0x6f].includes(t)) fail();
          allI64 = allI64 && t === 0x7e;
        }
        const r = count(1024); let resultI64 = r === 1;
        for (let j = 0; j < r; j++) {
          const t = byte(); if (![0x7f,0x7e,0x7d,0x7c,0x7b,0x70,0x6f].includes(t)) fail();
          resultI64 = resultI64 && t === 0x7e;
        }
        types.push({ p, allI64, resultI64 });
      } else if (id === 2) {
        name(); name(); if (byte() !== 0) fail(); imported.push(u32());
      } else if (id === 3) {
        defined.push(u32());
      } else {
        const key = name(), kind = byte(), index = u32();
        if (key.length === 4 && key[0] === 109 && key[1] === 97 && key[2] === 105 && key[3] === 110) {
          if (kind !== 0 || main !== null) fail(); main = index;
        }
      }
    }
    if (pos !== end) fail();
  }
  if (main === null || main < imported.length || main - imported.length >= defined.length) fail();
  const t = types[defined[main - imported.length]];
  if (!t || t.p !== arity || !t.allI64 || !t.resultI64) fail();
}

function guest(bytes, maxOutput, maxCounters, scalarInputs) {
  const mod = new WebAssembly.Module(bytes);
  if (scalarInputs !== null) requireScalarAbi(bytes, scalarInputs.length);
  const metadata = WebAssembly.Module.customSections(mod, 'atto.coverage.functions.v1');
  if (metadata.length > 1) throw Error('duplicate function inventory');
  const functionMode = metadata.length === 1;
  const siteMetadata = WebAssembly.Module.customSections(mod, 'atto.coverage.sites.v1');
  if (siteMetadata.length > 1 || (functionMode && siteMetadata.length)) throw Error('mixed or duplicate coverage inventory');
  const siteMode = siteMetadata.length === 1;
  const inventoryCount = functionMode ? readFunctionInventory(new Uint8Array(metadata[0])) :
    siteMode ? readSiteInventory(new Uint8Array(siteMetadata[0]), maxCounters) : 0;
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
  if (scalarInputs !== null && inst.exports.main.length !== scalarInputs.length)
    throw Error('scalar argument arity mismatch');
  const names = Object.keys(inst.exports).filter(n => n.startsWith('__atto_cov_'));
  if (names.length > maxCounters || (functionMode && (names.length === 0 || names.length > 4096)))
    throw Error('counter budget exceeded');
  // Importing an exported Wasm function into this exact () -> i32 signature
  // validates its Wasm type; JS Number alone cannot distinguish floats.
  const signature = (functionMode || siteMode) ? new WebAssembly.Module(Uint8Array.from([
    0,97,115,109,1,0,0,0, 1,5,1,96,0,1,siteMode?126:127, 2,7,1,1,109,1,102,0,0
  ])) : null;
  const getters = [];
  if (functionMode || siteMode) {
    if (inventoryCount !== names.length) throw Error('getter counter count mismatch');
    const prefix = siteMode ? '__atto_cov_site_' : '__atto_cov_fn_';
    for (let i=0;i<names.length;i++) {
      const getter=inst.exports[prefix+i];
      if(typeof getter!=='function')throw Error('invalid or sparse coverage getter');
      new WebAssembly.Instance(signature,{m:{f:getter}});
      if(getter()!==(siteMode?0n:0))throw Error('nonzero initial coverage counter');
      getters.push(getter);
    }
  } else if (names.some(n=>n.startsWith('__atto_cov_site_') || n.startsWith('__atto_cov_fn_'))) {
    throw Error('getter export without inventory');
  }
  let ret = null, trap = null, result;
  try { result = scalarInputs === null ? inst.exports.main() : inst.exports.main(...scalarInputs.map(v => BigInt(v))); }
  catch (e) { trap = String(e && e.message || e).slice(0, 200); }
  if (trap === null) {
    if (scalarInputs !== null && typeof result !== 'bigint')
      throw Error('scalar profile requires BigInt result');
    ret = String(result);
  }
  if (outputExceeded) throw Error('guest output budget exceeded');
  const counters = [];
  for (let i = 0; i < names.length; i++) {
    if (functionMode) {
      const v=getters[i]();
      if(!Number.isInteger(v)||v < -2147483648 || v > 2147483647)throw Error('invalid i32 function counter');
      counters.push(v>>>0);
      continue;
    }
    if (siteMode) {
      const v = getters[i]();
      if (typeof v !== 'bigint' || v < 0n || v > 4294967295n) throw Error('invalid i64 site counter');
      counters.push(Number(v));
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
  return { ret, trap, panic, stdout: out.join(''), counters, profile:functionMode?'functions-v1':siteMode?'sites-v1':'legacy-i64' };
}
const source = `import { parentPort, workerData } from 'node:worker_threads';
const readFunctionInventory = (${readFunctionInventory.toString()});
const readSiteInventory = (${readSiteInventory.toString()});
const requireScalarAbi = (${requireScalarAbi.toString()});
try { parentPort.postMessage({ok: (${guest.toString()})(workerData.bytes, workerData.maxOutput, workerData.maxCounters, workerData.scalarInputs)}); }
catch(e) { parentPort.postMessage({error: String(e?.message || e).slice(0,200)}); }`;
const worker = new Worker(new URL('data:text/javascript,' + encodeURIComponent(source)), {
  workerData: { bytes, maxOutput: MAX_OUTPUT, maxCounters: MAX_COUNTERS, scalarInputs },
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

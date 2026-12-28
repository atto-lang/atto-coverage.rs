// Host-only bounded Wasm runner. The worker can be terminated even if guest
// main or start never returns. JS heap limits do not bound Wasm linear memory.
import { readFileSync } from 'node:fs';
import { Worker } from 'node:worker_threads';
const bytes = readFileSync(0);
const MAX_OUTPUT = 1024 * 1024;
const MAX_COUNTERS = 1_000_000;
const TIMEOUT_MS = 10_000;
// The browser runtime's limits.
const MAX_ACTORS = 16;
const MAX_MAILBOX = 10_000;
function guest(bytes, { maxOutput, maxCounters, maxActors, maxMailbox }) {
  const mod = new WebAssembly.Module(bytes);
  let outputBytes = 0, outputExceeded = false;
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
  // One Wasm instance for main plus one per actor, as in the browser runtime.
  // Mail drains after main returns, FIFO, actor by actor in spawn order: one
  // valid schedule of the concurrent program.
  const actors = [], instances = [];
  const imports = (self, inActor) => ({
    print_i64: v => append(String(v)),
    print_bool: v => append(v ? 'true' : 'false'),
    print_f64: v => append(String(v)),
    print_newline: () => append('\n'),
    // Compiler ABI: print_str(i32 offset, i32 len), both unsigned.
    print_str: (offset, length) => {
      const ptr = offset >>> 0, len = length >>> 0;
      if (len > maxOutput - outputBytes) {
        outputExceeded = true;
        throw Error('guest string output budget exceeded');
      }
      const mem = self.exports?.memory;
      if (!(mem instanceof WebAssembly.Memory)) throw Error('guest memory unavailable');
      const size = mem.buffer.byteLength;
      if (ptr > size || len > size - ptr) throw Error('guest string outside memory');
      append(dec.decode(new Uint8Array(mem.buffer, ptr, len)));
    },
    actor_spawn: type => {
      if (inActor) throw Error('spawn inside an actor');
      if (actors.length >= maxActors) throw Error('too many actors');
      const actor = { type, queue: [], exports: instantiate(true) };
      actor.exports.actor_init(type);
      return actors.push(actor) - 1;
    },
    actor_send: (ref, value) => {
      if (inActor) throw Error('send inside an actor');
      const actor = actors[ref];
      if (!actor) throw Error('unknown actor');
      if (actor.queue.length >= maxMailbox) throw Error('mailbox full');
      actor.queue.push(value);
    },
  });
  function instantiate(inActor) {
    const self = {};
    self.exports = new WebAssembly.Instance(mod, { atto: imports(self, inActor) }).exports;
    instances.push(self.exports);
    return self.exports;
  }
  const supplied = imports({}, false);
  for (const i of WebAssembly.Module.imports(mod)) {
    if (i.module !== 'atto' || i.kind !== 'function' || !Object.hasOwn(supplied, i.name))
      throw Error(`unsupported guest import ${i.module}.${i.name}`);
  }
  const root = instantiate(false);
  if (typeof root.main !== 'function') throw Error('missing main');
  let ret = null, trap = null;
  try {
    const value = String(root.main());
    for (const a of actors)
      a.queue.forEach((mail, seq) => a.exports.actor_receive(a.type, mail, BigInt(seq)));
    ret = value;
  } catch (e) { trap = String(e && e.message || e).slice(0, 200); }
  if (outputExceeded) throw Error('guest output budget exceeded');
  const names = Object.keys(root).filter(n => n.startsWith('__atto_cov_'));
  if (names.length > maxCounters) throw Error('counter budget exceeded');
  const counters = [];
  for (let i = 0; i < names.length; i++) {
    let total = 0n;
    for (const exports of instances) {
      const g = exports[`__atto_cov_${i}`];
      // Current canonical compiler exports i64 globals. Reject Number-valued
      // globals: i32 and integral f32/f64 cannot be distinguished by JS value.
      if (!(g instanceof WebAssembly.Global) || typeof g.value !== 'bigint')
        throw Error('invalid or sparse i64 coverage counter');
      if (g.value < 0n || g.value > 4294967295n) throw Error('coverage counter outside u32 range');
      total += g.value;
    }
    // u32::MAX means saturated, for the sum as for each instance.
    counters.push(Number(total > 4294967295n ? 4294967295n : total));
  }
  const panics = instances.map(e => e.panic_code === undefined ? 0 : e.panic_code.value);
  if (!panics.every(Number.isSafeInteger)) throw Error('invalid panic code');
  return { ret, trap, panic: panics.find(p => p !== 0) ?? 0, stdout: out.join(''), counters };
}
const source = `import { parentPort, workerData } from 'node:worker_threads';
try { parentPort.postMessage({ok: (${guest.toString()})(workerData.bytes, workerData.limits)}); }
catch(e) { parentPort.postMessage({error: String(e?.message || e).slice(0,200)}); }`;
const worker = new Worker(new URL('data:text/javascript,' + encodeURIComponent(source)), {
  workerData: { bytes, limits: { maxOutput: MAX_OUTPUT, maxCounters: MAX_COUNTERS, maxActors: MAX_ACTORS, maxMailbox: MAX_MAILBOX } },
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

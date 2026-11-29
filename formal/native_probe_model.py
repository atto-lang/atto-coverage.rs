#!/usr/bin/env python3
"""Executable native LLVM reference producer; not an Atto compiler test."""
import itertools
import os
import pathlib
import shutil
import subprocess
import tempfile

SITES = ('acquire_ok', 'acquire_error', 'cancel', 'write_error', 'write_ok',
         'cleanup_cancel', 'cleanup_error', 'cleanup_normal', 'close_ok', 'close_error')
N = len(SITES)


def render(enabled):
    def hit(name):
        return f'  call void @cov_hit(i32 {SITES.index(name)})\n' if enabled else ''
    header = '@closed = global i32 0\n'
    if enabled:
        header += f'''@cov_bank = internal global [{N} x i32] zeroinitializer, align 4

define internal void @cov_hit(i32 %index) {{
entry:
  %ptr = getelementptr inbounds [{N} x i32], ptr @cov_bank, i32 0, i32 %index
  br label %retry
retry:
  %old = load atomic i32, ptr %ptr monotonic, align 4
  %full = icmp eq i32 %old, -1
  br i1 %full, label %done, label %update
update:
  %next = add i32 %old, 1
  %pair = cmpxchg ptr %ptr, i32 %old, i32 %next monotonic monotonic
  %ok = extractvalue {{ i32, i1 }} %pair, 1
  br i1 %ok, label %done, label %retry
done:
  ret void
}}

define i32 @cov_get(i32 %index) {{
entry:
  %valid = icmp ult i32 %index, {N}
  br i1 %valid, label %read, label %bad
read:
  %ptr = getelementptr inbounds [{N} x i32], ptr @cov_bank, i32 0, i32 %index
  %v = load atomic i32, ptr %ptr monotonic, align 4
  ret i32 %v
bad:
  ret i32 -1
}}
'''
    return header + f'''
define i32 @save(i32 %flags) {{
entry:
  %a = and i32 %flags, 1
  %acq_failed = icmp ne i32 %a, 0
  br i1 %acq_failed, label %acq_err, label %acq_ok
acq_err:
{hit('acquire_error')}  ret i32 1
acq_ok:
{hit('acquire_ok')}  %c = and i32 %flags, 2
  %cancelled = icmp ne i32 %c, 0
  br i1 %cancelled, label %cancel, label %write
cancel:
{hit('cancel')}{hit('cleanup_cancel')}  br label %cleanup
write:
  %w = and i32 %flags, 4
  %write_failed = icmp ne i32 %w, 0
  br i1 %write_failed, label %write_err, label %write_ok
write_err:
{hit('write_error')}{hit('cleanup_error')}  br label %cleanup
write_ok:
{hit('write_ok')}{hit('cleanup_normal')}  br label %cleanup
cleanup:
  %prior = phi i32 [2, %cancel], [3, %write_err], [0, %write_ok]
  %count = load i32, ptr @closed
  %next = add i32 %count, 1
  store i32 %next, ptr @closed
  %d = and i32 %flags, 8
  %close_failed = icmp ne i32 %d, 0
  br i1 %close_failed, label %close_err, label %close_ok
close_err:
{hit('close_error')}  %no_prior = icmp eq i32 %prior, 0
  %result = select i1 %no_prior, i32 4, i32 %prior
  ret i32 %result
close_ok:
{hit('close_ok')}  ret i32 %prior
}}
'''


def oracle(mask):
    # Independent specification for this fixture only, not normative Atto
    # exception precedence. Acquisition > cancellation > write > close.
    acq, cancel, write, close = (bool(mask & (1 << i)) for i in range(4))
    if acq:
        return 1, 0, {'acquire_error'}
    expected = {'acquire_ok', 'close_error' if close else 'close_ok'}
    if cancel:
        expected |= {'cancel', 'cleanup_cancel'}
    elif write:
        expected |= {'write_error', 'cleanup_error'}
    else:
        expected |= {'write_ok', 'cleanup_normal'}
    return (2 if cancel else 3 if write else 4 if close else 0), 1, expected


def run(command):
    return subprocess.check_output(command, text=True).strip()


def check():
    clang = os.environ.get('CLANG', 'clang')
    nm = os.environ.get('NM', 'nm')
    if not shutil.which(clang) or not shutil.which(nm):
        raise RuntimeError('clang and nm are required; no silent skip')
    total = 0
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        for opt, enabled in itertools.product(('-O0', '-O2'), (False, True)):
            ir = render(enabled)
            ll = root / 'guest.ll'
            ll.write_text(ir)
            harness = root / 'harness.c'
            harness.write_text('''#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
extern int save(int);
extern int closed;
''' + ('extern uint32_t cov_get(uint32_t);\n' if enabled else '') + '''int main(int argc, char **argv) {
  if (argc != 2) return 99;
  int value = save(atoi(argv[1]));
  printf("%d %d", value, closed);
''' + (f'  for (uint32_t i=0; i<{N}; ++i) printf(" %u", cov_get(i));\n' if enabled else '') + '''  puts("");
  return 0;
}
''')
            exe = root / 'guest'
            subprocess.run([clang, '-Wno-override-module', opt, str(ll), str(harness), '-o', str(exe)], check=True)
            symbols = run([nm, str(exe)])
            if not enabled:
                assert 'cov_' not in ir and 'cov_' not in symbols
            else:
                assert 'cov_get' in symbols
            seen = set()
            for mask in range(16):
                values = list(map(int, run([str(exe), str(mask)]).split()))
                value, closes, expected = oracle(mask)
                assert values[:2] == [value, closes], (opt, enabled, mask, values)
                if enabled:
                    assert values[2:] == [int(site in expected) for site in SITES], (opt, mask, values)
                    seen |= expected
                else:
                    assert len(values) == 2
                total += 1
            if enabled:
                assert seen == set(SITES), (opt, seen)
    print(f'Native LLVM reference: {total}/{total} executions, 10/10 obligations at O0/O2; disabled symbols absent')


def check_wasm():
    clang = os.environ.get('CLANG', 'clang')
    node = os.environ.get('NODE', 'node')
    if not shutil.which(clang) or not shutil.which(node):
        raise RuntimeError('clang and node are required; no silent skip')
    js = """const fs = require('fs');
const m = new WebAssembly.Module(fs.readFileSync(process.argv[1]));
if (WebAssembly.Module.imports(m).length !== 0) throw Error('unexpected imports');
const enabled = process.argv[2] === '1';
const names = WebAssembly.Module.exports(m).map(e => e.name);
if (names.some(n => n.startsWith('cov_')) !== enabled) throw Error('bad exports');
for (let flags=0; flags<16; ++flags) {
  const e = new WebAssembly.Instance(m).exports;
  const value = e.save(flags);
  const closed = new Int32Array(e.memory.buffer)[e.closed.value / 4];
  const hits = enabled ? Array.from({length:10}, (_, i) => e.cov_get(i) >>> 0) : [];
  console.log(JSON.stringify([value, closed, ...hits]));
}"""
    import json
    total = 0
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        for opt, enabled in itertools.product(('-O0', '-O2'), (False, True)):
            ir = render(enabled)
            ll = root / 'guest.ll'
            ll.write_text(ir)
            wasm = root / 'guest.wasm'
            command = [clang, '--target=wasm32', '-Wno-override-module', opt,
                       '-matomics', '-mbulk-memory', '-nostdlib', '-Wl,--no-entry',
                       '-Wl,--export=save', '-Wl,--export=closed', '-Wl,--shared-memory',
                       '-Wl,--max-memory=131072', '-Wl,--initial-memory=131072']
            if enabled:
                command.append('-Wl,--export=cov_get')
            else:
                assert 'cov_' not in ir
            subprocess.run(command + [str(ll), '-o', str(wasm)], check=True)
            rows = run([node, '-e', js, str(wasm), str(int(enabled))]).splitlines()
            assert len(rows) == 16
            seen = set()
            for mask, row in enumerate(rows):
                value, closes, expected = oracle(mask)
                assert json.loads(row) == [value, closes] + ([int(s in expected) for s in SITES] if enabled else [])
                if enabled:
                    seen |= expected
                total += 1
            if enabled:
                assert seen == set(SITES)
    print(f'Wasm reference: {total}/{total} executions, 10/10 obligations at O0/O2; disabled exports absent')


if __name__ == '__main__':
    check()
    check_wasm()

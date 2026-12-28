"""Actual Node worker receipts for multi-function counter ordinals.
Synthetic Wasm only; no source compiler or Rust qualification claim.
"""
from concurrent.futures import ThreadPoolExecutor
from itertools import permutations, product
import json
import os
import subprocess
from combined_wasm_profiles import RUNNER, body, name, section, sleb, vector, need


def module(functions, order, values):
    # Distinct counter slots, exported in arbitrary order. The guest writes
    # one value per slot, and the receipt must retain ordinal order.
    ty = b'\x7f' if functions else b'\x7e'
    op = b'\x41' if functions else b'\x42'
    types = [b'\x60\x02\x7e\x7e\x01\x7e']
    if functions:
        types.append(b'\x60\x00\x01\x7f')
    names = [name('main') + b'\x00\x00']
    prefix = '__atto_cov_fn_' if functions else '__atto_cov_'
    for i in order:
        names.append(name(prefix + str(i)) + (bytes([0, i+1]) if functions else bytes([3, i])))
    writes = b''.join(op + sleb(v-2**32 if functions and v >= 2**31 else v)
                      + bytes([0x24, i]) for i, v in enumerate(values))
    bodies = [body(writes + b'\x20\x00\x20\x01\x7d')]
    if functions:
        bodies.extend(body(bytes([0x23, i])) for i in range(3))
    wasm = (b'\x00asm\x01\x00\x00\x00' + section(1, vector(types))
            + section(3, vector([b'\x00'] + ([b'\x01']*3 if functions else [])))
            + section(6, vector([ty+b'\x01'+op+b'\x00\x0b']*3))
            + section(7, vector(names)) + section(10, vector(bodies)))
    if functions:
        wasm += section(0, name('atto.coverage.functions.v1') + vector([name(s) for s in ('f','g','main')]))
    return wasm


def check(case):
    functions, order, values, inputs = case
    env = dict(os.environ)
    env.pop('NODE_OPTIONS', None)
    env['ATTO_COVERAGE_SCALAR_INPUTS_JSON'] = json.dumps([str(x) for x in inputs])
    p = subprocess.run(['node', '--input-type=module', '-e', RUNNER],
                       input=module(functions, order, values), env=env,
                       capture_output=True, timeout=15)
    need(p.returncode == 0, (case, p.stderr))
    result = json.loads(p.stdout)
    want = ((inputs[0] - inputs[1] + 2**63) % 2**64) - 2**63
    need((result['ret'], result['trap'], result['panic'], result['stdout'],
          result['counters'], result['profile']) ==
         (str(want), None, 0, '', list(values),
          'functions-v1' if functions else 'legacy-i64'), (case, result))
    # An export-order collector would misattribute these distinct values.
    return tuple(values[i] for i in order) != tuple(values)


def main():
    cases = list(product((False, True), permutations(range(3)),
                         [(0, 1, 2**32-1), (2**31-1, 2**31, 2**32-2)],
                         [(-2**63, 1), (8, 3)]))
    with ThreadPoolExecutor(max_workers=4) as pool:
        witnesses = sum(pool.map(check, cases))
    need((len(cases), witnesses) == (48, 40), (len(cases), witnesses))
    print(f'COUNTER_ORDINALS cases={len(cases)} export_order_alias_witnesses={witnesses}')


if __name__ == '__main__':
    main()

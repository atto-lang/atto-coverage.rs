"""Actual Node worker tests: independent scalar-input and counter ABI profiles.
Synthetic arithmetic modules only; not source compiler or Rust execution.
"""
import concurrent.futures
import itertools
import json
import os
from pathlib import Path
import subprocess

RUNNER = (Path(__file__).resolve().parents[1] / 'runner/run-wasm.mjs').read_text()


def uleb(n):
    out = []
    while n >= 128:
        out.append((n & 127) | 128)
        n >>= 7
    return bytes(out + [n])


def sleb(n):
    out = []
    while True:
        b = n & 127
        n >>= 7
        done = (n == 0 and not b & 64) or (n == -1 and b & 64)
        out.append(b if done else b | 128)
        if done:
            return bytes(out)


def vector(items):
    return uleb(len(items)) + b''.join(items)


def name(value):
    b = value.encode('utf-8')
    return uleb(len(b)) + b


def section(kind, payload):
    return bytes([kind]) + uleb(len(payload)) + payload


def body(code):
    return uleb(len(code) + 2) + b'\x00' + code + b'\x0b'


def module(functions, hit, scalar):
    # main: (i64,i64)->i64 subtract, or ()->i32 constant.
    # The independent counter ABI either exports a global or a typed getter.
    main_type = b'\x60\x02\x7e\x7e\x01\x7e' if scalar else b'\x60\x00\x01\x7f'
    types = [main_type]
    if functions:
        types.append(b'\x60\x00\x01\x7f')
    ty = b'\x7f' if functions else b'\x7e'
    op = b'\x41' if functions else b'\x42'
    signed_hit = hit - 2**32 if functions and hit >= 2**31 else hit
    exports = [name('main') + b'\x00\x00']
    exports.append(name('__atto_cov_fn_0') + b'\x00\x01' if functions else name('__atto_cov_0') + b'\x03\x00')
    result = b'\x20\x00\x20\x01\x7d' if scalar else b'\x41\x2a'
    bodies = [body(op + sleb(signed_hit) + b'\x24\x00' + result)]
    if functions:
        bodies.append(body(b'\x23\x00'))
    wasm = (b'\x00asm\x01\x00\x00\x00' + section(1, vector(types))
            + section(3, vector([b'\x00', b'\x01'] if functions else [b'\x00']))
            + section(6, vector([ty + b'\x01' + op + b'\x00\x0b']))
            + section(7, vector(exports)) + section(10, vector(bodies)))
    if functions:
        wasm += section(0, name('atto.coverage.functions.v1') + vector([name('main')]))
    return wasm


def need(condition, context):
    if not condition:
        raise AssertionError(context)


def execute(case):
    functions, hit, scalar, inputs, expected = case
    env = dict(os.environ)
    env.pop('NODE_OPTIONS', None)
    env.pop('ATTO_COVERAGE_SCALAR_INPUTS_JSON', None)
    if inputs is not None:
        env['ATTO_COVERAGE_SCALAR_INPUTS_JSON'] = json.dumps(inputs)
    p = subprocess.run(['node', '--input-type=module', '-e', RUNNER],
                       input=module(functions, hit, scalar), env=env,
                       capture_output=True, timeout=15)
    if expected is None:
        need(p.returncode != 0 and not p.stdout, (case, p.returncode, p.stdout, p.stderr))
        return False
    need(p.returncode == 0, (case, p.stderr))
    r = json.loads(p.stdout)
    profile = 'functions-v1' if functions else 'legacy-i64'
    need((r['ret'], r['trap'], r['panic'], r['stdout'], r['counters'], r['profile']) ==
         (str(expected), None, 0, '', [hit], profile), (case, r))
    return True


def main():
    values = [-2**63, -1, 0, 1, 2**63 - 1]
    hits = [0, 1, 2**31 - 1, 2**31, 2**32 - 2, 2**32 - 1]
    cases = []
    for functions, (a, b) in itertools.product((False, True), itertools.product(values, repeat=2)):
        want = ((a - b + 2**63) % 2**64) - 2**63
        cases.append((functions, 1, True, [str(a), str(b)], want))
    for functions, hit in itertools.product((False, True), hits):
        cases.append((functions, hit, True, ['8', '3'], 5))
        cases.append((functions, hit, False, None, 42))
    for functions in (False, True):
        cases.extend((functions, 1, True, args, None) for args in ([], ['1'], ['1', '2', '3']))
        cases.append((functions, 1, False, [], None))
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        accepted = sum(pool.map(execute, cases))
    need((len(cases), accepted) == (82, 74), (len(cases), accepted))
    print(f'COMBINED_PROFILES cases={len(cases)} admitted={accepted} denied={len(cases)-accepted}')


if __name__ == '__main__':
    main()

"""Full Node worker invocation, exact classic-Wasm i64 ABI admission."""
import itertools
import json
import os
from pathlib import Path
import subprocess

runner = Path(__file__).resolve().parents[1] / 'runner/run-wasm.mjs'

def section(n, data):
    assert len(data) < 128
    return bytes([n,len(data)]) + data

def export(name, kind, index):
    b = name.encode()
    return bytes([len(b)]) + b + bytes([kind,index])

def module(params, result, body):
    signature = bytes([1,0x60,len(params),*params,1,result])
    code = b'\x00' + body + b'\x0b'
    return (b'\x00asm\x01\x00\x00\x00' + section(1,signature) + section(3,b'\x01\x00') +
            section(6,b'\x01\x7e\x00\x42\x01\x0b') +
            section(7,b'\x02'+export('main',0,0)+export('__atto_cov_0',3,0)) +
            section(10,bytes([1,len(code)])+code))

def invoke(wasm, inputs=None):
    env = dict(os.environ)
    env.pop('NODE_OPTIONS',None)
    env.pop('ATTO_COVERAGE_SCALAR_INPUTS_JSON',None)
    if inputs is not None: env['ATTO_COVERAGE_SCALAR_INPUTS_JSON']=json.dumps(inputs)
    return subprocess.run(['node','--input-type=module','-e',runner.read_text()],input=wasm,capture_output=True,timeout=15,env=env)

sub = module([0x7e,0x7e],0x7e,b'\x20\x00\x20\x01\x7d')
checks = runs = 0
values = [-9223372036854775808,-1,0,1,9223372036854775807]
for a,b in itertools.product(values,repeat=2):
    p=invoke(sub,[str(a),str(b)]);runs+=1
    assert p.returncode==0,p.stderr;checks+=1
    r=json.loads(p.stdout)
    expected=((a-b+2**63)%2**64)-2**63
    assert r['ret']==str(expected) and r['trap'] is None and r['counters']==[1];checks+=1
# Concrete old JS-only admission false pass: externref identity.
ref=module([0x6f],0x6f,b'\x20\x00')
p=invoke(ref,['42']);runs+=1
assert p.returncode!=0 and not p.stdout and b'ABI' in p.stderr;checks+=1
# Negative controls for non-i64 returns, incorrect arity and legacy behavior.
i32=module([],0x7f,b'\x41\x2a')
for wasm,inputs in ((i32,[]),(sub,['1']),(sub,['1','2','3'])):
    p=invoke(wasm,inputs);runs+=1
    assert p.returncode!=0 and not p.stdout and b'ABI' in p.stderr;checks+=1
p=invoke(i32);runs+=1
assert p.returncode==0 and json.loads(p.stdout)['ret']=='42';checks+=1
print(dict(actual_worker_runs=runs,checks=checks))

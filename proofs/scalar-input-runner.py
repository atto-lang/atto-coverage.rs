"""Execute actual Node Wasm runner on synthetic scalar input fixtures."""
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
    return subprocess.run(['node',str(runner)],input=wasm,capture_output=True,timeout=15,env=env)

# Independent exact arithmetic oracle for actual supplied ordered arguments.
sub = module([0x7e,0x7e],0x7e,b'\x20\x00\x20\x01\x7d')
checks = runs = 0
values = [-9223372036854775808,-1,0,1,9223372036854775807]
for a,b in itertools.product(values,repeat=2):
    p=invoke(sub,[str(a),str(b)]);runs+=1
    assert p.returncode==0,p.stderr;checks+=1
    r=json.loads(p.stdout)
    expected=((a-b+2**63)%2**64)-2**63
    assert r['ret']==str(expected) and r['trap'] is None and r['counters']==[1];checks+=1
for bad in ([],['1'],['1','2','3'],['01','0'],['-0','0'],['9223372036854775808','0'],['-9223372036854775809','0'],[1,'2'],['1\n','2'],['+1','0'],None):
    # None exercises the unchanged legacy invocation, which traps on missing i64 args.
    p=invoke(sub,bad);runs+=1
    if bad is None:
        assert p.returncode==0 and json.loads(p.stdout)['trap'] is not None
    else:
        assert p.returncode!=0 and not p.stdout
    checks+=1
# Wrong result type is not a passing string-equivalent scalar return.
i32=module([],0x7f,b'\x41\x2a')
p=invoke(i32,[]);runs+=1
assert p.returncode!=0 and not p.stdout;checks+=1
p=invoke(i32);runs+=1
assert p.returncode==0 and json.loads(p.stdout)['ret']=='42';checks+=1
print(dict(actual_wasm_runs=runs,checks=checks,ordered_input_cases=25,negative_or_legacy_cases=runs-25))

"""Actual Node Wasm runner, synthetic modules, finite contract predicate model."""
import itertools
import json
import os
from pathlib import Path
import subprocess

runner = Path(__file__).resolve().parents[1] / 'runner/run-wasm.mjs'

def uleb(n):
    result = bytearray()
    while n >= 128:
        result.append((n & 127) | 128)
        n >>= 7
    result.append(n)
    return bytes(result)

def section(n, data):
    return bytes([n]) + uleb(len(data)) + data

def export(name, kind, index):
    b = name.encode()
    return uleb(len(b)) + b + bytes([kind,index])

def wasm(ret, counter, trap):
    # () -> i64, a single exported i64 coverage global, no imports.
    # The test fixtures are deliberately synthetic, not compiler products.
    value = b'\x01' if counter else b'\x00'
    code = b'\x00\x00\x0b' if trap else bytes([0,0x42,ret,0x0b])
    return (b'\x00asm\x01\x00\x00\x00' + section(1,b'\x01\x60\x00\x01\x7e') +
            section(3,b'\x01\x00') + section(6,b'\x01\x7e\x00\x42'+value+b'\x0b') +
            section(7,b'\x02'+export('main',0,0)+export('__atto_cov_0',3,0)) +
            section(10,b'\x01'+uleb(len(code))+code))

checks = cases = actual = no_return_check = no_stdout_check = no_hit_check = 0
for ret, counter, trap in itertools.product((21,42),(0,1),(False,True)):
    env = dict(os.environ); env.pop('NODE_OPTIONS',None)
    result = subprocess.run(['node',str(runner)],input=wasm(ret,counter,trap),capture_output=True,check=True,timeout=15,env=env)
    receipt = json.loads(result.stdout)
    actual += 1
    assert receipt['counters']==[counter] and receipt['panic']==0; checks+=1
    assert (receipt['trap'] is not None)==trap; checks+=1
    assert receipt['ret']==(None if trap else str(ret)); checks+=1
    for want, stdout, require_hit in itertools.product(('21','42'),('','wrong'),(False,True)):
        cases+=1
        clean=receipt['trap'] is None and receipt['panic']==0
        returned=receipt['ret']==want
        output=receipt['stdout']==stdout
        hit=not require_hit or receipt['counters'][0]>0
        passes=clean and returned and output and hit
        oracle=not trap and str(ret)==want and stdout=='' and (not require_hit or counter==1)
        assert passes==oracle;checks+=1
        no_return_check+=bool(clean and output and hit and not passes)
        no_stdout_check+=bool(clean and returned and hit and not passes)
        no_hit_check+=bool(clean and returned and output and not passes)
assert min(no_return_check,no_stdout_check,no_hit_check)>0
print(dict(actual_wasm_runs=actual,contract_configurations=cases,checks=checks,return_mutant=no_return_check,stdout_mutant=no_stdout_check,hit_mutant=no_hit_check))

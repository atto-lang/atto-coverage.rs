import subprocess, struct, concurrent.futures, time, json
from pathlib import Path
P=str(Path(__file__).resolve().parents[1]/'runner'/'run-wasm.mjs')
def u(n):
 o=[]
 while n>=128:o.append((n&127)|128);n>>=7
 return bytes(o+[n])
def s(n):
 o=[]
 while True:
  b=n&127;n>>=7;done=(n==0 and not b&64) or (n==-1 and b&64);o.append(b if done else b|128)
  if done:return bytes(o)
def name(x): b=x.encode();return u(len(b))+b
def sec(i,b):return bytes([i])+u(len(b))+b
def vec(xs):return u(len(xs))+b''.join(xs)
def wasm(counters=(),body=b'\x41\x2a',imp=None,main=True,start=False,panic=0,memory=False,locals_=b'\x00',immutable=(),aliases=()):
 types=[b'\x60\x00\x01\x7f']; imports=[]
 if imp:
  mod,fn,arg=imp; types.append(b'\x60'+(b'\x01\x7e' if arg else b'\x00')+b'\x00');imports=[name(mod)+name(fn)+b'\x00\x01']
 glob=[];exports=[]
 if memory:exports.append(name('memory')+b'\x02\x00')
 for i,(key,typ,val) in enumerate(counters):
  init={0x7e:lambda:b'\x42'+s(val),0x7f:lambda:b'\x41'+s(val),0x7d:lambda:b'\x43'+struct.pack('<f',val),0x7c:lambda:b'\x44'+struct.pack('<d',val)}[typ]()
  glob.append(bytes([typ,0 if i in immutable else 1])+init+b'\x0b'); exports.append(name(key)+b'\x03'+u(i))
 for key,i in aliases:exports.append(name(key)+b'\x03'+u(i))
 glob.append(b'\x7f\x01\x41'+s(panic)+b'\x0b');exports.append(name('panic_code')+b'\x03'+u(len(glob)-1))
 if main:exports.append(name('main')+b'\x00'+u(len(imports)))
 funcs=[u(0)]; code=[u(len(body)+len(locals_)+1)+locals_+body+b'\x0b']; startsec=b''
 if start:
  types.append(b'\x60\x00\x00');funcs.append(u(len(types)-1)); loop=b'\x03\x40\x0c\x00\x0b';code.append(u(len(loop)+2)+b'\x00'+loop+b'\x0b');startsec=sec(8,u(len(imports)+1))
 return b'\0asm\x01\0\0\0'+sec(1,vec(types))+(sec(2,vec(imports)) if imports else b'')+sec(3,vec(funcs))+(sec(5,b'\x01\x00\x01') if memory else b'')+sec(6,vec(glob))+sec(7,vec(exports))+startsec+sec(10,vec(code))
C=lambda v,key='__atto_cov_0',typ=0x7e:(key,typ,v)
cases=[]
for v in [0,1,2**31-1,2**31,2**32-2,2**32-1]:cases.append((f'counter-{v}',wasm([C(v)]),0,lambda r,v=v:r['counters']==[v]))
for v in [-1,2**32]:cases.append((f'range-{v}',wasm([C(v)]),4,None))
for typ in [0x7f,0x7d,0x7c]:cases.append((f'wrong-type-{typ}',wasm([C(1,typ=typ)]),4,None))
cases += [('sparse',wasm([C(1,key='__atto_cov_1')]),4,None),('unknown-import',wasm(imp=('atto','toString',False)),4,None),('missing-main',wasm(main=False),4,None),('trap',wasm([C(1)],body=b'\x00'),0,lambda r:r['trap'] is not None),('panic',wasm(panic=3),0,lambda r:r['panic']==3),('large-string',wasm(body=b'\x42'+s(1048577)+b'\x10\x00\x41\x00',imp=('atto','print_str',True)),4,None),('loop-main',wasm(body=b'\x03\x40\x0c\x00\x0b\x41\x00'),124,None),('loop-start',wasm(start=True),124,None)]
for ptr,n,ok in [(65536,0,True),(65537,0,False),(65535,1,True),(65535,2,False),(4294967295,1,False)]:
 packed=(ptr<<32)|n
 if packed>=2**63:packed-=2**64
 body=b'\x42'+s(packed)+b'\x10\x00\x41\x00'
 cases.append((f'print-range-{ptr}-{n}',wasm(body=body,imp=('atto','print_str',True),memory=True),0,lambda r,ok=ok:(r['trap'] is None)==ok))
# 2 million zero-byte calls; a bounded buffer must not retain 2M strings.
body=b'\x41'+s(2000000)+b'\x21\x00\x03\x40\x42\x00\x10\x00\x20\x00\x41\x01\x6b\x22\x00\x0d\x00\x0b\x41\x00'
cases.append(('empty-output-loop',wasm(body=body,imp=('atto','print_str',True),memory=True,locals_=b'\x01\x01\x7f'),0,lambda r:r['trap'] is None and r['stdout']==''))
cases += [
 ('distinct-counter-storage',wasm([C(7),C(11,key='__atto_cov_1')]),0,lambda r:r['counters']==[7,11]),
 ('equal-independent-counters',wasm([C(7),C(7,key='__atto_cov_1')]),0,lambda r:r['counters']==[7,7]),
 ('immutable-counter',wasm([C(1)],immutable=(0,)),4,None),
 ('aliased-counter',wasm([C(1)],aliases=(('__atto_cov_1',0),)),4,None),
 ('nonadjacent-alias',wasm([C(7),C(11,key='__atto_cov_1')],aliases=(('__atto_cov_2',0),)),4,None),
]
def run(c):
 n,b,code,check=c;t=time.monotonic();r=subprocess.run(['node','--input-type=module','-e',Path(P).read_text()],input=b,capture_output=True,timeout=16);d=time.monotonic()-t
 assert r.returncode==code,(n,r.returncode,r.stderr,r.stdout)
 if code==0:assert check(json.loads(r.stdout)),(n,r.stdout)
 else: assert not r.stdout,(n,r.stdout)
 return n,round(d,2)
with concurrent.futures.ThreadPoolExecutor(max_workers=8) as ex:
 for row in ex.map(run,cases):print(*row)
print(f'{len(cases)}/{len(cases)} PASS')

# Exhaustive finite reference model for post-execution marker admission.
# A counter export is a mapping to a physical mutable global; writing each
# ordinal's distinct positive marker leaves the greatest mapped ordinal in
# each physical slot. Every read matches iff that mapping is injective.
from itertools import product
checked = accepted = 0
for physical in range(1,5):
 for mutable in product((False,True), repeat=physical):
  for count in range(1,5):
   for mapping in product(range(physical), repeat=count):
    slots=[0]*physical
    result=True
    for i,slot in enumerate(mapping):
     if not mutable[slot]:
      result=False
      break
     slots[slot]=i+1
    result=result and all(slots[slot]==i+1 for i,slot in enumerate(mapping))
    oracle=len(set(mapping))==count and all(mutable[slot] for slot in mapping)
    assert result==oracle,(physical,mutable,mapping)
    checked+=1
    accepted+=result
assert (checked,accepted)==(6528,189)
print(f"counter storage finite model: {checked} cases, {accepted} admitted")

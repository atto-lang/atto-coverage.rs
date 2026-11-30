"""Actual Node runner boundary cases plus finite artifact-map relation model."""
import subprocess,struct,json,concurrent.futures,itertools
from pathlib import Path
R=(Path(__file__).resolve().parents[1]/'runner'/'run-wasm.mjs').read_text()
def u(n):
 out=[]
 while n>=128:out.append((n&127)|128);n>>=7
 return bytes(out+[n])
def s(n):
 out=[]
 while True:
  b=n&127;n>>=7;done=(n==0 and not b&64) or (n==-1 and b&64);out.append(b if done else b|128)
  if done:return bytes(out)
def name(x):b=x.encode();return u(len(b))+b
def sec(i,b):return bytes([i])+u(len(b))+b
def vec(xs):return u(len(xs))+b''.join(xs)
def module(val=1,typ=127,initial=0,meta=1,export='__atto_cov_fn_0',duplicate=False,params=b'',legacy=False,payload=None):
 def const(v):return {127:lambda:b'\x41'+s(v),126:lambda:b'\x42'+s(v),125:lambda:b'\x43'+struct.pack('<f',v),124:lambda:b'\x44'+struct.pack('<d',v)}[typ]()
 types=[b'\x60\x00\x01\x7f',b'\x60'+u(len(params))+params+b'\x01'+bytes([typ])]
 glob=bytes([typ,1])+const(initial)+b'\x0b'
 main=const(val)+b'\x24\x00\x41\x2a'
 getter=b'\x23\x00'
 def body(b):return u(len(b)+2)+b'\x00'+b+b'\x0b'
 exp=[name('main')+b'\x00\x00',name(export)+(b'\x03\x00' if legacy else b'\x00\x01')]
 m=b'\0asm\x01\0\0\0'+sec(1,vec(types))+sec(3,vec([b'\0',b'\1']))+sec(6,vec([glob]))+sec(7,vec(exp))+sec(10,vec([body(main),body(getter)]))
 if meta is not None:
  custom=sec(0,name('atto.coverage.functions.v1')+(u(meta)+name('main') if payload is None else payload))
  m+=custom*(2 if duplicate else 1)
 return m
cases=[]
for n in [0,1,2147483647,2147483648,4294967294,4294967295]:
 v=n if n<2**31 else n-2**32
 cases.append((f'getter-{n}',module(v),0,n,'functions-v1'))
for typ in [126,125,124]:cases.append((f'wrong-type-{typ}',module(1,typ=typ),4,None,None))
cases += [('wrong-arity',module(params=b'\x7f'),4,None,None),('nonzero-initial',module(initial=1),4,None,None),('count-mismatch',module(meta=2),4,None,None),('duplicate',module(duplicate=True),4,None,None),('sparse',module(export='__atto_cov_fn_1'),4,None,None),('no-metadata',module(meta=None),4,None,None),('legacy',module(1,typ=126,meta=None,export='__atto_cov_0',legacy=True),0,1,'legacy-i64')]
# Exercise the full worker, not only the extracted metadata parser.
for symbol in ['日本語','\ufeff','x'*512]:
 cases.append(('valid-symbol',module(payload=u(1)+name(symbol)),0,1,'functions-v1'))
for label,payload in [('empty-symbol',u(1)+name('')),('oversized-symbol',u(1)+name('x'*513)),
 ('control-symbol',u(1)+name('a\x00')),('missing-symbol',u(1)),('trailing-data',u(1)+name('main')+b'\0'),
 ('invalid-utf8',u(1)+u(1)+b'\xff'),('noncanonical-length',u(1)+b'\x81\x00a')]:
 cases.append((label,module(payload=payload),4,None,None))
def need(ok,detail):
 if not ok:raise AssertionError(detail)
def run(c):
 n,b,code,hit,profile=c
 r=subprocess.run(['node','--input-type=module','-e',R],input=b,capture_output=True,timeout=16)
 need(r.returncode==code,(n,r.returncode,r.stderr,r.stdout))
 if code==0:
  j=json.loads(r.stdout);need(j['ret']=='42' and j['counters']==[hit] and j['profile']==profile,(n,j))
 else:need(not r.stdout,(n,r.stdout))
 return n
with concurrent.futures.ThreadPoolExecutor(max_workers=4) as ex:
 for n in ex.map(run,cases):print(n,'PASS')
print(f'{len(cases)}/{len(cases)} exact runner cases passed')
# Reference predicate only; no claim of Rust execution.
count=0;admit=0
symbols=('a','b')
for order,ids,kind,sym,manifest in itertools.product(itertools.permutations(range(2)),itertools.product(range(2),repeat=2),itertools.product(('function','branch'),repeat=2),itertools.product(('a','b'),repeat=2),(False,True)):
 rows=[(ids[i],kind[i],sym[i]) for i in order]
 actual=not manifest and all(row==(i,'function',symbols[i]) for i,row in enumerate(rows))
 expected=not manifest and rows==[(0,'function','a'),(1,'function','b')]
 need(actual==expected,rows)
 count+=1;admit+=actual
print(f'{count}/{count} bounded map worlds, {admit} admitted (reference only)')

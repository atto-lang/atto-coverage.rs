"""Execute production SQL on production schema; not native Rust execution."""
import itertools
import pathlib
import sqlite3
import tempfile
import hashlib

root = pathlib.Path(__file__).resolve().parents[1] / 'src'
query = (root / 'bound_receipt_rows.sql').read_text()
schema = (root / 'schema.sql').read_text() + (root / 'bound_receipt_schema.sql').read_text()
valid = ('a'*64, 'b'*64, 'c'*64)
wrong = 'd'*64
mutant = query.replace(' OR EXISTS(SELECT 1 FROM cov_assertions a WHERE a.run_id=r.run_id AND a.map_id=r.map_id AND a.passed<>1)', '')
if mutant == query:
    raise RuntimeError('mutation did not apply')


def check(condition):
    if not condition:
        raise AssertionError('receipt oracle mismatch')


def setup(db):
    db.executescript('PRAGMA foreign_keys=ON;'+schema)
    for m in ('map','other'):
        db.execute('INSERT INTO cov_maps VALUES (?,?,?,?,?,?)',(m,'{}','rs','wasm32','tree',1))
        db.execute('INSERT INTO cov_sites VALUES (?,?,?,?,?,?,?,?)',(m,0,'site','function','f','f.atto',1,1))


def add(db,rid,mp,tid,done,ok,lost,sat,binding,failed=False):
    db.execute('INSERT INTO cov_runs VALUES (?,?,?,?,?,?,?)',(rid,mp,tid,int(done),int(ok),str(lost),'fingerprint'))
    db.execute('INSERT INTO cov_hits VALUES (?,?,0,?)',(rid,mp,4294967295 if sat else 1))
    if failed:
        db.execute('INSERT INTO cov_assertions VALUES (?,?,0,?,0)',(rid,mp,'contract'))
    if binding is not None:
        db.execute('INSERT INTO cov_run_bindings_v1 VALUES (?,?,?,?,?)',(rid,mp,*binding))


def eligible(row):
    return row[2:5]==(1,1,'0') and row[5:8]==valid and row[8]==0


def accepted(db, sql=query):
    rows=db.execute(sql,('map',)).fetchall()
    return len(rows)==1 and rows[0][0]=='t' and eligible(rows[0])


db=sqlite3.connect(':memory:')
setup(db)
cases=checks=mutant_counterexamples=0
for bits in itertools.product((False,True),repeat=8):
    complete,passed,loss,saturated,test_ok,inventory_ok,artifact_ok,failed=bits
    for mode in ('single','legacy','missing','retry','unexpected'):
        for table in ('cov_run_bindings_v1','cov_assertions','cov_hits','cov_runs'):
            db.execute('DELETE FROM '+table)
        bind=tuple(v if b else wrong for v,b in zip(valid,(test_ok,inventory_ok,artifact_ok)))
        if mode!='missing':
            add(db,'r','map','t',complete,passed,int(loss),saturated,None if mode=='legacy' else bind,failed)
        if mode=='retry': add(db,'retry','map','t',True,True,0,False,valid)
        if mode=='unexpected': add(db,'extra','map','other',True,True,0,False,valid)
        add(db,'foreign','other','t',True,True,0,False,valid,True)
        oracle=mode=='single' and complete and passed and not loss and not saturated and test_ok and inventory_ok and artifact_ok and not failed
        check(accepted(db)==oracle);checks+=1
        check(all(r[1]!='foreign' for r in db.execute(query,('map',))));checks+=1
        mutant_counterexamples += accepted(db,mutant)!=oracle
        cases+=1
try:
    db.execute('INSERT INTO cov_run_bindings_v1 VALUES (?,?,?,?,?)',('foreign','map',*valid))
except sqlite3.IntegrityError: checks+=1
else: raise AssertionError('foreign binding admitted')
check(mutant_counterexamples>0)
db.close()
with tempfile.TemporaryDirectory() as tmp:
    path=str(pathlib.Path(tmp)/'wal.db')
    r=sqlite3.connect(path,isolation_level=None)
    w=sqlite3.connect(path,isolation_level=None)
    r.execute('PRAGMA journal_mode=WAL')
    setup(r)
    add(r,'r','map','t',True,True,0,False,valid)
    r.execute('BEGIN')
    check(accepted(r));checks+=1
    w.execute('PRAGMA foreign_keys=ON')
    w.execute('INSERT INTO cov_assertions VALUES (?,?,0,?,0)',('r','map','contract'))
    check(accepted(r));checks+=1
    r.execute('COMMIT')
    check(not accepted(r));checks+=1
    check(accepted(r,mutant));checks+=1
    r.close();w.close()
print(dict(cases=cases,checks=checks,failed_assertion_mutant_counterexamples=mutant_counterexamples,wal_snapshot_cases=4))
for name,data in [('sql',query),('schema',schema)]:
    b=data.encode();print(name,hashlib.sha1(b'blob '+str(len(b)).encode()+b'\0'+b).hexdigest())

"""Finite SQL receipt-selection model, not native Rust execution."""
import itertools
import pathlib
import sqlite3
import hashlib
root = pathlib.Path(__file__).resolve().parents[1] / "src"
query = (root / 'bound_receipt_rows.sql').read_text()
schema = (root / 'bound_receipt_schema.sql').read_text()
db = sqlite3.connect(':memory:')
db.executescript('''PRAGMA foreign_keys=ON;
CREATE TABLE cov_runs(run_id TEXT PRIMARY KEY,map_id TEXT NOT NULL,test_id TEXT NOT NULL,complete INT,passed INT,lost_events TEXT,UNIQUE(run_id,map_id));
CREATE TABLE cov_hits(run_id TEXT,map_id TEXT,count INT,FOREIGN KEY(run_id,map_id) REFERENCES cov_runs(run_id,map_id));
'''+schema)
valid = ('a'*64,'b'*64,'c'*64)
wrong = 'd'*64
cases=checks=legacy_mutant=retry_mutant=foreign_mutant=0
# 2^7 combinations, plus absent binding, missing run, retry and unexpected.
for bits in itertools.product((False,True),repeat=7):
    complete,passed,loss,saturated,test_ok,inventory_ok,artifact_ok=bits
    for mode in ('single','legacy','missing','retry','unexpected'):
        db.execute('DELETE FROM cov_run_bindings_v1');db.execute('DELETE FROM cov_hits');db.execute('DELETE FROM cov_runs')
        def add(rid,mp,tid,done,ok,lost,sat,binding):
            db.execute('INSERT INTO cov_runs VALUES (?,?,?,?,?,?)',(rid,mp,tid,int(done),int(ok),str(lost)))
            if sat:db.execute('INSERT INTO cov_hits VALUES (?,?,4294967295)',(rid,mp))
            if binding is not None:db.execute('INSERT INTO cov_run_bindings_v1 VALUES (?,?,?,?,?)',(rid,mp,*binding))
        bind=tuple(v if b else wrong for v,b in zip(valid,(test_ok,inventory_ok,artifact_ok)))
        if mode!='missing':add('r','map','t',complete,passed,int(loss),saturated,None if mode=='legacy' else bind)
        if mode=='retry':add('retry','map','t',True,True,0,False,valid)
        if mode=='unexpected':add('extra','map','other',True,True,0,False,valid)
        add('foreign','other','t',True,True,0,False,valid)
        rows=db.execute(query,('map',)).fetchall()
        def eligible(r):return r[2:5]==(1,1,'0') and r[5:8]==valid and r[8]==0
        accepted=len(rows)==1 and rows[0][0]=='t' and eligible(rows[0])
        oracle=mode=='single' and complete and passed and not loss and not saturated and test_ok and inventory_ok and artifact_ok
        assert accepted==oracle;checks+=1
        assert all(r[1]!='foreign' for r in rows);checks+=1
        cases+=1
        legacy_mutant+= bool(mode=='legacy' and complete and passed and not loss and not saturated)
        retry_mutant+=bool(mode=='retry' and any(eligible(r) for r in rows))
        foreign_mutant+=bool(mode=='missing')
# FK must deny cross-map graft; uniqueness must deny retroactive overwrite via INSERT.
try:db.execute('INSERT INTO cov_run_bindings_v1 VALUES (?,?,?,?,?)',('foreign','map',*valid))
except sqlite3.IntegrityError:checks+=1
else:raise AssertionError('foreign binding admitted')
assert min(legacy_mutant,retry_mutant,foreign_mutant)>0
print(dict(cases=cases,checks=checks,legacy_mutant=legacy_mutant,retry_mutant=retry_mutant,foreign_mutant=foreign_mutant))
for name,data in [('sql',query),('schema',schema)]:
    b=data.encode();print(name,hashlib.sha1(b'blob '+str(len(b)).encode()+b'\0'+b).hexdigest())

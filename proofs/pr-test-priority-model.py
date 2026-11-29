import itertools, sqlite3
# Minimal schema projection of the production receipt/hit view. No compiler execution.
db=sqlite3.connect(':memory:')
db.executescript('''CREATE TABLE cov_runs(run_id TEXT PRIMARY KEY,map_id TEXT,test_id TEXT,complete INT,passed INT,lost_events TEXT); CREATE TABLE cov_hits(run_id TEXT,map_id TEXT,ordinal INT,count INT); CREATE VIEW cov_eligible_hits AS SELECT h.map_id,h.ordinal,h.count,r.test_id,r.run_id FROM cov_hits h JOIN cov_runs r ON r.run_id=h.run_id AND r.map_id=h.map_id WHERE r.complete=1 AND r.passed=1 AND r.lost_events='0' AND h.count<4294967295;''')
# Each test can be absent, passed with any subset of two sites, failed,
# incomplete, lost, saturated, or a duplicate (failure followed by pass).
states=[[],[(1,1,'0',0)],[(1,1,'0',1)],[(1,1,'0',2)],[(1,1,'0',3)],[(1,0,'0',3)],[(0,1,'0',3)],[(1,1,'1',3)],[(1,1,'0',4)],[(1,0,'0',3),(1,1,'0',3)]]
checks=cases=bad_retry=foreign=0
for a,b in itertools.product(states,repeat=2):
 db.execute('DELETE FROM cov_hits');db.execute('DELETE FROM cov_runs')
 for test,runs in [('a',a),('b',b),('unexpected',[(1,1,'0',3)])]:
  for i,(complete,passed,lost,mask) in enumerate(runs):
   rid=f'{test}{i}';db.execute('INSERT INTO cov_runs VALUES (?,?,?,?,?,?)',(rid,'map',test,complete,passed,lost))
   for j in range(2):
    if mask&(1<<j) or mask==4: db.execute('INSERT INTO cov_hits VALUES (?,?,?,?)',(rid,'map',j,4294967295 if mask==4 else 1))
 db.execute("INSERT INTO cov_runs VALUES ('foreign','other','a',1,1,'0')")
 db.execute("INSERT INTO cov_hits VALUES ('foreign','other',0,1)")
 receipts={t:(n,e) for t,n,e in db.execute("SELECT test_id,COUNT(*),SUM(CASE WHEN complete=1 AND passed=1 AND lost_events='0' AND NOT EXISTS (SELECT 1 FROM cov_hits h WHERE h.run_id=cov_runs.run_id AND h.map_id=cov_runs.map_id AND h.count=4294967295) THEN 1 ELSE 0 END) FROM cov_runs WHERE map_id=? GROUP BY test_id ORDER BY test_id LIMIT 100001",('map',))}
 pairs=list(db.execute('SELECT DISTINCT test_id,ordinal FROM cov_eligible_hits WHERE map_id=? ORDER BY test_id,ordinal LIMIT 200001',('map',)))
 for expected in [{'a'},{'b'},{'a','b'}]:
  for sites in [set(),{0},{1},{0,1}]:
   cases+=1
   hits={t:{i for u,i in pairs if u==t and i in sites} if receipts.get(t)==(1,1) else set() for t in expected}
   order=sorted(expected,key=lambda t:(0 if receipts.get(t)!=(1,1) else 1 if hits[t] else 2,-len(hits[t]),t))
   oracle=[]
   for t,runs in [('a',a),('b',b)]:
    if t not in expected:continue
    valid=len(runs)==1 and runs[0][:3]==(1,1,'0') and runs[0][3]!=4
    mask=runs[0][3] if valid else 0
    observed={i for i in sites if mask!=4 and mask&(1<<i)}
    oracle.append((0 if not valid else 1 if observed else 2,-len(observed),t,observed))
   oracle.sort()
   assert order==[r[2] for r in oracle];checks+=1
   assert len(order)==len(set(order))==len(expected) and set(order)==expected;checks+=1
   assert all(hits[t]==obs for _,_,t,obs in oracle);checks+=1
   assert sites-set().union(*hits.values())==sites-set().union(*(r[3] for r in oracle));checks+=1
   if any(receipts.get(t)!=(1,1) and any(u==t and i in sites for u,i in pairs) for t in expected):bad_retry+=1
   if 'a' in expected and 0 in sites and receipts.get('a')==(1,1) and 0 not in hits['a']:foreign+=1
print(dict(cases=cases,assertions=checks,duplicate_retry_mutation_counterexamples=bad_retry,foreign_map_mutation_counterexamples=foreign))

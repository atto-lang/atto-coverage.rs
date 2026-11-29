"""Finite oracle for the v1 coverage qualification predicate, not a Rust proof."""
import itertools
import sqlite3

# Explicit finite model: two required tests, three declared sites. Each test
# has absent, passing, failed, incomplete, lost, duplicate or unexpected evidence.
# Compare the relational gate to a separately expressed specification.
STATES = ('absent', 'pass', 'fail', 'incomplete', 'lost', 'duplicate')
MASKS = range(8)
db = sqlite3.connect(':memory:')
db.executescript('''
CREATE TABLE runs(test TEXT, complete INT, passed INT, lost INT, rid INT PRIMARY KEY);
CREATE TABLE hits(rid INT, site INT);
CREATE VIEW eligible AS SELECT h.site FROM hits h JOIN runs r USING(rid)
WHERE complete=1 AND passed=1 AND lost=0;
''')
checks = 0
for a,b,x,ma,mb,mx in itertools.product(STATES,STATES,('absent','pass'),MASKS,MASKS,MASKS):
    db.execute('DELETE FROM hits'); db.execute('DELETE FROM runs')
    rid=0
    for test,state,mask in (('ok',a,ma),('err',b,mb),('extra',x,mx)):
        if state=='absent': continue
        for _ in range(2 if state=='duplicate' else 1):
            rid+=1
            db.execute('INSERT INTO runs VALUES (?,?,?,?,?)',(test,state!='incomplete',state!='fail',int(state=='lost'),rid))
            db.executemany('INSERT INTO hits VALUES (?,?)',[(rid,i) for i in range(3) if mask&(1<<i)])
    receipts=db.execute('SELECT test,COUNT(*),SUM(CASE WHEN complete=1 AND passed=1 AND lost=0 THEN 1 ELSE 0 END) FROM runs GROUP BY test').fetchall()
    covered=db.execute('SELECT COUNT(DISTINCT site) FROM eligible').fetchone()[0]
    gate=sorted(receipts)==[('err',1,1),('ok',1,1)] and covered==3
    spec=a==b=='pass' and x=='absent' and (ma|mb)==7
    assert gate==spec,(a,b,x,ma,mb,mx)
    checks+=1
print(f'qualification finite relational oracle: {checks}/{checks} states passed')
# Small saturating counter model: all interleavings of two writers with up to
# three hits each; saturation is never reported as an exact count.
checks=0
for seq_len in range(7):
    for seq in itertools.product((0,1),repeat=seq_len):
        if seq.count(0)>3 or seq.count(1)>3: continue
        counter=0; cap=3
        for _ in seq: counter=min(cap,counter+1)
        exported=None if counter==cap else counter
        assert exported==(len(seq) if len(seq)<cap else None)
        checks+=1
print(f'saturating counter finite sequentialization oracle: {checks}/{checks} states passed')

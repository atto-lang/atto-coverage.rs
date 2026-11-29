"""Independent finite SQLite reference model for map/receipt integrity.
Not a Rust execution or authentication of evidence producers.
"""
import itertools
import sqlite3

SQL = """SELECT EXISTS(SELECT 1 FROM cov_runs r WHERE r.map_id=?1 AND (
            (r.complete=1 AND (r.lost_events!='0' OR EXISTS(
              SELECT 1 FROM cov_hits h WHERE h.run_id=r.run_id AND h.map_id=r.map_id AND h.count=4294967295)))
            OR (r.passed=1 AND EXISTS(
              SELECT 1 FROM cov_assertions a WHERE a.run_id=r.run_id AND a.map_id=r.map_id AND a.passed=0))))"""
db = sqlite3.connect(':memory:')
db.executescript('''CREATE TABLE cov_runs(run_id TEXT, map_id TEXT, complete INTEGER, passed INTEGER, lost_events TEXT);
CREATE TABLE cov_hits(run_id TEXT, map_id TEXT, count INTEGER);
CREATE TABLE cov_assertions(run_id TEXT, map_id TEXT, passed INTEGER);''')
# Enumerate two runs, including an independently scoped other map.
profiles = list(itertools.product((0, 1), (0, 1), ('0', '1'), (0, 1, 4294967295), (None, 0, 1)))
def expected(p):
    complete, passed, lost, count, assertion = p
    return (complete and (lost != '0' or count == 4294967295)) or (passed and assertion == 0)
def insert(run, map_id, p):
    complete, passed, lost, count, assertion = p
    db.execute('INSERT INTO cov_runs VALUES (?,?,?,?,?)', (run,map_id,complete,passed,lost))
    if count:
        db.execute('INSERT INTO cov_hits VALUES (?,?,?)', (run,map_id,count))
    if assertion is not None:
        db.execute('INSERT INTO cov_assertions VALUES (?,?,?)', (run,map_id,assertion))
cases = 0
for a,b,same_map in itertools.product(profiles, profiles, (False, True)):
    db.execute('DELETE FROM cov_runs'); db.execute('DELETE FROM cov_hits'); db.execute('DELETE FROM cov_assertions')
    insert('a','m',a); insert('b','m' if same_map else 'other',b)
    got = bool(db.execute(SQL, ('m',)).fetchone()[0])
    assert got == bool(expected(a) or (same_map and expected(b))), (a,b,same_map)
    cases += 1
print(f'receipt SQL/reference equivalence: {cases} cases')
# Denominator equality requires exact ordered metadata, not cardinality alone.
base = ((0,'a','region','f','a.atto',1,1),(1,'b','error','f','a.atto',2,1))
variants = [base, base[:1], base[1:], base[::-1], base + ((2,'c','region','f','a.atto',3,1),)]
for i,row in enumerate(base):
    for j,value in enumerate(row):
        other = list(row); other[j] = value + 10 if isinstance(value,int) else value+'x'
        mutation = list(base); mutation[i] = tuple(other); variants.append(tuple(mutation))
for actual in variants:
    check = len(actual) == len(base) and all(a == b for a,b in zip(actual,base))
    assert check == (actual == base)
print(f'map projection reference: {len(variants)} cases')

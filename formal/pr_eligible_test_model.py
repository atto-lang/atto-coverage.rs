"""Finite SQLite oracle for PR coverage test-ID sample comparison (not Rust execution)."""
import itertools
import sqlite3

QUERY = "SELECT DISTINCT test_id FROM cov_runs WHERE map_id=?1 AND complete=1 AND passed=1 AND lost_events='0' ORDER BY test_id COLLATE BINARY LIMIT 100001"

def main():
    db = sqlite3.connect(':memory:')
    db.execute('CREATE TABLE cov_runs(map_id TEXT, test_id TEXT, complete INTEGER, passed INTEGER, lost_events TEXT)')
    # For each of two test IDs in each map: absent, passing, incomplete,
    # failing, lossy, or duplicate passing receipt.
    variants = ((), ((1,1,'0'),), ((0,1,'0'),), ((1,0,'0'),), ((1,1,'1'),), ((1,1,'0'),(1,1,'0')))
    count = mutants = 0
    for state in itertools.product(range(len(variants)), repeat=4):
        db.execute('DELETE FROM cov_runs')
        expected = {'base': set(), 'head': set()}
        for (m,t), choice in zip(itertools.product(('base','head'), ('a','b')), state):
            db.executemany('INSERT INTO cov_runs VALUES(?,?,?,?,?)', [(m,t,*r) for r in variants[choice]])
            if choice in (1,5): expected[m].add(t)
        actual = {m: {r[0] for r in db.execute(QUERY,(m,))} for m in expected}
        assert actual == expected, state
        comparable = bool(actual['base']) and actual['base'] == actual['head']
        assert comparable == (bool(expected['base']) and not (expected['base'] ^ expected['head']))
        if bool(actual['base']) and bool(actual['head']) and not comparable: mutants += 1
        count += 1
    assert mutants > 0
    print(f'{count}/{count} finite SQLite sample states passed; {mutants} counterexamples to both-nonempty-is-comparable')

if __name__ == '__main__': main()

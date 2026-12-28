"""Exact SQLite predicate for advisory clean coverage receipt cohorts."""
from itertools import product
import sqlite3

SQL = """SELECT EXISTS(SELECT 1 FROM cov_runs WHERE map_id=?1)
        AND NOT EXISTS(SELECT 1 FROM cov_runs r WHERE r.map_id=?1 GROUP BY r.test_id
          HAVING COUNT(*)!=1 OR SUM(CASE WHEN r.complete=1 AND r.passed=1
            AND r.lost_events='0'
            AND NOT EXISTS(SELECT 1 FROM cov_hits h WHERE h.map_id=r.map_id AND h.run_id=r.run_id AND h.count=4294967295)
            AND NOT EXISTS(SELECT 1 FROM cov_assertions a WHERE a.map_id=r.map_id AND a.run_id=r.run_id AND a.passed=0)
            THEN 1 ELSE 0 END)!=1)"""


def main():
    db = sqlite3.connect(':memory:')
    db.executescript('''CREATE TABLE cov_runs(map_id TEXT,run_id TEXT,test_id TEXT,complete INTEGER,passed INTEGER,lost_events TEXT);
    CREATE TABLE cov_hits(map_id TEXT,run_id TEXT,count INTEGER);
    CREATE TABLE cov_assertions(map_id TEXT,run_id TEXT,passed INTEGER);''')
    profiles = list(product(('a', 'b'), (0, 1), (0, 1), ('0', '1'), (0, 1), (0, 1)))
    total = admitted = 0
    for n in range(4):
        for rows in product(profiles, repeat=n):
            db.executescript('DELETE FROM cov_runs;DELETE FROM cov_hits;DELETE FROM cov_assertions;')
            for i, (test, complete, passed, lost, saturated, failed_assertion) in enumerate(rows):
                db.execute('INSERT INTO cov_runs VALUES (?,?,?,?,?,?)', ('m', str(i), test, complete, passed, lost))
                db.execute('INSERT INTO cov_hits VALUES (?,?,?)', ('m', str(i), 4294967295 if saturated else 1))
                db.execute('INSERT INTO cov_assertions VALUES (?,?,?)', ('m', str(i), 0 if failed_assertion else 1))
            # Other-map rows with matching run IDs do not affect this cohort.
            db.execute("INSERT INTO cov_runs VALUES ('other','0','a',0,0,'1')")
            db.execute("INSERT INTO cov_hits VALUES ('other','0',4294967295)")
            db.execute("INSERT INTO cov_assertions VALUES ('other','0',0)")
            expected = bool(rows) and len({r[0] for r in rows}) == len(rows) and all(r[1:] == (1, 1, '0', 0, 0) for r in rows)
            got = bool(db.execute(SQL, ('m',)).fetchone()[0])
            if got != expected:
                raise RuntimeError((rows, got, expected))
            total += 1
            admitted += got
    print(f'clean coverage cohort SQL: {total} cases; {admitted} admitted; {total-admitted} rejected')


if __name__ == '__main__':
    main()

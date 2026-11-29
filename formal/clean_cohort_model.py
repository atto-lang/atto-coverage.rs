"""Finite SQLite oracle for clean PR receipt-cohort admission."""
from itertools import product
import sqlite3

SQL = """SELECT EXISTS(SELECT 1 FROM cov_runs WHERE map_id=?1)
         AND NOT EXISTS(SELECT 1 FROM cov_runs WHERE map_id=?1 GROUP BY test_id
           HAVING COUNT(*)!=1 OR SUM(CASE WHEN complete=1 AND passed=1
             AND lost_events='0' THEN 1 ELSE 0 END)!=1)"""


def main():
    db = sqlite3.connect(':memory:')
    db.execute('CREATE TABLE cov_runs(map_id TEXT,test_id TEXT,complete INTEGER,passed INTEGER,lost_events TEXT)')
    profiles = list(product(('a', 'b'), (0, 1), (0, 1), ('0', '1')))
    total = admitted = 0
    for n in range(4):
        for rows in product(profiles, repeat=n):
            db.execute('DELETE FROM cov_runs')
            db.executemany('INSERT INTO cov_runs VALUES (?,?,?,?,?)', [('m', *r) for r in rows])
            # Unrelated-map failures must never affect the chosen cohort.
            db.execute("INSERT INTO cov_runs VALUES ('other','a',0,0,'1')")
            expected = bool(rows) and len({r[0] for r in rows}) == len(rows) and all(r[1:] == (1, 1, '0') for r in rows)
            got = bool(db.execute(SQL, ('m',)).fetchone()[0])
            assert got == expected, (rows, got, expected)
            total += 1
            admitted += got
    print(f'clean-cohort SQL: {total} cases; {admitted} accepted; {total-admitted} rejected')


if __name__ == '__main__':
    main()

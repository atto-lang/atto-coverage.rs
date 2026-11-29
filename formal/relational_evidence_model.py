"""Finite SQLite reference for persisted hit and assertion projection admission."""
import itertools
import sqlite3

SQL = """SELECT EXISTS(
           SELECT 1 FROM cov_hits h
           LEFT JOIN cov_runs r ON r.run_id=h.run_id AND r.map_id=h.map_id
           LEFT JOIN cov_sites s ON s.map_id=h.map_id AND s.ordinal=h.ordinal
           WHERE h.map_id=?1 AND (r.run_id IS NULL OR s.ordinal IS NULL
             OR typeof(h.ordinal)!='integer' OR typeof(h.count)!='integer'
             OR h.count NOT BETWEEN 1 AND 4294967295)
           UNION ALL
           SELECT 1 FROM cov_assertions a
           LEFT JOIN cov_hits h ON h.run_id=a.run_id AND h.map_id=a.map_id AND h.ordinal=a.ordinal
           WHERE a.map_id=?1 AND (h.run_id IS NULL OR h.count=4294967295
             OR typeof(a.ordinal)!='integer' OR typeof(a.passed)!='integer'
             OR a.passed NOT IN (0,1)))"""
MAX = 4294967295

def main():
    db = sqlite3.connect(':memory:')
    # Deliberately allow damage from another writer; model SQLite affinities.
    db.executescript('''CREATE TABLE cov_runs(run_id TEXT, map_id TEXT);
CREATE TABLE cov_sites(map_id TEXT, ordinal INTEGER);
CREATE TABLE cov_hits(run_id TEXT, map_id TEXT, ordinal INTEGER, count INTEGER);
CREATE TABLE cov_assertions(run_id TEXT, map_id TEXT, ordinal INTEGER, passed INTEGER);''')
    checked = admitted = 0
    for own, run_exists, site_exists, count, assertion in itertools.product(
        (False, True), (False, True), (False, True),
        (None, 0, 1, 1.5, MAX-1, MAX, MAX+1, 'bad'),
        (None, 0, 1, 0.5, 2, 'bad')):
        for table in ('cov_runs','cov_sites','cov_hits','cov_assertions'):
            db.execute('DELETE FROM '+table)
        m = 'm' if own else 'other'
        if run_exists: db.execute('INSERT INTO cov_runs VALUES (?,?)', ('r',m))
        if site_exists: db.execute('INSERT INTO cov_sites VALUES (?,?)', (m,0))
        if count is not None: db.execute('INSERT INTO cov_hits VALUES (?,?,?,?)', ('r',m,0,count))
        if assertion is not None: db.execute('INSERT INTO cov_assertions VALUES (?,?,?,?)', ('r',m,0,assertion))
        hit_ok = count is None or (run_exists and site_exists and isinstance(count,int) and 1 <= count <= MAX)
        assertion_ok = assertion is None or (count is not None and count != MAX and isinstance(assertion,int) and assertion in (0,1))
        expected = own and not (hit_ok and assertion_ok)
        got = bool(db.execute(SQL,('m',)).fetchone()[0])
        assert got == expected, (own,run_exists,site_exists,count,assertion,got,expected)
        checked += 1
        admitted += not got
    print(f'relational evidence model: {checked} cases, {admitted} admitted, {checked-admitted} rejected')

if __name__ == '__main__':
    main()

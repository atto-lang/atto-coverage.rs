"""SQLite reference, not execution of the Rust combined gate.
Run against the repository's actual schema and bound receipt selection SQL.
"""
import itertools
import pathlib
import sqlite3
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
SCHEMA = (ROOT / 'src/schema.sql').read_text()
BINDINGS = (ROOT / 'src/bound_receipt_schema.sql').read_text()
BOUND = (ROOT / 'src/bound_receipt_rows.sql').read_text()
H = 'a' * 64
WRONG = 'b' * 64
VARIANTS = ('absent', 'good', 'legacy', 'wrong', 'incomplete', 'failed',
            'lost', 'saturated', 'unasserted', 'contradiction', 'other-site')


def check(ok, message):
    if not ok:
        raise RuntimeError(message)


def init(db):
    db.execute('PRAGMA foreign_keys=ON')
    db.executescript(SCHEMA + BINDINGS)
    for m in ('local', 'foreign'):
        db.execute('INSERT INTO cov_maps VALUES (?,?,?,?,?,?)', (m, '{}', 'rs', 'host', 'tree', 2))
        for i in range(2):
            db.execute('INSERT INTO cov_sites VALUES (?,?,?,?,?,?,?,?)', (m, i, f's{i}', 'cleanup', 'f', 'f.atto', 1, 1))
    db.commit()


def insert(db, run, test, variant, m='local'):
    if variant == 'absent':
        return
    db.execute('INSERT INTO cov_runs VALUES (?,?,?,?,?,?,?)', (run, m, test, int(variant != 'incomplete'), int(variant != 'failed'), '1' if variant == 'lost' else '0', H))
    if variant != 'legacy':
        db.execute('INSERT INTO cov_run_bindings_v1 VALUES (?,?,?,?,?)', (run, m, WRONG if variant == 'wrong' else H, H, H))
    site = 0 if test != 't1' else 1
    if variant == 'other-site':
        site = 1 - site
    db.execute('INSERT INTO cov_hits VALUES (?,?,?,?)', (run, m, site, 4294967295 if variant == 'saturated' else 1))
    if variant != 'unasserted':
        db.execute('INSERT INTO cov_assertions VALUES (?,?,?,?,?)', (run, m, site, 'exactly_once', int(variant != 'contradiction')))


def bound(db):
    rows = db.execute(BOUND, ('local',)).fetchall()
    return len(rows) == 2 and {r[0] for r in rows} == {'t0', 't1'} and all(r[2:] == (1, 1, '0', H, H, H, 0) for r in rows)


def semantic(db):
    receipts = db.execute("SELECT test_id,COUNT(*),SUM(CASE WHEN complete=1 AND passed=1 AND lost_events='0' THEN 1 ELSE 0 END) FROM cov_runs WHERE map_id=? GROUP BY test_id", ('local',)).fetchall()
    covered = db.execute('SELECT COUNT(DISTINCT ordinal) FROM cov_eligible_hits WHERE map_id=?', ('local',)).fetchone()[0]
    assertions = db.execute('SELECT DISTINCT ordinal,test_id,contract_id FROM cov_index_assertions_v1 WHERE map_id=?', ('local',)).fetchall()
    return sorted(receipts) == [('t0', 1, 1), ('t1', 1, 1)] and covered == 2 and {(0, 't0', 'exactly_once'), (1, 't1', 'exactly_once')} <= set(assertions)


def verify():
    db = sqlite3.connect(':memory:')
    init(db)
    worlds = passed = 0
    for a, b, extra in itertools.product(VARIANTS, VARIANTS, ('absent', 'additional_t0', 'unexpected', 'foreign')):
        db.execute('SAVEPOINT world')
        insert(db, 'a', 't0', a)
        insert(db, 'b', 't1', b)
        if extra == 'additional_t0':
            insert(db, 'c', 't0', 'good')
        elif extra == 'unexpected':
            insert(db, 'c', 't2', 'good')
        elif extra == 'foreign':
            insert(db, 'c', 't0', 'good', 'foreign')
        actual = bound(db) and semantic(db)
        expected = b == 'good' and ((a == 'good' and extra in ('absent', 'foreign')) or (a == 'absent' and extra == 'additional_t0'))
        check(actual == expected, (a, b, extra, actual, expected))
        worlds += 1
        passed += int(actual)
        db.execute('ROLLBACK TO world')
        db.execute('RELEASE world')
    db.close()
    with tempfile.TemporaryDirectory() as d:
        path = pathlib.Path(d) / 'snapshot.db'
        writer = sqlite3.connect(path)
        writer.execute('PRAGMA journal_mode=WAL')
        init(writer)
        insert(writer, 'a', 't0', 'unasserted')
        insert(writer, 'b', 't1', 'good')
        writer.commit()
        reader = sqlite3.connect(path)
        reader.execute('BEGIN')
        check(bound(reader) and not semantic(reader), 'old snapshot')
        writer.execute('UPDATE cov_run_bindings_v1 SET test_sha256=? WHERE run_id=?', (WRONG, 'a'))
        writer.execute('INSERT INTO cov_assertions VALUES (?,?,?,?,?)', ('a', 'local', 0, 'exactly_once', 1))
        writer.commit()
        check(bound(reader) and not semantic(reader), 'reader snapshot drifted')
        reader.commit()
        check(not bound(reader) and semantic(reader), 'new snapshot')
        reader.close()
        writer.close()
    print(f'combined SQLite reference: {worlds} worlds, {passed} qualifying, {worlds-passed} denied; WAL snapshot control passed; SQLite {sqlite3.sqlite_version}')


if __name__ == '__main__':
    verify()

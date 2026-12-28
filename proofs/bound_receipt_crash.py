"""Bounded SQLite crash-prefix experiment, not a proof of the Rust importer.
Run from any directory: python3 proofs/bound_receipt_crash.py.
"""
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1] / 'src'
SCHEMA = (ROOT / 'schema.sql').read_text() + (ROOT / 'bound_receipt_schema.sql').read_text()
QUERY = (ROOT / 'bound_receipt_rows.sql').read_text()
TABLES = ('cov_runs', 'cov_run_bindings_v1', 'cov_hits', 'cov_assertions')
DIGESTS = ('a'*64, 'b'*64, 'c'*64)
WRITES = (
    ('INSERT INTO cov_runs VALUES (?,?,?,?,?,?,?)', ('r','m','t',1,1,'0','fingerprint')),
    ('INSERT INTO cov_run_bindings_v1 VALUES (?,?,?,?,?)', ('r','m',*DIGESTS)),
    ('INSERT INTO cov_hits VALUES (?,?,?,?)', ('r','m',0,1)),
    ('INSERT INTO cov_assertions VALUES (?,?,?,?,?)', ('r','m',0,'contract',1)),
)


def check(condition, message):
    if not condition:
        raise AssertionError(message)


def connect(path):
    db = sqlite3.connect(path, isolation_level=None)
    db.execute('PRAGMA foreign_keys=ON')
    db.execute('PRAGMA synchronous=FULL')
    return db


def child(path, prefix, atomic):
    db = connect(path)
    if atomic:
        db.execute('BEGIN')
    for sql, params in WRITES[:prefix]:
        db.execute(sql, params)
    if atomic and prefix == len(WRITES)+1:
        db.execute('COMMIT')
    # No close, rollback, or Python shutdown hooks.
    os._exit(73)


def inspect(path):
    with connect(path) as db:
        counts = tuple(db.execute('SELECT COUNT(*) FROM '+t).fetchone()[0] for t in TABLES)
        rows = db.execute(QUERY, ('m',)).fetchall()
        bound = len(rows)==1 and rows[0][0]=='t' and rows[0][2:5]==(1,1,'0') and rows[0][5:8]==DIGESTS and rows[0][8]==0
        site = db.execute("SELECT COUNT(*) FROM cov_eligible_hits WHERE map_id='m' AND ordinal=0 AND run_id='r'").fetchone()[0]==1
        assertion = db.execute("SELECT COUNT(*) FROM cov_index_assertions_v1 WHERE map_id='m' AND ordinal=0 AND run_id='r' AND contract_id='contract'").fetchone()[0]==1
        check(db.execute('PRAGMA integrity_check').fetchone()==('ok',), 'database integrity')
        check(not db.execute('PRAGMA foreign_key_check').fetchall(), 'foreign key integrity')
        return counts, bound, site, assertion


def main():
    cases = checks = mutants = 0
    for journal in ('DELETE','WAL'):
        for atomic in (True,False):
            for prefix in range(len(WRITES)+2):
                with tempfile.TemporaryDirectory() as tmp:
                    path = str(Path(tmp)/'receipt.db')
                    db = connect(path)
                    check(db.execute('PRAGMA journal_mode='+journal).fetchone()[0].upper()==journal, 'journal mode')
                    db.executescript(SCHEMA)
                    db.execute('INSERT INTO cov_maps VALUES (?,?,?,?,?,?)', ('m','{}','rs','native','tree',1))
                    db.execute('INSERT INTO cov_sites VALUES (?,?,?,?,?,?,?,?)', ('m',0,'site','function','f','f.atto',1,1))
                    db.close()
                    result = subprocess.run([sys.executable, __file__, '--child', path, str(prefix), str(int(atomic))], timeout=10)
                    check(result.returncode==73, 'child did not reach crash boundary')
                    counts, bound, site, assertion = inspect(path)
                    committed = prefix==len(WRITES)+1
                    if atomic:
                        check(counts==((1,)*4 if committed else (0,)*4), 'partial atomic import')
                        check(bound==site==assertion==committed, 'inconsistent evidence')
                        checks += 2
                    else:
                        check(counts==tuple(int(i<prefix) for i in range(4)), 'unexpected autocommit result')
                        checks += 1
                        mutants += int(0<sum(counts)<4)
                    cases += 1
    check(mutants==6, 'autocommit mutation was not detected')
    print(dict(sqlite=sqlite3.sqlite_version, cases=cases, atomic_cases=12, checks=checks, autocommit_partial_states=mutants))


if __name__=='__main__':
    if len(sys.argv)==5 and sys.argv[1]=='--child':
        child(sys.argv[2], int(sys.argv[3]), bool(int(sys.argv[4])))
    else:
        main()

"""Finite SQLite WAL snapshot model, not native Rust qualification."""
import itertools
import pathlib
import sqlite3
import tempfile
import hashlib

sql = (pathlib.Path(__file__).resolve().parents[1] / 'src/bound_semantic_sites.sql').read_text()
checks = cases = split_false_pass = 0
with tempfile.TemporaryDirectory() as tmp:
    db = str(pathlib.Path(tmp) / 'model.db')
    reader = sqlite3.connect(db, isolation_level=None)
    writer = sqlite3.connect(db, isolation_level=None)
    reader.execute('PRAGMA journal_mode=WAL')
    reader.executescript('''CREATE TABLE cov_sites(map_id TEXT, ordinal INT, semantic_id TEXT, kind TEXT, symbol TEXT, file TEXT, line INT, column_no INT);
    INSERT INTO cov_sites VALUES ('map',0,'cleanup','cleanup','f','f.atto',1,1);
    CREATE TABLE flags(bound INT, covered INT, asserted INT);
    INSERT INTO flags VALUES (0,0,0);''')
    want = [(0,'cleanup','cleanup','f','f.atto',1,1)]
    def update(state):
        b,c,a,site = state
        writer.execute('BEGIN IMMEDIATE')
        writer.execute('UPDATE flags SET bound=?,covered=?,asserted=?',(b,c,a))
        writer.execute('UPDATE cov_sites SET column_no=?',(1 if site else 2,))
        writer.execute('COMMIT')
    states = list(itertools.product((0,1),repeat=4))
    for old,new in itertools.product(states,repeat=2):
        update(old)
        reader.execute('BEGIN')
        before = reader.execute('SELECT bound FROM flags').fetchone()[0]
        update(new)
        sites = reader.execute(sql,('map',)).fetchall() == want
        cov,asserted = reader.execute('SELECT covered,asserted FROM flags').fetchone()
        observed = bool(before and sites and cov and asserted)
        assert observed == all(old); checks+=1
        reader.execute('COMMIT')
        assert reader.execute('SELECT bound,covered,asserted FROM flags').fetchone() == new[:3]; checks+=1
        assert (reader.execute(sql,('map',)).fetchall()==want)==bool(new[3]); checks+=1
        split = bool(before and all(new[1:]))
        split_false_pass += split and not all(old) and not all(new)
        cases+=1
    reader.close(); writer.close()
assert split_false_pass > 0
print(dict(cases=cases,checks=checks,split_snapshot_false_pass=split_false_pass))
b=sql.encode();print('sql blob',hashlib.sha1(b'blob '+str(len(b)).encode()+b'\0'+b).hexdigest())

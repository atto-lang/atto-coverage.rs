"""Bounded WAL reference: candidate identity, delta and qualification share a snapshot."""
import itertools
import pathlib
import sqlite3
import tempfile

SQL = (pathlib.Path(__file__).resolve().parents[1] / 'src/candidate_site_rows.sql').read_text()
EXPECTED = (0,'cleanup','cleanup','main','main.atto',1,1)


def check(condition):
    if not condition:
        raise AssertionError('candidate snapshot invariant')


def main():
    worlds = checks = split_false = 0
    with tempfile.TemporaryDirectory() as tmp:
        path = str(pathlib.Path(tmp) / 'candidate.sqlite')
        reader = sqlite3.connect(path, isolation_level=None)
        writer = sqlite3.connect(path, isolation_level=None)
        reader.execute('PRAGMA journal_mode=WAL')
        reader.executescript('''CREATE TABLE cov_sites(map_id TEXT, ordinal INT, semantic_id TEXT, kind TEXT, symbol TEXT, file TEXT, line INT, column_no INT, covered INT);
        CREATE VIEW cov_index_sites_v1 AS SELECT * FROM cov_sites;
        INSERT INTO cov_sites VALUES ('candidate',0,'cleanup','cleanup','main','main.atto',1,1,0);
        INSERT INTO cov_sites VALUES ('foreign',0,'cleanup','cleanup','main','main.atto',1,1,1);
        CREATE TABLE gates(bound INT, semantic INT);
        INSERT INTO gates VALUES (0,0);''')
        def write(state):
            identity, hit, bound, semantic = state
            writer.execute('BEGIN IMMEDIATE')
            writer.execute('UPDATE cov_sites SET column_no=?,covered=? WHERE map_id=?', (1 if identity else 2,hit,'candidate'))
            writer.execute('UPDATE gates SET bound=?,semantic=?',(bound,semantic))
            writer.execute('COMMIT')
        states = list(itertools.product((0,1),repeat=4))
        for old,new in itertools.product(states,repeat=2):
            write(old)
            reader.execute('BEGIN')
            rows = reader.execute(SQL,('candidate',)).fetchall()
            check(len(rows)==1); checks+=1
            delta = rows[0][:7]==EXPECTED and rows[0][7]==1
            write(new)
            bound,semantic=reader.execute('SELECT bound,semantic FROM gates').fetchone()
            check(bool(delta and bound and semantic)==all(old)); checks+=1
            reader.execute('COMMIT')
            check(reader.execute('SELECT bound,semantic FROM gates').fetchone()==new[2:]); checks+=1
            check(reader.execute(SQL,('candidate',)).fetchall()[0][7]==new[1]); checks+=1
            split_false+=bool(delta and all(new[2:]) and not all(old) and not all(new))
            worlds+=1
        # Every individual canonical site field must participate in identity.
        write((1,1,1,1))
        for col,bad in zip(('ordinal','semantic_id','kind','symbol','file','line','column_no'),(1,'other','branch','other','other.atto',2,2)):
            reader.execute('SAVEPOINT mutant')
            reader.execute('UPDATE cov_sites SET '+col+'=? WHERE map_id=?',(bad,'candidate'))
            row=reader.execute(SQL,('candidate',)).fetchone()
            check(row[:7]!=EXPECTED);checks+=1
            reader.execute('ROLLBACK TO mutant');reader.execute('RELEASE mutant')
        reader.close();writer.close()
    check(split_false>0)
    print(dict(worlds=worlds,checks=checks,split_snapshot_false_passes=split_false))


if __name__=='__main__':
    main()

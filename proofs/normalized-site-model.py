"""Bounded SQLite normalized-site oracle; not native Rust or map hash verification."""
import itertools
import sqlite3
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1] / 'src'
SCHEMA = (ROOT / 'schema.sql').read_text()
QUERY = (ROOT / 'bound_semantic_sites.sql').read_text()
EXPECTED = (0, 'cleanup', 'cleanup', 'f', 'f.atto', 1, 1)
META = ('rs', 'wasm32', 'tree', 1)
BAD = (1, 'other', 'branch', 'g', 'g.atto', 2, 2)
BAD_META = ('java', 'native', 'other-tree', 2)


def need(condition):
    if not condition:
        raise AssertionError('normalized site oracle mismatch')


def setup(db):
    db.executescript('PRAGMA foreign_keys=ON;' + SCHEMA)


def populate(db, bits, mode='one'):
    db.execute('DELETE FROM cov_sites')
    db.execute('DELETE FROM cov_maps')
    meta = tuple(b if flag else a for a, b, flag in zip(META, BAD_META, bits[:4]))
    row = tuple(b if flag else a for a, b, flag in zip(EXPECTED, BAD, bits[4:]))
    db.execute('INSERT INTO cov_maps VALUES (?,?,?,?,?,?)', ('map', '{}', *meta))
    if mode != 'missing':
        db.execute('INSERT INTO cov_sites VALUES (?,?,?,?,?,?,?,?)', ('map', *row))
    if mode == 'extra':
        db.execute('INSERT INTO cov_sites VALUES (?,?,?,?,?,?,?,?)', ('map', 2, 'extra', 'function', 'g', 'g.atto', 2, 1))
    # Another map's identical site must never enter the candidate inventory.
    db.execute('INSERT INTO cov_maps VALUES (?,?,?,?,?,?)', ('other', '{}', *META))
    db.execute('INSERT INTO cov_sites VALUES (?,?,?,?,?,?,?,?)', ('other', *EXPECTED))


def observed(db):
    meta = db.execute('SELECT backend,target,source_tree,site_count FROM cov_maps WHERE map_id=?', ('map',)).fetchone()
    return meta == META and db.execute(QUERY, ('map',)).fetchall() == [EXPECTED]


def main():
    db = sqlite3.connect(':memory:')
    setup(db)
    worlds = accepted = 0
    for bits in itertools.product((False, True), repeat=11):
        for mode in ('one', 'missing', 'extra'):
            populate(db, bits, mode)
            want = not any(bits) and mode == 'one'
            need(observed(db) == want)
            worlds += 1
            accepted += int(want)
    # Each omitted field comparison would permit its unique mismatch.
    for field in range(11):
        bits = [False] * 11
        bits[field] = True
        populate(db, bits)
        need(not observed(db))
        actual = db.execute('SELECT backend,target,source_tree,site_count FROM cov_maps WHERE map_id=?', ('map',)).fetchone() + db.execute(QUERY, ('map',)).fetchone()
        expected = META + EXPECTED
        need(actual[:field] + actual[field+1:] == expected[:field] + expected[field+1:])
    db.close()
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / 'sites.db'
        writer = sqlite3.connect(path)
        writer.execute('PRAGMA journal_mode=WAL')
        setup(writer)
        populate(writer, [False] * 11)
        writer.commit()
        reader = sqlite3.connect(path)
        reader.execute('BEGIN')
        need(observed(reader))
        writer.execute("UPDATE cov_sites SET column_no=2 WHERE map_id='map'")
        writer.commit()
        need(observed(reader))
        reader.commit()
        need(not observed(reader))
        reader.close()
        writer.close()
    print(f'{worlds} worlds; {accepted} admitted; 11 omitted-field witnesses; 3 WAL checks; SQLite {sqlite3.sqlite_version}')


if __name__ == '__main__':
    main()

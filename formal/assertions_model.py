"""Bounded exact-schema oracle for assertion eligibility; not a Rust proof."""
import itertools
import pathlib
import sqlite3

schema = pathlib.Path(__file__).resolve().parents[1] / "src/schema.sql"
c = sqlite3.connect(":memory:")
c.execute("PRAGMA foreign_keys=ON")
c.executescript(schema.read_text())
c.execute("insert into cov_maps values ('m','{}','llvm','linux','tree',2)")
c.executemany("insert into cov_sites values ('m',?,?,'error','f','f.atto',1,1)",
              [(0,'s0'),(1,'s1')])
n = 0
for complete,passed,lost,saturated,asserted,other_failed,correct_test,correct_site,correct_contract in itertools.product((False,True),repeat=9):
    c.execute("delete from cov_assertions")
    c.execute("delete from cov_hits")
    c.execute("delete from cov_runs")
    c.execute("insert into cov_runs values ('r','m',?,?,?,?, 'fp')",
              ('expected' if correct_test else 'other',complete,passed,str(int(lost))))
    ordinal=0 if correct_site else 1
    c.execute("insert into cov_hits values ('r','m',?,?)",(ordinal,4294967295 if saturated else 1))
    c.execute("insert into cov_assertions values ('r','m',?,?,?)",
              (ordinal,'contract' if correct_contract else 'different',asserted))
    if other_failed:
        c.execute("insert into cov_assertions values ('r','m',?,'bad',0)",(ordinal,))
    actual=c.execute("select exists(select 1 from cov_index_assertions_v1 where map_id='m' and ordinal=0 and test_id='expected' and contract_id='contract')").fetchone()[0]
    expected=complete and passed and not lost and not saturated and asserted and not other_failed and correct_test and correct_site and correct_contract
    assert bool(actual)==expected,(complete,passed,lost,saturated,asserted,other_failed,correct_test,correct_site,correct_contract)
    n+=1
print(f"assertion eligibility exact-schema oracle: {n}/{n} states passed")
try:
    c.execute("insert into cov_assertions values ('r','m',999,'missing',1)")
except sqlite3.IntegrityError:
    print("Missing-hit foreign key rejected")
else:
    raise AssertionError("orphan assertion accepted")

"""Independent finite query-budget model and actual SQLite interruption controls."""
import sqlite3,itertools
c=sqlite3.connect(':memory:'); q='WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<1000000) SELECT SUM(x) FROM n'
count=0
for ticks,step in itertools.product([1,2,3,10,100],[1,10,100,1000]):
  remaining=ticks; calls=0
  def hook():
    global remaining,calls
    calls+=1;remaining-=1;return remaining<=0
  c.set_progress_handler(hook,step)
  try: c.execute(q).fetchone();raise AssertionError('not interrupted')
  except sqlite3.OperationalError as e: assert e.sqlite_errorcode==sqlite3.SQLITE_INTERRUPT
  finally: c.set_progress_handler(None,0)
  assert calls==ticks
  assert c.execute('select sum(x) from (select 1 x union all select 2)').fetchone()==(3,)
  assert not c.in_transaction
  count+=1
print('SQLite',sqlite3.sqlite_version, 'actual interruption and recovery:',count,'/',count)
n=0
for budget in range(1,9):
 for sequence in itertools.product([False,True],repeat=8):
  left=budget; stopped=False
  for k,expired in enumerate(sequence,1):
   left=max(0,left-1); actual=left==0 or expired
   spec=k>=budget or expired
   assert actual==spec
   if actual: stopped=True;break
  assert stopped
  n+=1
print('Finite budget model:',n,'/',n)

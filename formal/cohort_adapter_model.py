"""Bounded independent cohort oracle. Not an execution of the Rust implementation."""
from itertools import product, permutations
MAX=2**32-1
values=(0,1,MAX-1,MAX)
checked=0
for vector in product(values, repeat=6):
    rows=tuple((i+1,tuple(vector[2*i:2*i+2])) for i in range(3))
    expected=tuple(min(MAX,sum(row[1][j] for row in rows)) for j in range(2))
    for order in permutations(rows):
        result=[0,0]
        for _,hits in order:
            for j,h in enumerate(hits): result[j]=min(MAX,result[j]+h)
        if tuple(result)!=expected: raise RuntimeError((order,result,expected))
        checked+=1
admissions=0
for count in range(5):
    for ids in product(range(5), repeat=count):
        for flags in product((False,True),repeat=count):
            roster=(1,2,3)
            seen=set()
            admitted=count==len(roster)
            for actor,ok in zip(ids,flags):
                if actor not in roster or actor in seen or not ok: admitted=False
                seen.add(actor)
            oracle=sorted(ids)==list(roster) and all(flags)
            if admitted!=oracle: raise RuntimeError((ids,flags))
            admissions+=1
print(f'cohort: {checked} saturation/permutation cases; {admissions} admission cases PASS')

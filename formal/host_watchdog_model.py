"""Finite event-order oracle for host receipt admission, not Rust execution."""
import itertools
labels=('stdin','stdout','stderr','exit_ok','deadline','pipe_error','exit_error')
count=0
passes=0
for mask in range(1<<len(labels)):
    events=[x for i,x in enumerate(labels) if mask>>i&1]
    for seq in itertools.permutations(events):
        seen=set()
        terminal=None
        for e in seq:
            if terminal is not None:
                break
            if e in labels[4:]:
                terminal=False
                break
            seen.add(e)
            if len(seen)==4:
                terminal=True
        good=[seq.index(x) for x in labels[:4] if x in seq]
        bad=[seq.index(x) for x in labels[4:] if x in seq]
        expected=len(good)==4 and (not bad or max(good)<min(bad))
        assert (terminal is True)==expected,seq
        count+=1
        passes+=expected
assert (count,passes)==(13700,384)
print(f'{count} orderings; {passes} eligible; {count-passes} no release; all match oracle')

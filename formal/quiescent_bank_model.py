"""Bounded abstract RMW/release-acquire chain; not a Rust/C++ memory-model solver.

One packed state word orders every successful admission, retirement and seal.
Track the abstract publication carried by each state RMW and the final acquire.
Two probe hits per admitted writer, a deliberately small saturation bound.
"""
from collections import deque
from dataclasses import dataclass

N = 3
CAP = 4


@dataclass(frozen=True)
class State:
    sealed: bool = False
    writers: tuple = (0,) * N  # 0 pending, 1/2/3 admitted with 0/1/2 hits, 4 retired
    published: int = 0         # abstract set of hit events in state release chain
    exported: bool = False


def transitions(s, mutant=None):
    if s.exported:
        return
    for i, w in enumerate(s.writers):
        def replace(v, published=s.published):
            ws = list(s.writers)
            ws[i] = v
            return State(s.sealed, tuple(ws), published)
        if w == 0 and (not s.sealed or mutant == 'late_admit'):
            yield 'admit', replace(1)
        if w in (1, 2):
            yield 'hit', replace(w + 1)
        if w == 3:
            own = 3 << (2 * i)
            if mutant == 'no_release':
                yield 'retire', replace(4)
            elif mutant == 'no_chain':
                yield 'retire', replace(4, own)
            else:
                yield 'retire', replace(4, s.published | own)
    if not s.sealed:
        yield 'seal', State(True, s.writers, s.published)
    if s.sealed and (mutant == 'early_export' or all(w in (0, 4) for w in s.writers)):
        yield 'export', State(True, s.writers, 0 if mutant == 'no_acquire' else s.published, True)


def check(s, action, t):
    if action == 'admit' and s.sealed:
        return 'late admission'
    if t.exported:
        if any(w in (1, 2, 3) for w in t.writers):
            return 'active writer at export'
        expected = sum(3 << (2*i) for i, w in enumerate(t.writers) if w == 4)
        if t.published != expected:
            return 'publication chain lost hits'
    return None


def explore(mutant=None):
    start = State()
    seen = {start}
    q = deque([(start, ())])
    edges = 0
    exports = set()
    while q:
        s, trace = q.popleft()
        if s.exported:
            actual = s.published.bit_count()
            exports.add((min(CAP, actual), actual >= CAP))
        for action, t in transitions(s, mutant):
            edges += 1
            err = check(s, action, t)
            if err:
                return len(seen), edges, exports, (err, trace + (action,))
            if t not in seen:
                seen.add(t)
                q.append((t, trace + (action,)))
    return len(seen), edges, exports, None


if __name__ == '__main__':
    states, edges, exports, err = explore()
    assert err is None and exports == {(0, False), (2, False), (4, True)}, (err, exports)
    print(f'{states} states; {edges} transitions; all {len(exports)} expected saturated/unsaturated outcomes')
    for mutant, expected in [('late_admit', 'late admission'), ('early_export', 'active writer at export'),
                             ('no_release', 'publication chain lost hits'), ('no_chain', 'publication chain lost hits'),
                             ('no_acquire', 'publication chain lost hits')]:
        *_, err = explore(mutant)
        assert err and err[0] == expected, (mutant, err)
        print(f'{mutant}: {err[0]}: {err[1]}')

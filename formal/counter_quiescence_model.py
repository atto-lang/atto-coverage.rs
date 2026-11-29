"""Bounded SC reference model, not a proof of Rust atomics or compiler lowering."""
from collections import deque
from dataclasses import dataclass

# Writer: 0 pending, 1 admitted, 2 hit recorded, 3 retired.
# Bank: 0 open, 1 sealed, 2 exported. All transitions are abstract atomic steps.
@dataclass(frozen=True)
class State:
    phase: int = 0
    writers: tuple = (0, 0, 0)
    count: int = 0
    exported: int = -1


def steps(s, mutation=None):
    for i, w in enumerate(s.writers):
        def change(value, count=s.count):
            ws = list(s.writers)
            ws[i] = value
            return State(s.phase, tuple(ws), count, s.exported)
        if w == 0 and (s.phase == 0 or mutation == 'late_admit'):
            yield 'admit', change(1)
        if w == 1:
            yield 'hit', change(2, s.count + 1)
            if mutation == 'skip_hit':
                yield 'retire', change(3)
        if w == 2:
            yield 'retire', change(3)
    if s.phase == 0:
        yield 'seal', State(1, s.writers, s.count)
    if s.phase == 1 and (not any(w in (1, 2) for w in s.writers)
                         or mutation == 'early_export'):
        yield 'export', State(2, s.writers, s.count, s.count)


def violation(before, action, after):
    if action == 'admit' and before.phase != 0:
        return 'admission after seal'
    if after.count != sum(w in (2, 3) for w in after.writers):
        return 'missing or duplicate hit'
    if after.phase == 2:
        if any(w in (1, 2) for w in after.writers):
            return 'export before quiescence'
        if after.exported != after.count:
            return 'snapshot differs from final count'
    if before.phase == 2 and before != after:
        return 'exported bank mutated'
    return None


def explore(mutation=None):
    start = State()
    queue = deque([(start, ())])
    seen = {start}
    exports = set()
    edges = 0
    while queue:
        s, trace = queue.popleft()
        if s.phase == 2:
            exports.add(s.exported)
        for action, nxt in steps(s, mutation):
            edges += 1
            err = violation(s, action, nxt)
            if err:
                return len(seen), edges, exports, (err, trace + (action,))
            if nxt not in seen:
                seen.add(nxt)
                queue.append((nxt, trace + (action,)))
    return len(seen), edges, exports, None


if __name__ == '__main__':
    states, edges, exports, err = explore()
    if err is not None or exports != {0, 1, 2, 3}:
        raise AssertionError((err, exports))
    print(f'quiescence model: {states} states, {edges} transitions; all four final counts reachable')
    for mutant, expected in [('late_admit', 'admission after seal'),
                             ('skip_hit', 'missing or duplicate hit'),
                             ('early_export', 'export before quiescence')]:
        *_, err = explore(mutant)
        if err is None or err[0] != expected:
            raise AssertionError((mutant, expected, err))
        print(f'{mutant}: detected: {err[0]}: {err[1]}')

"""Finite host-only reference for per-invocation coverage attribution.

Two concurrent receives share an actor incarnation. Each has one required
site, assertion and terminal disposition. This is a proposed evidence
predicate, not a runtime ABI, scheduler implementation or authenticity proof.
"""
from collections import Counter
from itertools import product

# map, session, actor, generation, invocation, site, contract, outcome, asserted
EXPECTED = (
    ('map', 'session', 'actor', 1, 'recv0', 'return', 'released', 'normal', True),
    ('map', 'session', 'actor', 1, 'recv1', 'cleanup', 'cancelled-clean', 'cancel', True),
)
FIELDS = ('map', 'session', 'actor', 'generation', 'invocation', 'site',
          'contract', 'outcome', 'asserted')


def need(ok, why):
    if not ok:
        raise AssertionError(why)


def qualify(rows):
    expected = {row[:5]: row[5:] for row in EXPECTED}
    seen = set()
    for row in rows:
        key = row[:5]
        if key not in expected or key in seen or row[5:] != expected[key]:
            return False
        seen.add(key)
    return seen == expected.keys()


def oracle(rows):
    return Counter(rows) == Counter(EXPECTED)


def variants(index):
    row = EXPECTED[index]
    other = EXPECTED[1-index]
    alternate = ('other-map', 'other-session', 'other-actor', 2,
                 other[4], other[5], other[6], other[7], False)
    for flags in product((False, True), repeat=len(FIELDS)):
        yield tuple(b if flag else a for a, b, flag in zip(row, alternate, flags))


def main():
    worlds = admitted = 0
    for a, b in product(variants(0), variants(1)):
        rows = (a, b)
        want = oracle(rows)
        need(qualify(rows) == want, 'attribution disagreement')
        need(qualify(rows[::-1]) == want, 'order dependence')
        worlds += 1
        admitted += int(want)
    need((worlds, admitted) == (262144, 2), 'incomplete enumeration')
    for rows in ((), EXPECTED[:1], EXPECTED[1:], (EXPECTED[0],)*2,
                 (EXPECTED[1],)*2, EXPECTED+(EXPECTED[0],)):
        need(not qualify(rows), 'missing, duplicate or extra receipt admitted')

    # Every field is indispensable: omitting it admits a concrete mismatch.
    for i, field in enumerate(FIELDS):
        wrong = list(EXPECTED[0])
        wrong[i] = ('other-map', 'other-session', 'other-actor', 2,
                    EXPECTED[1][4], EXPECTED[1][5], EXPECTED[1][6],
                    EXPECTED[1][7], False)[i]
        rows = (tuple(wrong), EXPECTED[1])
        need(not qualify(rows), 'mismatch admitted: '+field)
        project = lambda row: row[:i] + row[i+1:]
        need(Counter(map(project, rows)) == Counter(map(project, EXPECTED)),
             'missing omitted-field witness: '+field)

    # Actor-wide site/contract totals cannot distinguish a swapped attribution.
    swapped = (EXPECTED[0][:5]+EXPECTED[1][5:7]+EXPECTED[0][7:],
               EXPECTED[1][:5]+EXPECTED[0][5:7]+EXPECTED[1][7:])
    aggregate = lambda rows: Counter(row[5:7] for row in rows if row[8])
    need(aggregate(swapped) == aggregate(EXPECTED), 'aggregate witness mismatch')
    need(not qualify(swapped), 'cross-invocation substitution admitted')
    print(f'INVOCATION_ATTRIBUTION worlds={worlds} admitted={admitted} '
          f'order_checks={worlds} missing_duplicate_extra=6 '
          f'omitted_fields={len(FIELDS)} aggregate_alias=1')


if __name__ == '__main__':
    main()

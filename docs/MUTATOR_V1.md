# AttoMutator: mutation testing design note (draft proposal)

Status: **design note; no AttoMutator component exists yet.** The single
reference today is `docs/architecture.md` line 35 listing "mutation tests"
among the verification surfaces. This note gives the component its scope, its
boundary against AttoCoverage, and the smallest first contract.

## Why mutation, and why here

AttoCoverage answers *which declared sites ran*. Mutation testing answers a
harder question: *would this test suite notice if the implementation were
wrong?* Both join to the same semantic-ID and exact-build evidence, which is
why the mutator belongs beside the coverage runner rather than in a generic CI
plugin.

## Relationship to AttoCoverage

- AttoCoverage instruments **declared probe sites** and reports execution
  against exact-build maps. Its discipline: a zero-hit error site is uncovered,
  never proven unreachable.
- AttoMutator would inject **semantic mutations** at the same declared sites,
  re-run the test-attributed suite, and classify each mutant: killed,
  survived, or equivalent (unknown, reported as such — never silently killed).
- The mutator reuses the coverage runner's artifact/build identity plumbing;
  a mutant is a build variant, so every mutant result carries its own exact
  artifact hash. Two runs of the same mutant on different artifacts are
  different evidence.

## Mutation classes (first cut)

| Class | Mutation | Joins to |
| --- | --- | --- |
| Guard | flip a branch condition | coverage probe sites at the branch |
| Error path | reroute a raise to an alternate handler identity | error-path coverage (AttoIndex unhappy-path facts, once they exist) |
| Resource | drop or duplicate a cleanup obligation | coverage runtime tables (`cov_` prefix) |
| Literal | change a literal value | coverage sites; expected to be the weakest class |

Each class must be killable *by a named test*; a surviving mutant lists the
tests that ran and did not kill it, using the same test-attributed receipts the
coverage runner already imports.

## Error-path emphasis

The roadmap weights error-path coverage heavily. Mutating error paths — which
handler admits which identity, whether cleanup still runs on the unhappy path —
is the highest-value first target, because those sites are the ones coverage
alone reports weakest (zero-hit sites).

## Evidence and next steps

No mutants executed yet. First step: one guard-flip mutator class over one
fixture with the existing coverage runner, reporting killed/survived per exact
build, with equivalence marked `unknown` until a semantic-equivalence oracle
exists. No mutation-score headline number until every class reports its
unknown-equivalent count.
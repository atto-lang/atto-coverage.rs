# Quiescent counter bank v1 (candidate runtime protocol)

The additive no_std QuiescentBank API retains fixed-size counters and adds one
packed u32 state word. The high bit seals admission; remaining bits track live
writer leases. Admission, seal and retirement linearize on successful state RMWs.
Every successful RMW is AcqRel. Each retirement publishes its preceding hits
into the state modification order; the acquire portion of subsequent state RMWs
carries this history forward. A snapshot first acquires sealed+zero, which is
terminal because admission cannot reopen. Only then does it read counters.
A stale nonterminal read may return Pending, but no nonterminal snapshot writes
the output. MAX is a loss sentinel, not exact coverage. Leaked leases prevent
export; abort/kill or missing domain retirement must not qualify a run.

The existing Bank API remains available for externally established quiescence.
This is not a scheduler integration: the scheduler must own bank lifetime and
ensure all domains are admitted and retired. AOT probes use the lease's const
index method. Admission, retirement and counter updates allocate no heap, but
CAS retries are not wait-free or a hard-real-time WCET proof. Export is O(N).
No per-hit I/O or GC/JIT dependency is added.

The C++17 reference performs deterministic lifecycle checks and 100 races with
four writers, sampling before join. It is a host reference, not production
LLVM runtime instrumentation. The bounded abstract publication model explores
258 states, 658 transitions and detects five deliberate defects. Its publication
set models the assumed acquire/release chain; it does not independently model
all behaviors of the C++/Rust memory models. A model checker such as Loom or
GenMC and real compiler/scheduler integration remain required. No full G8 claim.

The additional finite packed-state refinement checks reduced 1/2/3-bit admission
counts, three/four single-use writers, zero/one/two hits before retirement,
and one saturating counter. It explores 9,858 states and 49,240 transitions,
including full-count refusal and pending output preservation, and detects
seven deliberate mutations. This is an abstract atomic transition check,
not an exhaustive 32-bit implementation or memory-ordering proof. Rust tests
also cover leaked leases, zero-site banks and repeated snapshots.

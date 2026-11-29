# Compiler-native coverage instrumentation contract (v1 draft)

This is a producer contract and host-side validator, not a compiler implementation.

## Build pipeline

1. Resolve and type-check the guest program, including ownership and lifetime
   checks. Enumerate each required semantic edge from the typed control-flow
   graph before optimizing. Do not enumerate only source lines.
2. Emit the Inventory JSON. Include the exact source tree, compiler and
   configuration digests, backend and target. Semantic IDs identify logical
   outcomes, not mutable line numbers or visitation order.
3. Use the canonical probe plan (lexicographically sorted semantic IDs,
   dense zero-based ordinals). Reserve bounded counter storage. Insert probes
   at the actual semantic edges; do not alter control flow or ownership.
4. After optimization and code generation, derive the lowered map from the
   actual retained probes, with the final executable's SHA-256. Do not simply
   copy the inventory and call it the lowered map.
5. Verify the lowered map against the independently retained inventory.
   Reject omissions, unexpected sites, reordering, changed metadata or
   mismatched pre-build identities. v1 has no unreachable exemptions:
   a proven-unreachable obligation requires a future proof-aware contract.
6. Run each expected test in a fresh evidence session, export counters only
   after quiescence, and import the map and receipts. Apply the qualification
   policy. Bind inventory, artifact, compiler, map and policy digests to
   trusted CI provenance. The collector does not authenticate these inputs.

## Semantic edges and using

For a scoped resource, generate distinct sites for successful acquisition,
failed acquisition, normal exit cleanup, error exit cleanup, and cancellation
cleanup where applicable. Only create a cleanup obligation after a resource has
been successfully acquired. Instrument the existing compiler-generated cleanup
edges; do not introduce a second destructor, change exception precedence, or
try to intercept actor panic. A hit means the edge executed, not that cleanup
succeeded; separately assert the resource state and exactly-once destruction.

For Result propagation, instrument the Ok and Err outcomes before forwarding
the original value or error. Preserve the original evaluation order,
ownership transfers, and error identity. Instrument partial initialization
cleanup, failed transfer, cancellation and supervisor notifications where
the language requires them. No new source-level using form is required.

A scope can have multiple distinct exits at the same source location.
Use distinct semantic IDs. The reference Rust test simulates successful and
failed save operations; it is not an actual Atto backend fixture.

## Disabled coverage and AOT

The compiler's no-coverage path must emit no coverage probes, counters, runtime
linkage or initialization. Enabled probes must be non-throwing, non-suspending
and allocation-free. No tracing dependency, runtime compilation, GC or
per-hit I/O. Counter banks must be bounded and their memory budget explicit.
Targets without suitable atomics need a separately qualified lowering.

## Qualification boundary

The structural validator checks exact map/inventory agreement. It cannot prove
the completeness of the original enumeration, the authenticity of the artifact
digest, the presence of probes in machine code, or the correctness of an
executed cleanup. Require independent CFG audits, artifact inspection,
instrumented vs ordinary execution, fault schedules, meaningful assertions,
and target-specific conformance. Do not label a matching map G8-certified.

Next: implement a real typed IR adapter in atto-source.llvm, emit the inventory
and independently derived map, run a successful and failing guest, and compare
instrumented and non-instrumented behavior. Then port the adapter to other
backends using shared fixtures.

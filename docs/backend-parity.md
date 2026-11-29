# Backend coverage qualification contract (draft)

All Tier 1 backends emit the same semantic obligation vocabulary before
optimization. Compile-time lowering is normative; live JIT instrumentation
may optionally supply diagnostic observations but cannot replace AOT evidence.

Each compiler must produce: source/semantic map, build and compiler identity,
static manifest binding, bounded counter layout, and exact test inventory
receipts. Disabled coverage emits no probes, counters, runtime linkage or
guest-visible side effects. Enabled probes may not allocate, suspend, throw,
change ownership, introduce GC/JIT dependencies, or depend on tracing.

Conformance matrix: Rust/native and Rust/Wasm, JVM/Graal native image,
LLVM/native, Forge/native, Cranelift/native, .NET NativeAOT, JS/host and
browser/Wasm where supported. Test identical positive and negative guests:
branch true/false; result Ok/Err; option Some/None; allocator exhaustion;
partial initialization cleanup; cancellation; deferred cleanup; actor
mailbox saturation and failed ownership transfer. Report unsupported
obligations as unsupported; do not merge coverage across backend targets.

For each lane independently: compare ordinary and instrumented outputs and
exit codes, exact test receipt inventory, declared site coverage, no lost
events, and no hidden fallback. Check ordinary artifact link/IR for omitted
probes. Review platform-specific counter lowering and export quiescence.
The finite oracle is an independent simplified model, not a proof of the
Rust implementation, atomic memory ordering, compiler transformation or
semantic map completeness. No backend is certified by this document.

The reference Rust runtime now offers Bank<N>, static probe ordinals and a
caller-owned export array. Saturation produces the existing loss sentinel.
This is a compile-time storage API, not evidence that any compiler emits it.
The exact-schema assertion oracle enumerates 512 combinations of receipt,
hit and contract identity/eligibility plus the missing-hit FK control.

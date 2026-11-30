; Bounded host receipt representation: i32 bit patterns and i64 globals.
; Models counter conversion and abstract independent admission predicates.
; Not a proof of Wasm lowering, runner code, or compiler provenance.
(set-logic QF_BV)
(declare-const word (_ BitVec 32))
(declare-const legacy (_ BitVec 64))
(declare-const scalar_requested Bool)
(declare-const scalar_valid Bool)
(declare-const counter_valid Bool)
(define-fun getter_unsigned () (_ BitVec 64) ((_ zero_extend 32) word))
(define-fun getter_signed () (_ BitVec 64) ((_ sign_extend 32) word))
(define-fun legacy_valid () Bool (bvule legacy #x00000000ffffffff))
(define-fun admit () Bool (and counter_valid (or (not scalar_requested) scalar_valid)))
; Exact unsigned conversion retains all 32 bits and never exceeds u32 max.
(push) (assert (distinct ((_ extract 31 0) getter_unsigned) word)) (check-sat) (pop)
(push) (assert (bvugt getter_unsigned #x00000000ffffffff)) (check-sat) (pop)
; Valid legacy counter values match the getter representation iff low words match.
(push) (assert legacy_valid) (assert (xor (= legacy getter_unsigned) (= ((_ extract 31 0) legacy) word))) (check-sat) (pop)
; Saturation has one exact representation in either profile.
(push) (assert (xor (= getter_unsigned #x00000000ffffffff) (= word #xffffffff))) (check-sat) (pop)
; Neither requested scalar validation nor counter validation may be omitted.
(push) (assert admit) (assert scalar_requested) (assert (not scalar_valid)) (check-sat) (pop)
(push) (assert admit) (assert (not counter_valid)) (check-sat) (pop)
; Counterexamples to sign extension and each removed gate.
(push) (assert (distinct getter_signed getter_unsigned)) (check-sat) (pop)
(push) (assert counter_valid) (assert scalar_requested) (assert (not scalar_valid)) (check-sat) (pop)
(push) (assert scalar_requested) (assert scalar_valid) (assert (not counter_valid)) (check-sat) (pop)
; Valid combined admission remains possible.
(push) (assert admit) (assert scalar_requested) (check-sat) (pop)

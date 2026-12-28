; Two canonical sites, up to three ordered normalized rows.
; Field identity is abstract, not a cryptographic or Rust implementation proof.
(set-logic QF_BV)
(declare-const count (_ BitVec 2))
(declare-const ord0 (_ BitVec 3))
(declare-const ord1 (_ BitVec 3))
(declare-const ord2 (_ BitVec 3))
(declare-const row0 (_ BitVec 4))
(declare-const row1 (_ BitVec 4))
(declare-const row2 (_ BitVec 4))
(declare-const want0 (_ BitVec 4))
(declare-const want1 (_ BitVec 4))
(assert (distinct want0 want1))
(assert (=> (bvuge count #b10) (bvult ord0 ord1)))
(assert (=> (= count #b11) (bvult ord1 ord2)))
(define-fun prefix_ok () Bool
  (and (=> (bvuge count #b01) (and (= ord0 #b000) (= row0 want0)))
       (=> (bvuge count #b10) (and (= ord1 #b001) (= row1 want1)))))
(define-fun admit () Bool (and (= count #b10) prefix_ok))
(push) (assert admit) (assert (bvult count #b10)) (check-sat) (pop)
(push) (assert admit) (assert (bvugt count #b10)) (check-sat) (pop)
(push) (assert admit) (assert (or (distinct row0 want0) (distinct row1 want1))) (check-sat) (pop)
(push) (assert admit) (assert (or (distinct ord0 #b000) (distinct ord1 #b001))) (check-sat) (pop)
; Mutants dropping the count check permit missing and extra rows.
(push) (assert prefix_ok) (assert (= count #b01)) (check-sat) (pop)
(push) (assert prefix_ok) (assert (= count #b11)) (check-sat) (pop)
; A cardinality-only check admits wrong site identities.
(push) (assert (= count #b10)) (assert (distinct row1 want1)) (check-sat) (pop)
; Exact inventory remains admissible.
(push) (assert admit) (check-sat) (pop)

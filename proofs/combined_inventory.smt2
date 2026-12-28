; Bounded combined policy: three entries per inventory, four abstract test IDs.
; Models set equality and uniqueness, not Rust refinement or receipt authenticity.
(set-logic QF_BV)
(declare-const b0 (_ BitVec 2))
(declare-const b1 (_ BitVec 2))
(declare-const b2 (_ BitVec 2))
(declare-const s0 (_ BitVec 2))
(declare-const s1 (_ BitVec 2))
(declare-const s2 (_ BitVec 2))
(define-fun bhas ((x (_ BitVec 2))) Bool (or (= x b0) (= x b1) (= x b2)))
(define-fun shas ((x (_ BitVec 2))) Bool (or (= x s0) (= x s1) (= x s2)))
(define-fun equal_sets () Bool (and (bhas s0) (bhas s1) (bhas s2) (shas b0) (shas b1) (shas b2)))
(define-fun unique () Bool (and (distinct b0 b1 b2) (distinct s0 s1 s2)))
(define-fun admit () Bool (and equal_sets unique))
(declare-const x (_ BitVec 2))
(define-fun once ((a (_ BitVec 2)) (b (_ BitVec 2)) (c (_ BitVec 2))) Bool
  (or (and (= x a) (distinct x b) (distinct x c))
      (and (distinct x a) (= x b) (distinct x c))
      (and (distinct x a) (distinct x b) (= x c))))
; Every expected ID in either inventory occurs exactly once in both.
(push) (assert admit) (assert (bhas x)) (assert (not (once s0 s1 s2))) (check-sat) (pop)
(push) (assert admit) (assert (shas x)) (assert (not (once b0 b1 b2))) (check-sat) (pop)
(push) (assert admit) (assert (xor (bhas x) (shas x))) (check-sat) (pop)
; Removing uniqueness allows duplicates even if the two sets are equal.
(push) (assert equal_sets) (assert (not unique)) (check-sat) (pop)
; Removing equality allows different expected inventories despite unique IDs.
(push) (assert unique) (assert (not equal_sets)) (check-sat) (pop)
; Reordered complete inventory must be admissible.
(push) (assert admit) (assert (= b0 s2)) (assert (= b1 s0)) (assert (= b2 s1)) (check-sat) (pop)

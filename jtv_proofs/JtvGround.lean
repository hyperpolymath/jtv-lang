-- SPDX-License-Identifier: MPL-2.0
-- Copyright (c) 2026 Jonathan D.A. Jewell (hyperpolymath)
/-
  JtV — a small arithmetic and state base proved with no axioms (Lean 4).

  Lean 4.12 proves most of its own integer, natural-number and list lemmas
  through `simp`, and `simp` closes goals with `propext`. So `Int.add_assoc`,
  `Int.add_sub_cancel`, `List.mem_append` and even `Nat.succ_ne_zero` report
  `propext` under `#print axioms`, and every proof that cites them inherits it.
  `omega` and `funext` add `Quot.sound`.

  The theorems of this project need little arithmetic: the laws of integer
  addition (commutative, associative, zero, inverse, cancellation, negation
  of a sum), how `State.update` reads back, and two facts about list
  membership. This file proves exactly that by case analysis and induction,
  using only `rw`, `show`, `cases`, `induction`, `calc` and `exact`, so that
  the theorems built on it report no axioms at all.
  A script in CI checks that of every theorem in the project (`audit/`).

  Nothing here is a claim of the proof ledger. It is groundwork.
-/
import JtvCore
namespace Jtv.Ground

open Int (subNatNat)

theorem subNatNat_zero (p : Nat) : subNatNat p 0 = Int.ofNat p := by
  unfold Int.subNatNat
  rw [Nat.zero_sub, Nat.sub_zero]

theorem subNatNat_succ_succ (a b : Nat) :
    subNatNat (Nat.succ a) (Nat.succ b) = subNatNat a b := by
  unfold Int.subNatNat
  rw [Nat.succ_sub_succ, Nat.succ_sub_succ]

/-- `(m + n) - n = m` as integers. -/
theorem subNatNat_add_self (m n : Nat) : subNatNat (m + n) n = Int.ofNat m := by
  induction n with
  | zero => exact subNatNat_zero m
  | succ n ih =>
    show subNatNat (Nat.succ (m + n)) (Nat.succ n) = Int.ofNat m
    rw [subNatNat_succ_succ]; exact ih

/-- `k - (k + j + 1) = -(j + 1)` as integers. -/
theorem subNatNat_self_add_succ (k j : Nat) :
    subNatNat k (Nat.succ (k + j)) = Int.negSucc j := by
  induction k with
  | zero => rw [Nat.zero_add]; rfl
  | succ k ih =>
    rw [Nat.succ_add, subNatNat_succ_succ]; exact ih

theorem subNatNat_add_negSucc (n m j : Nat) :
    subNatNat n m + Int.negSucc (n + j) = Int.negSucc (m + j) := by
  induction n generalizing m j with
  | zero =>
    cases m with
    | zero => rw [Nat.zero_add]; rfl
    | succ m => rw [Nat.zero_add, Nat.succ_add]; rfl
  | succ n ih =>
    cases m with
    | zero =>
      rw [subNatNat_zero, Nat.zero_add]
      show subNatNat (Nat.succ n) (Nat.succ (Nat.succ n + j)) = Int.negSucc j
      exact subNatNat_self_add_succ (Nat.succ n) j
    | succ m =>
      rw [subNatNat_succ_succ, Nat.succ_add, Nat.succ_add, ← Nat.add_succ, ← Nat.add_succ]
      exact ih m (Nat.succ j)

theorem subNatNat_add_ofNat (m k j : Nat) :
    subNatNat m k + Int.ofNat (k + j) = Int.ofNat (m + j) := by
  induction k generalizing m j with
  | zero => rw [subNatNat_zero, Nat.zero_add]; rfl
  | succ k ih =>
    cases m with
    | zero =>
      rw [Nat.zero_add]
      show subNatNat (Nat.succ k + j) (Nat.succ k) = Int.ofNat j
      rw [Nat.add_comm]; exact subNatNat_add_self j (Nat.succ k)
    | succ m =>
      rw [subNatNat_succ_succ, Nat.succ_add, Nat.succ_add, ← Nat.add_succ, ← Nat.add_succ]
      exact ih m (Nat.succ j)

/-- `a + b + -b = a`, with no axioms. Lean 4.12 proves `Int.add_assoc` and
    `Int.add_right_neg` through `simp`, which brings in `propext`. -/
theorem add_neg_cancel (a b : Int) : a + b + -b = a := by
  cases b with
  | ofNat n =>
    cases n with
    | zero => show a + 0 + 0 = a; rw [Int.add_zero, Int.add_zero]
    | succ n =>
      cases a with
      | ofNat m =>
        show subNatNat (m + Nat.succ n) (Nat.succ n) = Int.ofNat m
        exact subNatNat_add_self m (Nat.succ n)
      | negSucc m =>
        show subNatNat (Nat.succ n) (Nat.succ m) + Int.negSucc n = Int.negSucc m
        rw [subNatNat_succ_succ]
        exact subNatNat_add_negSucc n m 0
  | negSucc n =>
    cases a with
    | ofNat m =>
      show subNatNat m (Nat.succ n) + Int.ofNat (Nat.succ n) = Int.ofNat m
      exact subNatNat_add_ofNat m (Nat.succ n) 0
    | negSucc m =>
      show subNatNat (Nat.succ n) (Nat.succ (Nat.succ (m + n))) = Int.negSucc m
      rw [subNatNat_succ_succ, Nat.add_comm m n]
      exact subNatNat_self_add_succ n m

theorem add_sub_cancel (a b : Int) : a + b - b = a := by
  rw [Int.sub_eq_add_neg]; exact add_neg_cancel a b

theorem sub_add_cancel (a b : Int) : a - b + b = a := by
  rw [Int.sub_eq_add_neg]
  have h := add_neg_cancel a (-b)
  rw [Int.neg_neg] at h
  exact h

-- The ring laws of integer addition, by cases on the two constructors of
-- `Int`. Core's `Int.add_comm`, `Int.add_assoc`, `Int.zero_add` and
-- `Int.add_right_neg` are proved through `simp` and rest on `propext`.

theorem add_comm (a b : Int) : a + b = b + a := by
  cases a with
  | ofNat m =>
    cases b with
    | ofNat n => show Int.ofNat (m + n) = Int.ofNat (n + m); rw [Nat.add_comm]
    | negSucc n => rfl
  | negSucc m =>
    cases b with
    | ofNat n => rfl
    | negSucc n =>
      show Int.negSucc (Nat.succ (m + n)) = Int.negSucc (Nat.succ (n + m))
      rw [Nat.add_comm]

theorem zero_add (a : Int) : 0 + a = a := by
  cases a with
  | ofNat n => show Int.ofNat (0 + n) = Int.ofNat n; rw [Nat.zero_add]
  | negSucc n => rfl

theorem subNatNat_self (n : Nat) : subNatNat n n = 0 := by
  induction n with
  | zero => rfl
  | succ n ih => rw [subNatNat_succ_succ]; exact ih

theorem add_right_neg (a : Int) : a + -a = 0 := by
  cases a with
  | ofNat n =>
    cases n with
    | zero => rfl
    | succ n => exact subNatNat_self (Nat.succ n)
  | negSucc n => exact subNatNat_self (Nat.succ n)

theorem add_left_neg (a : Int) : -a + a = 0 := by
  rw [add_comm]; exact add_right_neg a

/-- `(m + n) - k = m + (n - k)` as integers. -/
theorem subNatNat_add (m n k : Nat) :
    subNatNat (m + n) k = Int.ofNat m + subNatNat n k := by
  induction k generalizing n with
  | zero => rw [subNatNat_zero, subNatNat_zero]; rfl
  | succ k ih =>
    cases n with
    | zero => rfl
    | succ n =>
      show subNatNat (Nat.succ (m + n)) (Nat.succ k) = Int.ofNat m + subNatNat (Nat.succ n) (Nat.succ k)
      rw [subNatNat_succ_succ, subNatNat_succ_succ]; exact ih n

/-- `(m - n) - (k + 1) = m - (n + (k + 1))` as integers. -/
theorem subNatNat_add_negSucc_right (m n k : Nat) :
    subNatNat m n + Int.negSucc k = subNatNat m (n + Nat.succ k) := by
  induction m generalizing n with
  | zero =>
    cases n with
    | zero => rw [Nat.zero_add]; rfl
    | succ n => rw [Nat.succ_add]; rfl
  | succ m ih =>
    cases n with
    | zero => rw [subNatNat_zero, Nat.zero_add]; rfl
    | succ n => rw [subNatNat_succ_succ, Nat.succ_add, subNatNat_succ_succ]; exact ih n

private theorem add_assoc_nat (m n : Nat) (c : Int) :
    Int.ofNat m + Int.ofNat n + c = Int.ofNat m + (Int.ofNat n + c) := by
  cases c with
  | ofNat k => show Int.ofNat (m + n + k) = Int.ofNat (m + (n + k)); rw [Nat.add_assoc]
  | negSucc k => exact subNatNat_add m n (Nat.succ k)

private theorem add_assoc_neg (m n : Nat) (c : Int) :
    Int.negSucc m + Int.negSucc n + c = Int.negSucc m + (Int.negSucc n + c) := by
  cases c with
  | ofNat k =>
    show subNatNat k (Nat.succ (Nat.succ (m + n))) = Int.negSucc m + subNatNat k (Nat.succ n)
    rw [add_comm (Int.negSucc m), subNatNat_add_negSucc_right, Nat.succ_add]
    show _ = subNatNat k (Nat.succ (Nat.succ (n + m)))
    rw [Nat.add_comm n m]
  | negSucc k =>
    show Int.negSucc (Nat.succ (Nat.succ (m + n) + k)) = Int.negSucc (Nat.succ (m + Nat.succ (n + k)))
    rw [Nat.succ_add, Nat.add_assoc]; rfl

/-- The two outer summands share a constructor: move the middle one out. -/
private theorem add_assoc_outer {a c : Int}
    (h : ∀ b : Int, a + c + b = a + (c + b)) (hc : ∀ b : Int, c + a + b = c + (a + b))
    (b : Int) : a + b + c = a + (b + c) :=
  calc a + b + c = c + (a + b) := add_comm _ _
    _ = c + a + b := (hc b).symm
    _ = a + c + b := by rw [add_comm c a]
    _ = a + (c + b) := h b
    _ = a + (b + c) := by rw [add_comm c b]

/-- The last two summands share a constructor. -/
private theorem add_assoc_tail {b c : Int}
    (h : ∀ a : Int, c + b + a = c + (b + a)) (a : Int) : a + b + c = a + (b + c) :=
  calc a + b + c = c + (a + b) := add_comm _ _
    _ = c + (b + a) := by rw [add_comm a b]
    _ = c + b + a := (h a).symm
    _ = a + (c + b) := add_comm _ _
    _ = a + (b + c) := by rw [add_comm c b]

theorem add_assoc (a b c : Int) : a + b + c = a + (b + c) := by
  cases a with
  | ofNat m =>
    cases b with
    | ofNat n => exact add_assoc_nat m n c
    | negSucc n =>
      cases c with
      | ofNat k => exact add_assoc_outer (add_assoc_nat m k) (add_assoc_nat k m) _
      | negSucc k => exact add_assoc_tail (add_assoc_neg k n) _
  | negSucc m =>
    cases b with
    | negSucc n => exact add_assoc_neg m n c
    | ofNat n =>
      cases c with
      | ofNat k => exact add_assoc_tail (add_assoc_nat k n) _
      | negSucc k => exact add_assoc_outer (add_assoc_neg m k) (add_assoc_neg k m) _

theorem add_right_cancel {a b c : Int} (h : a + c = b + c) : a = b :=
  calc a = a + c + -c := (add_neg_cancel a c).symm
    _ = b + c + -c := by rw [h]
    _ = b := add_neg_cancel b c

theorem add_left_cancel {a b c : Int} (h : a + b = a + c) : b = c := by
  rw [add_comm a b, add_comm a c] at h
  exact add_right_cancel h

/-- `-(a + b) = -a + -b`: both sides cancel `a + b`. -/
theorem neg_add (a b : Int) : -(a + b) = -a + -b := by
  have h : -a + -b + (a + b) = 0 :=
    calc -a + -b + (a + b) = -a + (-b + (a + b)) := add_assoc _ _ _
      _ = -a + (-b + (b + a)) := by rw [add_comm a b]
      _ = -a + (-b + b + a) := by rw [add_assoc (-b) b a]
      _ = -a + (0 + a) := by rw [add_left_neg b]
      _ = -a + a := by rw [zero_add]
      _ = 0 := add_left_neg a
  exact add_right_cancel ((add_left_neg (a + b)).trans h.symm)

theorem update_same (σ : State) (x : String) (v : Int) : (σ[x ↦ v]) x = v := by
  show (if x == x then v else σ x) = v
  rw [if_pos (beq_self_eq_true x)]

theorem update_other (σ : State) (x y : String) (v : Int) (h : y ≠ x) :
    (σ[x ↦ v]) y = σ y := by
  show (if y == x then v else σ y) = σ y
  have hb : (y == x) = false := by
    cases hyx : (y == x) with
    | false => rfl
    | true => exact absurd (eq_of_beq hyx) h
  rw [hb]; rfl

theorem mem_append_right {α : Type} (a : α) (l₁ l₂ : List α) (h : a ∈ l₂) : a ∈ l₁ ++ l₂ := by
  induction l₁ with
  | nil => exact h
  | cons b l ih => exact List.Mem.tail b ih

/-- Membership in an append, split. Core's `List.mem_append` is an `iff`
    proved through `simp`, so it rests on `propext`; this direction is proved
    by recursion on the list. -/
theorem mem_append_elim {α : Type} (a : α) :
    ∀ (l₁ l₂ : List α), a ∈ l₁ ++ l₂ → a ∈ l₁ ∨ a ∈ l₂
  | [], _, h => Or.inr h
  | b :: l₁, l₂, h => by
    have h' : a ∈ b :: (l₁ ++ l₂) := h
    cases h' with
    | head => exact Or.inl (List.Mem.head _)
    | tail _ ht =>
      cases mem_append_elim a l₁ l₂ ht with
      | inl h₁ => exact Or.inl (List.Mem.tail _ h₁)
      | inr h₂ => exact Or.inr h₂

/-- The only member of a one-element list is that element. -/
theorem eq_of_mem_singleton {α : Type} {a b : α} (h : a ∈ [b]) : a = b := by
  cases h with
  | head => rfl
  | tail _ ht => cases ht

end Jtv.Ground

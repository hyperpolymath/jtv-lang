-- SPDX-License-Identifier: MPL-2.0
-- Copyright (c) 2026 Jonathan D.A. Jewell (hyperpolymath)
/-
  JtV — a small arithmetic and state base proved with no axioms (Lean 4).

  Lean 4.12 proves most of its own integer, natural-number and list lemmas
  through `simp`, and `simp` closes goals with `propext`. So `Int.add_assoc`,
  `Int.add_sub_cancel`, `List.mem_append` and even `Nat.succ_ne_zero` report
  `propext` under `#print axioms`, and every proof that cites them inherits it.
  `omega` and `funext` add `Quot.sound`.

  The theorems of this project need very little arithmetic: that adding and
  then subtracting the same integer is the identity, and how `State.update`
  reads back. This file proves exactly that by case analysis and induction,
  using only `rw`, `show`, `cases`, `induction` and `exact`, so that the
  theorems built on it report no axioms at all.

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

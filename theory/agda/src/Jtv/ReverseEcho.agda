{-# OPTIONS --cubical-compatible --safe #-}

------------------------------------------------------------------------
-- Jtv.ReverseEcho — reverse is receipt-pinned fibre recovery, not the
-- naive inverse operation.
--
-- Wiring (26/12/2026): this connects three things that already existed
-- separately and were not joined up:
--
--   1. Jtv.Echo's retained-loss fibre `Echo-of f y = Σ x, f x ≡ y`:
--      every input that could have produced the value now held.
--   2. ADR-0008 / crates/jtv-core/src/reversible.rs: reverse of
--      `x += b` is effect-level, token/residue-bearing; self-referential
--      steps record `Snapshot{old_value}` because the naive `-value`
--      inverse is wrong for self-reference. Expression-level subtract
--      (`a - b`, `neg`) is Data-plane, pure, and carries no token.
--   3. The snapshot token is the receipt: an inhabitant of the fibre
--      over the current value, pinning which point of the fibre the
--      step came from. Reverse reads the receipt (`proj₁`); it does
--      not recompute an inverse from the value alone.
--
-- Headline: reverse-of-add is not subtract. At x = 3, `x += x` reaches
-- 6; the snapshot receipt restores 3; naive subtract of the addend as
-- it now stands gives 6 - 6 = 0. In the exact independent case the
-- values coincide (that is why ADR-0008 can call effect-level reverse
-- "the subtraction"), but the operations differ: plane, token,
-- residue, and behaviour on self-reference.
--
-- Multiply/divide and squaring below are a HYPOTHETICAL extension,
-- labelled as such: JtV has no MulAssign / `x *= e` today (DataExpr
-- has no Mul/Div; ReversibleStmt is AddAssign/SubAssign/If). They are
-- modelled on the existing Snapshot mechanism to price what adding
-- them would require: a receipt, because zero and squaring collapse
-- the fibre (no decoder from the forward value alone), and
-- self-multiply makes naive divide-by-current wrong (9 / 9 = 1 ≠ 3).
--
-- Scope: one variable, abstracted from reversible.rs; no refinement
-- theorem to the Rust interpreter is claimed here.
------------------------------------------------------------------------

module Jtv.ReverseEcho where

open import Data.Empty using (⊥)
open import Data.Integer using (ℤ; +_; -[1+_]) renaming (_*_ to _*ℤ_)
open import Data.Nat using (ℕ; _+_; _∸_; _*_)
open import Data.Product using (Σ; _,_; proj₁)
open import Jtv.Echo using (Echo-of)
open import Relation.Binary.PropositionalEquality
  using (_≡_; refl; sym; trans)
open import Relation.Nullary using (¬_)

------------------------------------------------------------------------
-- The receipt: a pinned point of the fibre over the current value.
-- This is what the snapshot token carries.

Receipt : ∀ {A B : Set} → (A → B) → B → Set
Receipt f y = Echo-of f y

-- Reverse with a receipt recovers the pinned input. It does not
-- search the fibre and does not apply an inverse operation.
reverseWithReceipt : ∀ {A B : Set} {f : A → B} {y : B}
  → Receipt f y → A
reverseWithReceipt r = proj₁ r

------------------------------------------------------------------------
-- Reverse-of-add is not subtract (ADR-0008, self-referential case).

selfAdd : ℕ → ℕ
selfAdd x = x + x

-- x = 3, `x += x`: forward value 6, snapshot receipt pins 3.
selfAdd-receipt : Receipt selfAdd 6
selfAdd-receipt = 3 , refl

reverse-selfAdd : reverseWithReceipt selfAdd-receipt ≡ 3
reverse-selfAdd = refl

-- Naive subtract of the addend as it now stands: 6 ∸ 6 = 0.
naiveSubtractSelf : ℕ → ℕ
naiveSubtractSelf x = x ∸ x

naive-selfAdd : naiveSubtractSelf (selfAdd 3) ≡ 0
naive-selfAdd = refl

reverse-add-not-subtract :
  ¬ (reverseWithReceipt selfAdd-receipt ≡ naiveSubtractSelf (selfAdd 3))
reverse-add-not-subtract ()

-- Exact independent case coincides in value: reverse of `x += 2`
-- at 5 and expression subtract 5 ∸ 2 both give 3. Coincidence of
-- value is not identity of operation.
exact-coincide : 5 ∸ 2 ≡ 3
exact-coincide = refl

------------------------------------------------------------------------
-- HYPOTHETICAL extension: multiply/divide. Not a JtV operation today.
-- If `x *= e` were added the JtV way (snapshot on self-reference or
-- lossy step), its reverse would be receipt recovery, not divide.

selfMul : ℕ → ℕ
selfMul x = x * x

selfMul-receipt : Receipt selfMul 9
selfMul-receipt = 3 , refl

reverse-selfMul : reverseWithReceipt selfMul-receipt ≡ 3
reverse-selfMul = refl

-- Naive divide by the multiplier as it now stands would be 9 / 9 = 1,
-- stated here as the value it would wrongly restore.
naiveDivideSelf-value : ℕ
naiveDivideSelf-value = 1

reverse-mul-not-divide :
  ¬ (reverseWithReceipt selfMul-receipt ≡ naiveDivideSelf-value)
reverse-mul-not-divide ()

-- Zero collapses the fibre over 0: 5 and 7 both map there, so no
-- function of the forward value alone recovers the old value.
-- Only the receipt does.
mulZero : ℕ → ℕ
mulZero x = x * 0

mulZero-receipt-5 : Receipt mulZero 0
mulZero-receipt-5 = 5 , refl

mulZero-receipt-7 : Receipt mulZero 0
mulZero-receipt-7 = 7 , refl

no-decoder-mulZero :
  (d : ℕ → ℕ) → d 0 ≡ 5 → ¬ (d 0 ≡ 7)
no-decoder-mulZero d h1 h2 with trans (sym h1) h2
... | ()

------------------------------------------------------------------------
-- HYPOTHETICAL, separately: squaring on signed values.
-- JtV Value::Int(i64) is signed, so -3 is a real value. Squaring
-- loses the sign: the fibre over 9 contains both 3 and -3, principal
-- sqrt picks 3, and no decoder from 9 alone recovers both. The
-- snapshot receipt restores -3. This is not automatic from the
-- multiply case: the naive inverse candidate differs (sqrt, not
-- divide-by-current) and the failure is sign loss.

square : ℤ → ℤ
square x = x *ℤ x

square-receipt-neg : Receipt square (+ 9)
square-receipt-neg = -[1+ 2 ] , refl

square-receipt-pos : Receipt square (+ 9)
square-receipt-pos = + 3 , refl

reverse-square-neg : reverseWithReceipt square-receipt-neg ≡ -[1+ 2 ]
reverse-square-neg = refl

principalSqrt9 : ℤ
principalSqrt9 = + 3

sqrt-not-neg : ¬ (principalSqrt9 ≡ -[1+ 2 ])
sqrt-not-neg ()

no-decoder-square :
  (d : ℤ → ℤ) → d (+ 9) ≡ -[1+ 2 ] → ¬ (d (+ 9) ≡ + 3)
no-decoder-square d h1 h2 with trans (sym h1) h2
... | ()

{-# OPTIONS --cubical-compatible --safe #-}
-- Negative control: claim that a purse of 64 bits is enough for a loop turn
-- that keeps a 64-bit value and a sign. Must FAIL (it needs 65).
module MutantPurseTooSmall where

open import Data.Nat using (ℕ)
open import Jtv.ReceiptBudget
open import Relation.Binary.PropositionalEquality using (_≡_; refl)

open Budget Item bits

mutant : size keptByTick ≡ 64
mutant = refl

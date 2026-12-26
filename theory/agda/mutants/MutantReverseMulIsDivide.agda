{-# OPTIONS --cubical-compatible --safe #-}
-- Negative control: claim snapshot reverse of hypothetical x *= x
-- equals naive divide-by-current value. Must FAIL (3 ≡ 1).
module MutantReverseMulIsDivide where

open import Jtv.ReverseEcho
open import Relation.Binary.PropositionalEquality using (_≡_; refl)

mutant : reverseWithReceipt selfMul-receipt ≡ naiveDivideSelf-value
mutant = refl

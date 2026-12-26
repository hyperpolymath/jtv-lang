{-# OPTIONS --cubical-compatible --safe #-}
-- Negative control: claim reverse-of-add IS naive subtract.
-- Must FAIL to typecheck (3 ≡ 0 is not refl). check.sh runs mutants
-- expecting failure; a mutant that typechecks fails the receipt.
module MutantReverseIsSubtract where

open import Jtv.ReverseEcho
open import Relation.Binary.PropositionalEquality using (_≡_; refl)

mutant : reverseWithReceipt selfAdd-receipt
         ≡ naiveSubtractSelf (selfAdd 3)
mutant = refl

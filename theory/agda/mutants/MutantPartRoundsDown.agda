{-# OPTIONS --cubical-compatible --safe #-}
-- Negative control: claim that the part accepted for -7 / 4 is -2, as rounding
-- down would give. Must FAIL (it is -1, with -3 left over).
module MutantPartRoundsDown where

open import Data.Integer using (-[1+_])
open import Data.Product using (proj₁)
open import Jtv.HostClaim using (part-claim-exists)
open import Relation.Binary.PropositionalEquality using (_≡_; refl)

mutant : proj₁ (part-claim-exists 4 -[1+ 6 ]) ≡ -[1+ 1 ]
mutant = refl

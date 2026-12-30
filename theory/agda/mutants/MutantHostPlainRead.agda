{-# OPTIONS --cubical-compatible --safe #-}
-- Negative control: claim that a plain read of a host variable gives the same
-- result whatever the host holds. Must FAIL (105 and 107).
module MutantHostPlainRead where

open import Data.Integer using (+_)
open import Jtv.HostCrossing using (result)
open import Relation.Binary.PropositionalEquality using (_≡_; refl)

mutant : result (+ 5) ≡ result (+ 7)
mutant = refl

{-# OPTIONS --cubical-compatible --safe #-}
-- Negative control: claim that undoing 9 with the wrong sign in the receipt
-- still gives -3. Must FAIL (it gives 3).
module MutantSquareWrongSign where

open import Data.Integer using (ℤ; +_; -[1+_])
open import Data.Sign using (Sign)
open import Jtv.SquareFibre
open import Relation.Binary.PropositionalEquality using (_≡_; refl)

mutant : undoSquare (+ 9) Sign.+ ≡ -[1+ 2 ]
mutant = refl

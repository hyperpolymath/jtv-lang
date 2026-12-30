{-# OPTIONS --cubical-compatible --safe #-}
-- Negative control: claim that `reverse k` brings v back to an int although
-- v was given a float after its block (`Examples.retyped`). ADR-0020 D3
-- refuses that program for this reason. Must FAIL to typecheck: the run ends
-- with a float, and float ≡ int is not refl.
module MutantTypestateRestoresRetyped where

open import Jtv.Promotion using (int)
open import Jtv.Typestate using (module Examples)
open Examples
open import Data.Product using (_,_; proj₁; proj₂)
open import Relation.Binary.PropositionalEquality using (refl)

mutant : runs-to retyped int
mutant = _ , _ , proj₁ (proj₂ (proj₂ retyped-runs)) , refl

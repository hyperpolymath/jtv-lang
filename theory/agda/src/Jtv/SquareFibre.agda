{-# OPTIONS --cubical-compatible --safe #-}

------------------------------------------------------------------------
-- Jtv.SquareFibre — undoing a square, for every integer.
--
-- `Jtv.ReverseEcho` shows the case 9: the fibre of squaring holds 3 and
-- -3, and a receipt pins which one. This module states the general facts
-- behind ADR-0022:
--
--   1. ROOT BY REVERSE ADDITION: reverse-add 1, 3, 5, ... until the next
--      does not fit. The count is the root and what is left is the
--      remainder; together they give the number back.
--   2. EXACTNESS: on a perfect square the count is exactly the root.
--   3. SMALL RECEIPT: the square and the sign give the original back.
--   4. THE FIBRE of squaring over any value holds at most x and -x.
--   5. NECESSITY: no function of the square alone undoes squaring.
--   6. SHEAR: `v += f o` is undone exactly for any f, rounding included,
--      as long as `o` is unchanged.
--
-- Scope: unbounded integers. Squaring and roots are not JtV operations
-- today. Nothing is claimed here about the Rust interpreter, i64 overflow
-- or the running time.
------------------------------------------------------------------------

module Jtv.SquareFibre where
open import Data.Nat as ℕ using (ℕ; zero; suc; _+_; _*_; _∸_; _≤_; _<_; _≤?_; z≤n; s≤s; s≤s⁻¹)
open import Data.Nat.Properties
open import Data.Nat.Solver using (module +-*-Solver)
open import Data.Integer as ℤ using (ℤ; ∣_∣; sign; _◃_)
import Data.Integer.Properties as ℤP
open import Data.Sign using (Sign)
open import Data.Product using (Σ; _×_; _,_; proj₁; proj₂)
open import Data.Sum using (_⊎_; inj₁; inj₂)
open import Data.Empty using (⊥; ⊥-elim)
open import Relation.Nullary using (yes; no)
open import Relation.Binary using (tri<; tri≈; tri>)
open import Relation.Binary.PropositionalEquality
open import Jtv.Echo using (Echo-of)
open import Jtv.ReverseEcho using (square)

-- Root by reverse-adding 1, 3, 5, ... ; c counts, r is what is left.
go : ℕ → ℕ → ℕ → ℕ × ℕ
go zero    r c = c , r
go (suc f) r c with suc (c + c) ≤? r
... | yes _ = go f (r ∸ suc (c + c)) (suc c)
... | no  _ = c , r

root : ℕ → ℕ × ℕ
root n = go n n 0

step : ∀ c k → suc c * suc c + k ≡ c * c + (suc (c + c) + k)
step = solve 2 (λ c k → (con 1 :+ c) :* (con 1 :+ c) :+ k := c :* c :+ (con 1 :+ (c :+ c) :+ k)) refl
  where open +-*-Solver

go-sum : ∀ f r c → proj₁ (go f r c) * proj₁ (go f r c) + proj₂ (go f r c) ≡ c * c + r
go-sum zero r c = refl
go-sum (suc f) r c with suc (c + c) ≤? r
... | no _ = refl
... | yes p = trans (go-sum f (r ∸ suc (c + c)) (suc c))
                (trans (step c (r ∸ suc (c + c))) (cong (c * c +_) (m+[n∸m]≡n p)))

go-bound : ∀ f r c → r ≤ f → proj₂ (go f r c) ≤ proj₁ (go f r c) + proj₁ (go f r c)
go-bound zero .0 c z≤n = z≤n
go-bound (suc f) r c h with suc (c + c) ≤? r
... | no ¬p = s≤s⁻¹ (≰⇒> ¬p)
... | yes p = go-bound f (r ∸ suc (c + c)) (suc c)
                (≤-trans (∸-monoʳ-≤ r (s≤s z≤n)) (∸-monoˡ-≤ 1 h))

-- 1. root and remainder give the original back, and the remainder is small.
root-restores : ∀ n → proj₁ (root n) * proj₁ (root n) + proj₂ (root n) ≡ n
root-restores n = go-sum n n 0
root-remainder : ∀ n → proj₂ (root n) ≤ proj₁ (root n) + proj₁ (root n)
root-remainder n = go-bound n n 0 ≤-refl

unique : ∀ c m r → c * c + r ≡ m * m → r ≤ c + c → c ≡ m
unique c m r e b with <-cmp c m
... | tri≈ _ p _ = p
... | tri> _ _ m<c = ⊥-elim (<-irrefl (sym e) (<-≤-trans (*-mono-< m<c m<c) (m≤m+n (c * c) r)))
... | tri< c<m _ _ = ⊥-elim (<-irrefl e (<-≤-trans
      (subst (c * c + r <_) (trans (sym (step c 0)) (+-identityʳ _))
        (+-monoʳ-< (c * c) (≤-trans (s≤s b) (≤-reflexive (sym (+-identityʳ _))))))
      (*-mono-≤ c<m c<m)))

-- 2. on a perfect square the root is exact.
root-exact : ∀ m → proj₁ (root (m * m)) ≡ m
root-exact m = unique _ m _ (root-restores (m * m)) (root-remainder (m * m))

-- 3. result + sign gives the original back, for EVERY integer.
undoSquare : ℤ → Sign → ℤ
undoSquare y s = s ◃ proj₁ (root ∣ y ∣)
undo-square : ∀ x → undoSquare (square x) (sign x) ≡ x
undo-square x = trans (cong (λ k → sign x ◃ proj₁ (root k)) (ℤP.abs-* x x))
                 (trans (cong (sign x ◃_) (root-exact ∣ x ∣)) (ℤP.signᵢ◃∣i∣≡i x))

abs-pm : ∀ a b → ∣ a ∣ ≡ ∣ b ∣ → a ≡ b ⊎ a ≡ ℤ.- b
abs-pm (ℤ.+ m) (ℤ.+ n) e = inj₁ (cong ℤ.+_ e)
abs-pm (ℤ.+ m) ℤ.-[1+ n ] e = inj₂ (cong ℤ.+_ e)
abs-pm ℤ.-[1+ m ] (ℤ.+ zero) ()
abs-pm ℤ.-[1+ m ] (ℤ.+ suc n) e = inj₂ (cong ℤ.-[1+_] (suc-injective e))
abs-pm ℤ.-[1+ m ] ℤ.-[1+ n ] e = inj₁ (cong ℤ.-[1+_] (suc-injective e))

-- 4. the fibre has at most two members: x and -x.
fibre-two : ∀ {y} (a b : Echo-of square y) → proj₁ a ≡ proj₁ b ⊎ proj₁ a ≡ ℤ.- proj₁ b
fibre-two (a , p) (b , q) = abs-pm a b
  (trans (sym (root-exact ∣ a ∣)) (trans (cong (λ k → proj₁ (root k)) sq) (root-exact ∣ b ∣)))
  where sq = trans (sym (ℤP.abs-* a a)) (trans (cong ∣_∣ (trans p (sym q))) (ℤP.abs-* b b))

-- 5. without the sign, no function undoes squaring.
no-undo-square : (d : ℤ → ℤ) → (∀ x → d (square x) ≡ x) → ⊥
no-undo-square d h with trans (sym (h (ℤ.+ 3))) (h ℤ.-[1+ 2 ])
... | ()

-- 6. a shear v += f(other) undoes exactly, whatever f is (rounding included).
shear : (f : ℤ → ℤ) → ∀ v o → (v ℤ.+ f o) ℤ.- f o ≡ v
shear f v o = trans (ℤP.+-assoc v (f o) (ℤ.- f o)) (trans (cong (λ z → v ℤ.+ z) (ℤP.+-inverseʳ (f o))) (ℤP.+-identityʳ v))

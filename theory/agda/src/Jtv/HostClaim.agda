{-# OPTIONS --cubical-compatible --safe #-}

------------------------------------------------------------------------
-- Jtv.HostClaim — a claim from the host is accepted only if it is the
-- right answer (ADR-0022, D5 and D6).
--
-- Both checks have one shape. The candidate answers cut the numbers into
-- slots, and a number lies in exactly one of them (`slot-unique`).
--
--   1. ROOT (D5): one root and one remainder fit each number, whoever
--      offers them. Every natural number has a fitting claim, and no
--      negative number has.
--   2. PART (D6): one `q` fits `v / d`, for every positive `d`, with what
--      is left over smaller than `d` and on the same side of 0 as `v`.
--      Every integer has a fitting claim.
--   3. DOUBLING: the program that squares by repeated doubling gives the
--      square, and doubling k times multiplies by 2 ^ k.
--
-- Scope: unbounded integers. The checks are stated as conditions, and the
-- programs `root_claim.jtv` and `part` are matched to them by inspection.
-- Nothing is claimed about the Rust interpreter or i64 overflow.
------------------------------------------------------------------------

module Jtv.HostClaim where

open import Data.Empty using (⊥; ⊥-elim)
open import Data.Integer as ℤ using (ℤ; +_; -[1+_])
import Data.Integer.Properties as ℤP
open import Data.Nat
open import Data.Nat.DivMod using (_/_; _%_; m≡m%n+[m/n]*n; m%n<n)
open import Data.Nat.Properties
open import Data.Nat.Solver using (module +-*-Solver)
open import Data.Product using (Σ; _×_; _,_; proj₁; proj₂)
open import Relation.Binary using (tri<; tri≈; tri>)
open import Relation.Binary.PropositionalEquality
open import Relation.Nullary using (yes; no)

open import Jtv.SquareFibre using (root; root-restores; root-remainder)

------------------------------------------------------------------------
-- The shared shape.

module Slots (f : ℕ → ℕ) (mono : ∀ {a b} → a ≤ b → f a ≤ f b) where

  below : ∀ {a b r s} → f a + r ≡ f b + s → f a + r < f (suc a) → a < b → ⊥
  below {b = b} {s = s} e h a<b =
    <-irrefl e (<-≤-trans h (≤-trans (mono a<b) (m≤m+n (f b) s)))

  slot-unique : ∀ {a b r s} → f a + r ≡ f b + s →
                f a + r < f (suc a) → f b + s < f (suc b) → a ≡ b × r ≡ s
  slot-unique {a} {b} {r} {s} e h k with <-cmp a b
  ... | tri< a<b _ _ = ⊥-elim (below e h a<b)
  ... | tri> _ _ b<a = ⊥-elim (below (sym e) k b<a)
  ... | tri≈ _ refl _ = refl , +-cancelˡ-≡ (f a) r s e

------------------------------------------------------------------------
-- 1. Roots.

record RootFits (n r m : ℤ) : Set where
  constructor fits
  field
    r≥0   : + 0 ℤ.≤ r
    m≥0   : + 0 ℤ.≤ m
    small : m ℤ.≤ r ℤ.+ r
    sum   : r ℤ.* r ℤ.+ m ≡ n

square-slot : ∀ a {m} → m ≤ a + a → a * a + m < suc a * suc a
square-slot a {m} h = subst (a * a + m <_) (sym (grow a)) (+-monoʳ-< (a * a) (s≤s h))
  where
  open +-*-Solver
  grow : ∀ a → suc a * suc a ≡ a * a + suc (a + a)
  grow = solve 1 (λ a → (con 1 :+ a) :* (con 1 :+ a) := a :* a :+ (con 1 :+ (a :+ a))) refl

ℕ-sum : ∀ a b → + a ℤ.* + a ℤ.+ + b ≡ + (a * a + b)
ℕ-sum a b = cong (ℤ._+ + b) (sym (ℤP.pos-* a a))

root-claim-unique : ∀ {n r m r′ m′} → RootFits n r m → RootFits n r′ m′ → r ≡ r′ × m ≡ m′
root-claim-unique {r = + a} {+ b} {+ c} {+ d} (fits _ _ h e) (fits _ _ k e′)
  with Slots.slot-unique (λ x → x * x) (λ p → *-mono-≤ p p)
         (ℤP.+-injective (trans (sym (ℕ-sum a b)) (trans e (trans (sym e′) (ℕ-sum c d)))))
         (square-slot a (ℤP.drop‿+≤+ h)) (square-slot c (ℤP.drop‿+≤+ k))
... | p , q = cong +_ p , cong +_ q
root-claim-unique {r = -[1+ _ ]} (fits () _ _ _) _
root-claim-unique {r = + _} { -[1+ _ ]} (fits _ () _ _) _
root-claim-unique {r = + _} {+ _} { -[1+ _ ]} _ (fits () _ _ _)
root-claim-unique {r = + _} {+ _} {+ _} { -[1+ _ ]} _ (fits _ () _ _)

root-claim-exists : ∀ n → RootFits (+ n) (+ proj₁ (root n)) (+ proj₂ (root n))
root-claim-exists n = fits (ℤ.+≤+ z≤n) (ℤ.+≤+ z≤n) (ℤ.+≤+ (root-remainder n))
  (trans (ℕ-sum (proj₁ (root n)) (proj₂ (root n))) (cong +_ (root-restores n)))

root-claim-negative : ∀ {n r m} → RootFits -[1+ n ] r m → ⊥
root-claim-negative {r = + a} {+ b} (fits _ _ _ e) with trans (sym (ℕ-sum a b)) e
... | ()
root-claim-negative {r = -[1+ _ ]} (fits () _ _ _)
root-claim-negative {r = + _} { -[1+ _ ]} (fits _ () _ _)

------------------------------------------------------------------------
-- 2. Parts. `rest` is the size of what is left over; its side is v's.

data PartFits (d : ℕ) : ℤ → ℤ → Set where
  up   : ∀ {v q} rest → rest < d → q ℤ.* + d ℤ.+ + rest ≡ + v → PartFits d (+ v) q
  down : ∀ {v q} rest → rest < d → q ℤ.* + d ℤ.- + rest ≡ -[1+ v ] → PartFits d -[1+ v ] q

part-slot : ∀ d a {r} → r < d → a * d + r < suc a * d
part-slot d a {r} h = subst (a * d + r <_) (+-comm (a * d) d) (+-monoʳ-< (a * d) h)

add-back : ∀ n r {v} → ℤ.- n ℤ.+ r ≡ v → r ≡ v ℤ.+ n
add-back n r {v} e = begin
  r                        ≡⟨ sym (ℤP.+-identityʳ r) ⟩
  r ℤ.+ + 0                ≡⟨ cong (λ z → r ℤ.+ z) (sym (ℤP.+-inverseˡ n)) ⟩
  r ℤ.+ (ℤ.- n ℤ.+ n)      ≡⟨ sym (ℤP.+-assoc r (ℤ.- n) n) ⟩
  (r ℤ.+ ℤ.- n) ℤ.+ n      ≡⟨ cong (ℤ._+ n) (trans (ℤP.+-comm r (ℤ.- n)) e) ⟩
  v ℤ.+ n                  ∎
  where open ≡-Reasoning

-- A claim about a number that is not negative is not negative.
not-below : ∀ d a {r v} → r < d → -[1+ a ] ℤ.* + d ℤ.+ + r ≡ + v → ⊥
not-below d a {r} {v} h e = <-irrefl refl (<-≤-trans h (≤-trans (m≤m+n d (a * d)) (≤-trans (m≤n+m (suc a * d) v) (≤-reflexive (sym r≡)))))
  where
  neg : -[1+ a ] ℤ.* + d ≡ ℤ.- + (suc a * d)
  neg = trans (sym (ℤP.neg-distribˡ-* (+ suc a) (+ d))) (cong ℤ.-_ (sym (ℤP.pos-* (suc a) d)))
  r≡ : r ≡ v + suc a * d
  r≡ = ℤP.+-injective (add-back (+ (suc a * d)) (+ r) (trans (cong (ℤ._+ + r) (sym neg)) e))

up-unique : ∀ {d v q q′ r r′} → r < d → r′ < d →
            q ℤ.* + d ℤ.+ + r ≡ + v → q′ ℤ.* + d ℤ.+ + r′ ≡ + v → q ≡ q′
up-unique {d} {q = + a} {+ b} {r} {r′} h k e e′ =
  cong +_ (proj₁ (Slots.slot-unique (_* d) (*-monoˡ-≤ d)
    (ℤP.+-injective (trans (cong (ℤ._+ + r) (ℤP.pos-* a d)) (trans e (trans (sym e′) (cong (ℤ._+ + r′) (sym (ℤP.pos-* b d)))))))
    (part-slot d a h) (part-slot d b k)))
up-unique {d} {q = -[1+ a ]} h _ e _ = ⊥-elim (not-below d a h e)
up-unique {d} {q = + _} { -[1+ b ]} _ k _ e′ = ⊥-elim (not-below d b k e′)

flip : ∀ {d v q r} → q ℤ.* + d ℤ.- + r ≡ -[1+ v ] → (ℤ.- q) ℤ.* + d ℤ.+ + r ≡ + suc v
flip {d} {v} {q} {r} e = begin
  (ℤ.- q) ℤ.* + d ℤ.+ + r                  ≡⟨ cong₂ ℤ._+_ (sym (ℤP.neg-distribˡ-* q (+ d))) (sym (ℤP.neg-involutive (+ r))) ⟩
  ℤ.- (q ℤ.* + d) ℤ.+ ℤ.- (ℤ.- + r)        ≡⟨ sym (ℤP.neg-distrib-+ (q ℤ.* + d) (ℤ.- + r)) ⟩
  ℤ.- (q ℤ.* + d ℤ.- + r)                  ≡⟨ cong ℤ.-_ e ⟩
  + suc v                                  ∎
  where open ≡-Reasoning

part-claim-unique : ∀ {d v q q′} → PartFits d v q → PartFits d v q′ → q ≡ q′
part-claim-unique (up _ h e) (up _ k e′) = up-unique h k e e′
part-claim-unique {q = q} {q′} (down _ h e) (down _ k e′) =
  ℤP.neg-injective (up-unique {q = ℤ.- q} {ℤ.- q′} h k (flip {q = q} e) (flip {q = q′} e′))

split : ∀ n d .{{_ : NonZero d}} → + (n / d) ℤ.* + d ℤ.+ + (n % d) ≡ + n
split n d = trans (cong (ℤ._+ + (n % d)) (sym (ℤP.pos-* (n / d) d)))
  (cong +_ (trans (+-comm (n / d * d) (n % d)) (sym (m≡m%n+[m/n]*n n d))))

part-claim-exists : ∀ d .{{_ : NonZero d}} v → Σ ℤ (PartFits d v)
part-claim-exists d (+ n) = + (n / d) , up (n % d) (m%n<n n d) (split n d)
part-claim-exists d -[1+ n ] = ℤ.- + (suc n / d) , down (suc n % d) (m%n<n (suc n) d) (begin
  (ℤ.- + (suc n / d)) ℤ.* + d ℤ.- + (suc n % d)      ≡⟨ cong (ℤ._- + (suc n % d)) (sym (ℤP.neg-distribˡ-* (+ (suc n / d)) (+ d))) ⟩
  ℤ.- (+ (suc n / d) ℤ.* + d) ℤ.- + (suc n % d)      ≡⟨ sym (ℤP.neg-distrib-+ (+ (suc n / d) ℤ.* + d) (+ (suc n % d))) ⟩
  ℤ.- (+ (suc n / d) ℤ.* + d ℤ.+ + (suc n % d))      ≡⟨ cong ℤ.-_ (split (suc n) d) ⟩
  -[1+ n ]                                           ∎)
  where open ≡-Reasoning

------------------------------------------------------------------------
-- 3. Doubling, as the programs do it.

-- The inner loop: double p and t together while p + p still fits.
climb : ℕ → ℕ → ℕ → ℕ → ℕ × ℕ
climb zero    left p t = p , t
climb (suc f) left p t with p + p ≤? left
... | yes _ = climb f left (p + p) (t + t)
... | no  _ = p , t

climb-ok : ∀ f left p t r → t ≡ p * r → 1 ≤ p → p ≤ left →
           let (p′ , t′) = climb f left p t in t′ ≡ p′ * r × 1 ≤ p′ × p′ ≤ left
climb-ok zero left p t r e o h = e , o , h
climb-ok (suc f) left p t r e o h with p + p ≤? left
... | yes k = climb-ok f left (p + p) (t + t) r
                (trans (cong₂ _+_ e e) (sym (*-distribʳ-+ r p p))) (≤-trans o (m≤m+n p p)) k
... | no _ = e , o , h

-- The outer loop: add the chunk found and take its size off what is left.
chunks : ℕ → ℕ → ℕ → ℕ → ℕ
chunks zero    r left s = s
chunks (suc f) r zero s = s
chunks (suc f) r left@(suc _) s =
  let (p , t) = climb left left 1 r in chunks f r (left ∸ p) (s + t)

chunks-ok : ∀ f r left s → left ≤ f → chunks f r left s ≡ s + left * r
chunks-ok zero r zero s z≤n = sym (+-identityʳ s)
chunks-ok (suc f) r zero s _ = sym (+-identityʳ s)
chunks-ok (suc f) r left@(suc l) s (s≤s h)
  with climb left left 1 r | climb-ok left left 1 r r (sym (*-identityˡ r)) ≤-refl (s≤s z≤n)
... | p , t | e , o , k = begin
  chunks f r (left ∸ p) (s + t)      ≡⟨ chunks-ok f r (left ∸ p) (s + t) (≤-trans (∸-monoʳ-≤ left o) h) ⟩
  s + t + (left ∸ p) * r             ≡⟨ +-assoc s t _ ⟩
  s + (t + (left ∸ p) * r)           ≡⟨ cong (λ z → s + (z + (left ∸ p) * r)) e ⟩
  s + (p * r + (left ∸ p) * r)       ≡⟨ cong (λ z → s + z) (sym (*-distribʳ-+ r p (left ∸ p))) ⟩
  s + (p + (left ∸ p)) * r           ≡⟨ cong (λ z → s + z * r) (m+[n∸m]≡n k) ⟩
  s + left * r                       ∎
  where open ≡-Reasoning

square-by-doubling : ∀ r → chunks r r r 0 ≡ r * r
square-by-doubling r = chunks-ok r r r 0 ≤-refl

double : ℕ → ℤ → ℤ
double zero    q = q
double (suc k) q = double k (q ℤ.+ q)

double-ok : ∀ k q → double k q ≡ q ℤ.* + (2 ^ k)
double-ok zero q = sym (ℤP.*-identityʳ q)
double-ok (suc k) q = begin
  double k (q ℤ.+ q)                              ≡⟨ double-ok k (q ℤ.+ q) ⟩
  (q ℤ.+ q) ℤ.* + (2 ^ k)                         ≡⟨ ℤP.*-distribʳ-+ (+ (2 ^ k)) q q ⟩
  q ℤ.* + (2 ^ k) ℤ.+ q ℤ.* + (2 ^ k)             ≡⟨ sym (ℤP.*-distribˡ-+ q (+ (2 ^ k)) (+ (2 ^ k))) ⟩
  q ℤ.* + (2 ^ k + 2 ^ k)                         ≡⟨ cong (λ z → q ℤ.* + (2 ^ k + z)) (sym (+-identityʳ (2 ^ k))) ⟩
  q ℤ.* + (2 ^ suc k)                             ∎
  where open ≡-Reasoning

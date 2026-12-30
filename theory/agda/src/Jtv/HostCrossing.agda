{-# OPTIONS --cubical-compatible --safe #-}

------------------------------------------------------------------------
-- Jtv.HostCrossing — host values enter only by a visible crossing
-- (ADR-0022, D2).
--
-- Variables are JtV's own or the host's. The host may change its own
-- variables to anything at any time. A small language has two ways in:
--
--   * `cross x h` copies the host's `h` into `x` and puts the value on the
--     receipt.
--   * `claim k x e h` copies it only if it passes check `k` for the number
--     `e`. Nothing goes on the receipt. Each check accepts at most one
--     answer (`Jtv.HostClaim` proves this for roots and for parts).
--
-- For programs that otherwise never let a host variable reach a JtV one:
--
--   1. DETERMINED: two finished runs that start with the same JtV values
--      and the same receipt end with the same JtV values, whatever the
--      host did.
--   2. CLAIMS NEED NO RECEIPT: with no `cross`, the JtV values at the end
--      depend on the JtV values at the start and on nothing else.
--   3. UNDO: a block of additions that reads only JtV variables is undone
--      by reverse-adding the same amounts, however the host has changed.
--   4. The rule is needed: one plain read of a host variable breaks 1.
--
-- Scope: integers, additions, branches and loops. Finished runs only: the
-- host can still stop a program with a wrong claim. Conditions must read
-- only JtV variables. Functions, tokens and budgets are not modelled. JtV
-- has no crossing today, and nothing is claimed about the Rust checker or
-- interpreter.
------------------------------------------------------------------------

module Jtv.HostCrossing where

open import Data.Empty using (⊥; ⊥-elim)
open import Data.Integer using (ℤ; +_; -[1+_]; _+_; _-_; -_)
open import Data.Integer.Properties using (+-assoc; +-inverseʳ; +-identityʳ)
open import Data.List using (List; []; _∷_)
open import Data.List.Properties using (∷-injectiveˡ; ∷-injectiveʳ)
open import Data.Nat using (ℕ)
open import Data.Nat.Properties using (_≟_)
open import Data.Product using (Σ; _×_; _,_; proj₁; proj₂)
open import Data.Unit using (⊤; tt)
open import Relation.Binary.PropositionalEquality
open import Relation.Nullary using (¬_; yes; no)

data Var : Set where
  own host : ℕ → Var

data Expr : Set where
  lit : ℤ → Expr
  var : Var → Expr
  _⊕_ : Expr → Expr → Expr

Store : Set
Store = Var → ℤ

eval : Store → Expr → ℤ
eval s (lit z) = z
eval s (var v) = s v
eval s (a ⊕ b) = eval s a + eval s b

_[_↦_] : Store → ℕ → ℤ → Store
(s [ x ↦ z ]) (host h) = s (host h)
(s [ x ↦ z ]) (own y) with x ≟ y
... | yes _ = z
... | no  _ = s (own y)

-- The expression reads only JtV variables.
Own : Expr → Set
Own (lit _) = ⊤
Own (var (own _)) = ⊤
Own (var (host _)) = ⊥
Own (a ⊕ b) = Own a × Own b

-- The two stores hold the same JtV values.
_≈_ : Store → Store → Set
s ≈ t = ∀ x → s (own x) ≡ t (own x)

eval-own : ∀ e {s t} → Own e → s ≈ t → eval s e ≡ eval t e
eval-own (lit _) _ _ = refl
eval-own (var (own x)) _ a = a x
eval-own (e ⊕ f) (o , p) a = cong₂ _+_ (eval-own e o a) (eval-own f p a)

set-≈ : ∀ {s t z w} x → s ≈ t → z ≡ w → (s [ x ↦ z ]) ≈ (t [ x ↦ w ])
set-≈ x a refl y with x ≟ y
... | yes _ = refl
... | no  _ = a y

-- `Check` names the checks; each accepts at most one answer per number.
module Lang (Check : Set) (Fits : Check → ℤ → ℤ → Set)
            (one : ∀ k {n a b} → Fits k n a → Fits k n b → a ≡ b) where

  data Cmd : Set where
    skip : Cmd
    busy : Cmd                          -- the host does what it likes
    set  : ℕ → Expr → Cmd               -- x = e
    cross : ℕ → ℕ → Cmd
    claim : Check → ℕ → Expr → ℕ → Cmd
    _then_ : Cmd → Cmd → Cmd
    ifz : Expr → Cmd → Cmd → Cmd
    while : Expr → Cmd → Cmd            -- until the condition is 0

  -- The rule: only `cross` and `claim` may read a host variable.
  Ok : Cmd → Set
  Ok skip = ⊤
  Ok busy = ⊤
  Ok (set _ e) = Own e
  Ok (cross _ _) = ⊤
  Ok (claim _ _ e _) = Own e
  Ok (c then d) = Ok c × Ok d
  Ok (ifz e c d) = Own e × Ok c × Ok d
  Ok (while e c) = Own e × Ok c

  Receipt : Set
  Receipt = List ℤ

  -- Run c s r t r′ : from store s, with r still to be used of the receipt.
  data Run : Cmd → Store → Receipt → Store → Receipt → Set where
    skip : ∀ {s r} → Run skip s r s r
    busy : ∀ {s t r} → s ≈ t → Run busy s r t r
    set  : ∀ {x e s r} → Run (set x e) s r (s [ x ↦ eval s e ]) r
    cross : ∀ {x h s r} → Run (cross x h) s (s (host h) ∷ r) (s [ x ↦ s (host h) ]) r
    claim : ∀ {k x e h s r} → Fits k (eval s e) (s (host h)) →
            Run (claim k x e h) s r (s [ x ↦ s (host h) ]) r
    _then_ : ∀ {c d s t u r r′ r″} → Run c s r t r′ → Run d t r′ u r″ → Run (c then d) s r u r″
    zero : ∀ {e c d s t r r′} → eval s e ≡ + 0 → Run c s r t r′ → Run (ifz e c d) s r t r′
    more : ∀ {e c d s t r r′} → ¬ eval s e ≡ + 0 → Run d s r t r′ → Run (ifz e c d) s r t r′
    stop : ∀ {e c s r} → eval s e ≡ + 0 → Run (while e c) s r s r
    turn : ∀ {e c s t u r r′ r″} → ¬ eval s e ≡ + 0 →
           Run c s r t r′ → Run (while e c) t r′ u r″ → Run (while e c) s r u r″

  -- 1. The JtV values and the receipt decide the result.
  determined : ∀ {c s₁ s₂ t₁ t₂ r r₁ r₂} → Ok c → s₁ ≈ s₂ →
               Run c s₁ r t₁ r₁ → Run c s₂ r t₂ r₂ → t₁ ≈ t₂ × r₁ ≡ r₂
  determined _ a skip skip = a , refl
  determined _ a (busy p) (busy q) = (λ x → trans (sym (p x)) (trans (a x) (q x))) , refl
  determined o a (set {x} {e}) set = set-≈ x a (eval-own e o a) , refl
  determined {s₁ = s₁} {s₂} o a (cross {x} {h}) run = crossed run refl
    where
    crossed : ∀ {r₀ t r₂ r₁} → Run (cross x h) s₂ r₀ t r₂ → r₀ ≡ s₁ (host h) ∷ r₁ →
              (s₁ [ x ↦ s₁ (host h) ]) ≈ t × r₁ ≡ r₂
    crossed cross e = set-≈ x a (sym (∷-injectiveˡ e)) , sym (∷-injectiveʳ e)
  determined {s₁ = s₁} {s₂} o a (claim {k} {x} {e} {h} f) (claim g) =
    set-≈ x a (one k f (subst (λ n → Fits k n (s₂ (host h))) (sym (eval-own e o a)) g)) , refl
  determined (o , p) a (c then d) (c′ then d′) with determined o a c c′
  ... | b , refl = determined p b d d′
  determined (_ , o , _) a (zero _ c) (zero _ c′) = determined o a c c′
  determined (_ , _ , o) a (more _ c) (more _ c′) = determined o a c c′
  determined {ifz e _ _} (w , _) a (zero z _) (more n _) = ⊥-elim (n (trans (sym (eval-own e w a)) z))
  determined {ifz e _ _} (w , _) a (more n _) (zero z _) = ⊥-elim (n (trans (eval-own e w a) z))
  determined _ a (stop _) (stop _) = a , refl
  determined {while e _} (w , _) a (stop z) (turn n _ _) = ⊥-elim (n (trans (sym (eval-own e w a)) z))
  determined {while e _} (w , _) a (turn n _ _) (stop z) = ⊥-elim (n (trans (eval-own e w a) z))
  determined ok@(_ , o) a (turn _ c d) (turn _ c′ d′) with determined o a c c′
  ... | b , refl = determined ok b d d′

  -- 2. Without `cross` there is no receipt to agree on.
  NoCross : Cmd → Set
  NoCross (cross _ _) = ⊥
  NoCross (c then d) = NoCross c × NoCross d
  NoCross (ifz _ c d) = NoCross c × NoCross d
  NoCross (while _ c) = NoCross c
  NoCross _ = ⊤

  any-receipt : ∀ {c s t r r′} q → NoCross c → Run c s r t r′ → Run c s q t q
  any-receipt q _ skip = skip
  any-receipt q _ (busy p) = busy p
  any-receipt q _ set = set
  any-receipt q _ (claim f) = claim f
  any-receipt q (n , m) (c then d) = any-receipt q n c then any-receipt q m d
  any-receipt q (n , _) (zero z c) = zero z (any-receipt q n c)
  any-receipt q (_ , m) (more z c) = more z (any-receipt q m c)
  any-receipt q _ (stop z) = stop z
  any-receipt q n (turn z c d) = turn z (any-receipt q n c) (any-receipt q n d)

  host-cannot-matter : ∀ {c s₁ s₂ t₁ t₂ r₁ r₂ r₁′ r₂′} → Ok c → NoCross c → s₁ ≈ s₂ →
                       Run c s₁ r₁ t₁ r₁′ → Run c s₂ r₂ t₂ r₂′ → t₁ ≈ t₂
  host-cannot-matter o n a x y = proj₁ (determined o a (any-receipt [] n x) (any-receipt [] n y))

------------------------------------------------------------------------
-- 3. Undoing a block of additions with no copy of the amounts.

-- x is not read in the expression.
_∉_ : ℕ → Expr → Set
x ∉ lit _ = ⊤
x ∉ var (own y) = ¬ x ≡ y
x ∉ var (host _) = ⊤
x ∉ (a ⊕ b) = x ∉ a × x ∉ b

eval-skip : ∀ {x z} e {s} → x ∉ e → eval (s [ x ↦ z ]) e ≡ eval s e
eval-skip (lit _) _ = refl
eval-skip {x} (var (own y)) n with x ≟ y
... | yes p = ⊥-elim (n p)
... | no  _ = refl
eval-skip (var (host _)) _ = refl
eval-skip (a ⊕ b) (n , m) = cong₂ _+_ (eval-skip a n) (eval-skip b m)

Block : Set
Block = List (ℕ × Expr)

OkBlock : Block → Set
OkBlock [] = ⊤
OkBlock ((x , e) ∷ b) = Own e × x ∉ e × OkBlock b

forward backward : Block → Store → Store
forward [] s = s
forward ((x , e) ∷ b) s = forward b (s [ x ↦ s (own x) + eval s e ])
backward [] s = s
backward ((x , e) ∷ b) s = let u = backward b s in u [ x ↦ u (own x) - eval u e ]

put-get : ∀ s x z → (s [ x ↦ z ]) (own x) ≡ z
put-get s x z with x ≟ x
... | yes _ = refl
... | no n = ⊥-elim (n refl)

put-back : ∀ {s z} x → z ≡ s (own x) → ∀ w → ((s [ x ↦ w ]) [ x ↦ z ]) ≈ s
put-back x refl w y with x ≟ y
... | yes refl = refl
... | no n with x ≟ y
...   | yes p = ⊥-elim (n p)
...   | no  _ = refl

add-sub : ∀ a b → (a + b) - b ≡ a
add-sub a b = trans (+-assoc a b (- b)) (trans (cong (_+_ a) (+-inverseʳ b)) (+-identityʳ a))

undo-block : ∀ b {s t} → OkBlock b → forward b s ≈ t → backward b t ≈ s
undo-block [] _ a x = sym (a x)
undo-block ((x , e) ∷ b) {s} {t} (o , n , ok) a y = trans (set-≈ x u≈ back y) (put-back {s} x refl _ y)
  where
  s′ = s [ x ↦ s (own x) + eval s e ]
  u = backward b t
  u≈ : u ≈ s′
  u≈ = undo-block b ok a
  back : u (own x) - eval u e ≡ s (own x)
  back = trans (cong₂ _-_ (trans (u≈ x) (put-get s x _)) (trans (eval-own e o u≈) (eval-skip e n)))
               (add-sub (s (own x)) (eval s e))

------------------------------------------------------------------------
-- The two checks of ADR-0022, and what goes wrong without the rule.

open import Jtv.HostClaim using (RootFits; root-claim-unique; PartFits; part-claim-unique)

data Checks : Set where
  aRoot : Checks
  aPart : ℕ → Checks

Accepts : Checks → ℤ → ℤ → Set
Accepts aRoot n r = Σ ℤ (RootFits n r)
Accepts (aPart d) v q = PartFits d v q

accepts-one : ∀ k {n a b} → Accepts k n a → Accepts k n b → a ≡ b
accepts-one aRoot (_ , f) (_ , g) = proj₁ (root-claim-unique f g)
accepts-one (aPart _) f g = part-claim-unique f g

open Lang Checks Accepts accepts-one

with-host : ℤ → Store
with-host z (own _) = + 100
with-host z (host _) = z

-- 4. total = total + v, with v the host's: refused, and rightly.
plain-read : Cmd
plain-read = set 0 (var (own 0) ⊕ var (host 0))

plain-read-refused : ¬ Ok plain-read
plain-read-refused (_ , ())

result : ℤ → ℤ
result z = eval (with-host z) (var (own 0) ⊕ var (host 0))

plain-read-leaks : Run plain-read (with-host (+ 5)) [] (with-host (+ 5) [ 0 ↦ result (+ 5) ]) []
                 × Run plain-read (with-host (+ 7)) [] (with-host (+ 7) [ 0 ↦ result (+ 7) ]) []
                 × ¬ result (+ 5) ≡ result (+ 7)
plain-read-leaks = set , set , λ ()

{-# OPTIONS --cubical-compatible --safe #-}

------------------------------------------------------------------------
-- Jtv.ReceiptBudget — one shared purse for every receipt (ADR-0023).
--
-- A block names what it may keep; the checker adds up the sizes and works
-- out the most a program can hold at once. This module shows, for a small
-- language of blocks, undos, sequences, branches and loops:
--
--   1. ADDITION: joining two receipts adds their sizes.
--   2. BOUND: no run holds more than the checker said, however often its
--      loops turn, and each token holds only what was named for it.
--   3. EXACT: some run really holds that much, so the figure is not padded.
--   4. BALANCE: if every token is used up, nothing is still held.
--
-- Scope: sizes are natural numbers given for each named item. Values, the
-- contents of receipts, functions, text and the "unchanged, so free" rule
-- are not modelled. JtV has no receipt budget today, and nothing is claimed
-- about the Rust checker, the interpreter or its memory use.
------------------------------------------------------------------------

module Jtv.ReceiptBudget where

open import Data.Fin using (Fin; zero; suc)
open import Data.List using (List; []; _∷_; _++_; length)
open import Data.List.Relation.Binary.Sublist.Propositional using (_⊆_; []; _∷_; _∷ʳ_; ⊆-refl)
open import Data.Maybe using (Maybe; just; nothing)
open import Data.Nat using (ℕ; zero; suc; _+_; _⊔_; _≤_; z≤n; s≤s)
open import Data.Nat.Properties
open import Data.Product using (_×_; _,_)
open import Data.Sum using (inj₁; inj₂)
open import Data.Empty using (⊥)
open import Data.Vec using (Vec; []; _∷_; lookup; _[_]≔_; replicate)
open import Relation.Binary.PropositionalEquality

module Budget (Item : Set) (bits : Item → ℕ) where

  Receipt = List Item

  size : Receipt → ℕ
  size [] = 0
  size (i ∷ r) = bits i + size r

  -- Joining receipts adds their sizes.
  size-++ : ∀ r s → size (r ++ s) ≡ size r + size s
  size-++ [] s = refl
  size-++ (i ∷ r) s = trans (cong (bits i +_) (size-++ r s)) (sym (+-assoc (bits i) _ _))

  -- Keeping only named items never costs more than the names.
  size-⊆ : ∀ {r s} → r ⊆ s → size r ≤ size s
  size-⊆ [] = z≤n
  size-⊆ (i ∷ʳ p) = ≤-trans (size-⊆ p) (m≤n+m _ (bits i))
  size-⊆ {i ∷ _} (refl ∷ p) = +-monoʳ-≤ (bits i) (size-⊆ p)

  -- One slot for each token name; a live token holds a receipt.
  Tokens : ℕ → Set
  Tokens n = Vec (Maybe Receipt) n

  cost : ∀ {n} → Tokens n → ℕ
  cost [] = 0
  cost (nothing ∷ Γ) = cost Γ
  cost (just r ∷ Γ) = size r + cost Γ

  data Cmd (n : ℕ) : Set where
    skip : Cmd n
    keep : Fin n → Receipt → Cmd n      -- a block, with the items it names
    pay  : Fin n → Cmd n                -- undo or abandon
    _then_ : Cmd n → Cmd n → Cmd n
    either : Cmd n → Cmd n → Cmd n
    loop : Cmd n → Cmd n

  -- The checker: tokens before and after, and the most that can be held.
  data _⊢_⇒_∣_ {n} : Tokens n → Cmd n → Tokens n → ℕ → Set where
    skip : ∀ {Γ} → Γ ⊢ skip ⇒ Γ ∣ cost Γ
    keep : ∀ {Γ t r} → lookup Γ t ≡ nothing →
           Γ ⊢ keep t r ⇒ (Γ [ t ]≔ just r) ∣ (cost Γ ⊔ cost (Γ [ t ]≔ just r))
    pay  : ∀ {Γ t r} → lookup Γ t ≡ just r →
           Γ ⊢ pay t ⇒ (Γ [ t ]≔ nothing) ∣ (cost Γ ⊔ cost (Γ [ t ]≔ nothing))
    _then_ : ∀ {Γ Δ Θ c d p q} → Γ ⊢ c ⇒ Δ ∣ p → Δ ⊢ d ⇒ Θ ∣ q → Γ ⊢ c then d ⇒ Θ ∣ (p ⊔ q)
    either : ∀ {Γ Δ c d p q} → Γ ⊢ c ⇒ Δ ∣ p → Γ ⊢ d ⇒ Δ ∣ q → Γ ⊢ either c d ⇒ Δ ∣ (p ⊔ q)
    loop : ∀ {Γ c p} → Γ ⊢ c ⇒ Γ ∣ p → Γ ⊢ loop c ⇒ Γ ∣ (cost Γ ⊔ p)

  -- Running: what is really held before and after, and the most held on the
  -- way. A block may keep any part of what it names, never anything else.
  data Run {n} : Cmd n → Tokens n → Tokens n → ℕ → Set where
    skip : ∀ {σ} → Run skip σ σ (cost σ)
    keep : ∀ {σ t r r′} → r′ ⊆ r → Run (keep t r) σ (σ [ t ]≔ just r′) (cost σ ⊔ cost (σ [ t ]≔ just r′))
    pay  : ∀ {σ t} → Run (pay t) σ (σ [ t ]≔ nothing) (cost σ ⊔ cost (σ [ t ]≔ nothing))
    _then_ : ∀ {c d σ τ υ m k} → Run c σ τ m → Run d τ υ k → Run (c then d) σ υ (m ⊔ k)
    left  : ∀ {c d σ τ m} → Run c σ τ m → Run (either c d) σ τ m
    right : ∀ {c d σ τ m} → Run d σ τ m → Run (either c d) σ τ m
    stop : ∀ {c σ} → Run (loop c) σ σ (cost σ)
    again : ∀ {c σ τ υ m k} → Run c σ τ m → Run (loop c) τ υ k → Run (loop c) σ υ (m ⊔ k)

  -- Every live token really holds part of what was named for it.
  data Fits : ∀ {n} → Tokens n → Tokens n → Set where
    [] : Fits [] []
    none : ∀ {n} {σ Γ : Tokens n} → Fits σ Γ → Fits (nothing ∷ σ) (nothing ∷ Γ)
    some : ∀ {n r′ r} {σ Γ : Tokens n} → r′ ⊆ r → Fits σ Γ → Fits (just r′ ∷ σ) (just r ∷ Γ)

  fits-cost : ∀ {n} {σ Γ : Tokens n} → Fits σ Γ → cost σ ≤ cost Γ
  fits-cost [] = z≤n
  fits-cost (none f) = fits-cost f
  fits-cost (some p f) = +-mono-≤ (size-⊆ p) (fits-cost f)

  fits-keep : ∀ {n} {σ Γ : Tokens n} t {r′ r} → r′ ⊆ r → Fits σ Γ → Fits (σ [ t ]≔ just r′) (Γ [ t ]≔ just r)
  fits-keep zero p (none f) = some p f
  fits-keep zero p (some _ f) = some p f
  fits-keep (suc t) p (none f) = none (fits-keep t p f)
  fits-keep (suc t) p (some q f) = some q (fits-keep t p f)

  fits-pay : ∀ {n} {σ Γ : Tokens n} t → Fits σ Γ → Fits (σ [ t ]≔ nothing) (Γ [ t ]≔ nothing)
  fits-pay zero (none f) = none f
  fits-pay zero (some _ f) = none f
  fits-pay (suc t) (none f) = none (fits-pay t f)
  fits-pay (suc t) (some q f) = some q (fits-pay t f)

  -- An accepted program never holds more than the checker said,
  -- however often its loops run, and holds only what was named.
  within : ∀ {n} {c : Cmd n} {Γ Δ σ τ p m} → Γ ⊢ c ⇒ Δ ∣ p → Run c σ τ m → Fits σ Γ → Fits τ Δ × m ≤ p
  within skip skip f = f , fits-cost f
  within (keep {t = t} _) (keep s) f =
    fits-keep t s f , ⊔-mono-≤ (fits-cost f) (fits-cost (fits-keep t s f))
  within (pay {t = t} _) pay f = fits-pay t f , ⊔-mono-≤ (fits-cost f) (fits-cost (fits-pay t f))
  within (a then b) (x then y) f with within a x f
  ... | g , u with within b y g
  ...   | h , v = h , ⊔-mono-≤ u v
  within (either {p = p} {q} a _) (left x) f with within a x f
  ... | g , u = g , ≤-trans u (m≤m⊔n p q)
  within (either {p = p} {q} _ b) (right y) f with within b y f
  ... | g , u = g , ≤-trans u (m≤n⊔m p q)
  within (loop {Γ} {p = p} _) stop f = f , ≤-trans (fits-cost f) (m≤m⊔n (cost Γ) p)
  within (loop {Γ} {p = p} a) (again x y) f with within a x f
  ... | g , u with within (loop a) y g
  ...   | h , v = h , ⊔-lub (≤-trans u (m≤n⊔m (cost Γ) p)) v

  within-purse : ∀ {n} {c : Cmd n} {Γ Δ σ τ p m B} → Γ ⊢ c ⇒ Δ ∣ p → p ≤ B → Run c σ τ m → Fits σ Γ → m ≤ B
  within-purse a p≤B x f with within a x f
  ... | _ , u = ≤-trans u p≤B

  -- Some run holds exactly that much: keep all that is named, take the
  -- dearer branch, and go round each loop once.
  reached : ∀ {n} {c : Cmd n} {Γ Δ p} → Γ ⊢ c ⇒ Δ ∣ p → Run c Γ Δ p
  reached skip = skip
  reached (keep _) = keep ⊆-refl
  reached (pay _) = pay
  reached (a then b) = reached a then reached b
  reached (either {p = p} {q} a b) with ≤-total p q
  ... | inj₁ p≤q = subst (Run _ _ _) (sym (m≤n⇒m⊔n≡n p≤q)) (right (reached b))
  ... | inj₂ q≤p = subst (Run _ _ _) (sym (m≥n⇒m⊔n≡m q≤p)) (left (reached a))
  reached (loop {Γ} {p = p} a) = subst (Run _ _ _) (⊔-comm p (cost Γ)) (again (reached a) stop)

  empty : ∀ n → Tokens n
  empty n = replicate n nothing

  fits-empty : ∀ n → Fits (empty n) (empty n)
  fits-empty zero = []
  fits-empty (suc n) = none (fits-empty n)

  cost-empty : ∀ n → cost (empty n) ≡ 0
  cost-empty zero = refl
  cost-empty (suc n) = cost-empty n

  -- The books balance: all tokens used up means nothing is still held.
  balanced : ∀ {n} {c : Cmd n} {τ p m} → empty n ⊢ c ⇒ empty n ∣ p → Run c (empty n) τ m → cost τ ≡ 0
  balanced {n} {τ = τ} a x with within a x (fits-empty n)
  ... | f , _ = n≤0⇒n≡0 (subst (cost τ ≤_) (cost-empty n) (fits-cost f))

-- An example: one loop turn keeps a 64-bit value and a sign, then undoes it.
data Item : Set where
  signX valueX valueV : Item

bits : Item → ℕ
bits signX = 1
bits valueX = 64
bits valueV = 64

open Budget Item bits

-- Same bits, different data: the number alone cannot say whose data is kept.
same-bits : size (valueX ∷ []) ≡ size (valueV ∷ [])
same-bits = refl

keptByTick : Receipt
keptByTick = valueV ∷ signX ∷ []

tick : Cmd 1
tick = keep zero keptByTick then pay zero

tick-bound : empty 1 ⊢ loop tick ⇒ empty 1 ∣ 65
tick-bound = loop (keep refl then pay refl)

-- A loop that leaves its token behind has no accepted budget at all.
leaves-token : ∀ {Γ Δ : Tokens 1} {p} → Γ ⊢ loop (keep zero (valueV ∷ [])) ⇒ Δ ∣ p → ⊥
leaves-token {Γ = nothing ∷ []} (loop ())
leaves-token {Γ = just _ ∷ []} (loop (keep ()))

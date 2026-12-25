#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Copyright (c) 2026 Jonathan D.A. Jewell (hyperpolymath)
#
# grade-receipt.sh: the proof receipt of this repository in the estate form,
# verification/receipts/jtv-lang_praxis.deed (PROOF-POLICY §8.5.1, profile
# proof-receipt), written and checked by the estate's shared generator
# (standards scripts/proof-receipt.sh).  This file holds only what is
# jtv-lang's own: where the claim list comes from, and the hooks that name
# each leg's invocation and input set.  The run ledger is the data file
# verification/receipts/runs.ledger.  The generator, the reader, the
# reference digest, the §8.5.3 git checker and the checker-image list are
# fetched below at one standards commit, each checked against its sha256.
#
#   --check   regenerate the receipt and refuse any difference, run the
#             §8.5.3 git checks, check that the ledger only grew against
#             main, and run the pinned reader with its negative control.
#             A stale receipt is refused (RECEIPT_REQUIRE_CURRENT=1)
#   --write   write the receipt from the ledgers and git
#   --run-row PROVER --run URL --commit SHA --checker TEXT --reported TEXT
#             --axioms none|NAME:c|b|debt[,…] [--image NAME@sha256:<64 hex>]
#             print the ledger row of a run that just passed.  --axioms is
#             what the run's own report listed ("none" when it listed none)
#   --record ROWS
#             check those rows against the tree, write the receipt they
#             give, and append them to the ledger file
#   --inputs PROVER, --digest PROVER, --trusted-base
#             print one leg's input set, its digest, or the trusted base
#
# What is typed and what is derived.  The claim list is not typed here: it
# is read from verification/ledger/theorems.json, the record the JSON
# receipts and verification/ledger/PWG.adoc are also derived from, so the
# two receipt forms cannot name different claims.  Each ledger row is
# printed by --run-row inside the CI run it describes.  Stale and
# superseded states, every digest and every grade are derived.
#
# Status (ADR-0021): this script and the ledger file are in place; the
# receipt itself is written once a run on main has printed its rows.
# Until then the JSON receipts and `jtv-proof-ledger check` are the gate.
#
# Needs: git, jq, sha256sum, curl; bun for --check (the reader).
# The receipt_* hooks below are called by the sourced generator, not here.
# shellcheck disable=SC2317
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
export LC_ALL=C.UTF-8

# ── The pinned standard ───────────────────────────────────────────────────────
# c5df5f9 is the first standards commit whose generator lists axioms per
# claim, refuses a Lean leg without lake-manifest.json, and can refuse a
# stale receipt (standards pull request 1899).
RECEIPT_STANDARDS_COMMIT=c5df5f99138ab6b66f44f8ef571047703a35567e
RECEIPT_STD=_build/standards
standards_raw="https://raw.githubusercontent.com/metadatastician/standards/$RECEIPT_STANDARDS_COMMIT"
pinned_files=(
  "scripts/proof-receipt.sh:c1d0564c81e033d6f5b4bda0ba2d440685b1a10985b7367e4cecb9ae6ef6a33b"
  "1-formats/deed/tools/deed_lint.js:2ef1cb745bc10fce94e766da1d89d86ca2fd105f6d478fa76e5dad3e7ae6e4f2"
  "scripts/proof-inputs-sha256.sh:dfc6dde01a3a79df638eebe4cad0eae584d8f17280077e149174c0667e9508f4"
  "scripts/check-proof-receipt.sh:f18d798a32bfb0ab65d0935752c000b4464776c459a4ec05bf0284d28475107a"
  "3-practice/proof-checker-images.json:7ed480d915b8c135bd4cfbed048e546d83e6d93ff2275c4a2c0580e555d6ff7f"
)
fetch_standard() {
  local pair rel sha f
  for pair in "${pinned_files[@]}"; do
    rel="${pair%%:*}"; sha="${pair#*:}"; f="$RECEIPT_STD/$rel"
    if [ ! -f "$f" ] || ! printf '%s  %s\n' "$sha" "$f" | sha256sum -c --quiet - 2>/dev/null; then
      mkdir -p "$(dirname "$f")"
      curl --proto '=https' --tlsv1.2 -sSfL -o "$f" "$standards_raw/$rel"
    fi
    printf '%s  %s\n' "$sha" "$f" | sha256sum -c --quiet - \
      || { printf 'ERROR: %s does not match its pinned sha256\n' "$f" >&2; exit 1; }
  done
}
fetch_standard

RECEIPT_OUT=verification/receipts/jtv-lang_praxis.deed
RECEIPT_REPOSITORY=hyperpolymath/jtv-lang
RECEIPT_DEFAULT_BRANCH=main
RECEIPT_CANONICAL_NAME=jtv-lang-proof-receipt
RECEIPT_SCRIPT=scripts/grade-receipt.sh
# The run ledger is a data file, append-only (see its header).
RECEIPT_LEDGER=verification/receipts/runs.ledger
# A change to a proof cannot merge before its leg has run again: the same
# rule as `jtv-proof-ledger check --require-current` (owner, 2026-12-24).
RECEIPT_REQUIRE_CURRENT=1
records=verification/ledger/theorems.json

# ── The claim list ────────────────────────────────────────────────────────────
# id | §5 token of the Agda proof | kind | Rocq route | Rocq §2.2 state |
# Lean route | Lean state | Rocq reason | Lean reason, one claim a line, from
# the theorem records.  A record with no Agda proof is `open` and ungraded.
# No Rocq development exists, so every Rocq leg is unavailable.
receipt_claims() {
  jq -r '.theorems[] |
    [ .id, (if .agda then "proven" else "open" end), "theorem",
      "unavailable", "",
      (.lean.route // "unavailable"),
      (if (.lean.route // "unavailable") == "unavailable" then "" else .lean.state end),
      "no Rocq development exists",
      (if (.lean.route // "unavailable") == "unavailable"
       then "no Lean development of this theorem" else "" end)
    ] | join("|")' "$records"
}

receipt_echoes() { :; }
receipt_header() {
  cat <<'HDR'
;; SPDX-License-Identifier: CC-BY-SA-4.0
;; Copyright (c) 2026 Jonathan D.A. Jewell (hyperpolymath)
;; The proof receipt of jtv-lang (PROOF-POLICY §8.5.1).
;; GENERATED by scripts/grade-receipt.sh with the shared standards generator:
;; regenerate with --write, check with --check.  Each (receipt …) is a row of
;; the run ledger verification/receipts/runs.ledger, printed inside the CI
;; run it describes; every digest is computed from git objects.  The grade
;; is derived, and the pinned reader refuses a :pwg its legs do not support.
;; Human record: verification/PROOF-STATUS.adoc.
HDR
}
# The prover primitives the six Agda modules rest on, each bound by its
# BUILTIN pragma: the universe levels, and Char and String (variable names).
receipt_trusted_base() {
  cat <<'TB'
Agda.Builtin.Char|Char|BUILTIN CHAR
Agda.Builtin.String|String|BUILTIN STRING
Agda.Primitive|Level|BUILTIN LEVEL
Agda.Primitive|lzero|BUILTIN LEVELZERO
Agda.Primitive|lsuc|BUILTIN LEVELSUC
Agda.Primitive|_⊔_|BUILTIN LEVELMAX
TB
}
receipt_invocation() {
  case "$1" in
    agda) printf '%s\n' 'agda --safe --without-K --cubical-compatible --warning=noUnsupportedIndexedMatch --library-file <tmp> --no-default-libraries <module>.agda for each module (theory/agda/check.sh)' ;;
    lean) printf '%s\n' 'lake build in jtv_proofs, then #print axioms for each recorded theorem (jtv-proof-ledger receipt lean)' ;;
    *) receipt_die "no $1 leg" ;;
  esac
}
# §8.5.1 input sets, from the tree.
#  agda: the modules of theory/agda/src, the library file that names the
#        standard-library dependency, and check.sh, the gate that holds the
#        flags and the hole and postulate scans.
#  lean: the .lean files of jtv_proofs (the lakefile among them), the
#        toolchain file and the Lake manifest, which §8.5.1 makes a pinned
#        input.  The same set as jtv-proof-ledger's Lean receipt.
receipt_inputs() {
  case "$1" in
    agda) git ls-files -- 'theory/agda/src/*.agda'
          printf '%s\n' theory/agda/jtv-theory.agda-lib theory/agda/check.sh ;;
    lean) git ls-files -- ':(glob)jtv_proofs/*.lean' jtv_proofs/lean-toolchain jtv_proofs/lake-manifest.json ;;
    rocq) : ;;
    *) receipt_die "unknown prover: $1" ;;
  esac
}
# The claim ids the derived ledger grades (verification/ledger/PWG.adoc).
receipt_status_ids() { sed -n 's/^|\*\([A-Za-z0-9_-]*\)\* +$/\1/p' verification/ledger/PWG.adoc; }
# The claims with a recheck leg the theorem records give as RECONCILED.
receipt_recorded_legs() {
  jq -r '.theorems[] | select((.lean.state // "") == "RECONCILED" or (.rocq.state // "") == "RECONCILED") | .id' "$records"
}

. "$RECEIPT_STD/scripts/proof-receipt.sh"
# With no argument, check: the shared generator would write, and a bare
# run should never replace the receipt.
if [ "$#" -eq 0 ]; then set -- --check; fi
receipt_main "$@"

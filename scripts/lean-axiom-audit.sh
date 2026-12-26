#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Copyright (c) 2026 Jonathan D.A. Jewell (hyperpolymath)
#
# No theorem written in jtv_proofs rests on an axiom.  (Owner decision
# 2026-12-26: probe every Lean theorem, not only the ones the ledger records,
# and refuse a new axiom.)
#
#   scripts/lean-axiom-audit.sh
#
# Needs `lake` on PATH and a finished `lake build` in jtv_proofs.
#
# The audit (jtv_proofs/audit/AllAxioms.lean) asks Lean for the axioms of every
# theorem the project's modules declare.  This script fails if a theorem
# written in the project depends on one, and names it.
#
# Theorems Lean generates itself (`C.injEq` for a constructor `C`) are counted
# and printed, not refused: Lean 4.12 proves them through `propext`, and no
# proof here can change that.  Nothing in the project cites them.
#
# Avoiding an axiom means avoiding `simp`, `simp_all`, `omega`, `split` and
# most of core's `Int` and `List` lemmas: jtv_proofs/JtvGround.lean has the
# arithmetic the project needs, proved by cases.
set -euo pipefail
cd "$(dirname "$0")/../jtv_proofs"
[ "$#" -eq 0 ] || { echo "usage: $0" >&2; exit 2; }

out="$(mktemp)"; trap 'rm -f "$out"' EXIT
if ! lake env lean audit/AllAxioms.lean > "$out" 2>&1; then
  cat "$out" >&2
  echo "ERROR: the axiom audit did not run" >&2
  exit 1
fi
total_line="$(grep -E '^TOTAL theorems [0-9]+; on an axiom: written [0-9]+, generated [0-9]+$' "$out" || true)"
if [ -z "$total_line" ] || [ "$(grep -cvE '^(written|generated)	|^TOTAL ' "$out")" -ne 0 ]; then
  cat "$out" >&2
  echo "ERROR: the axiom audit printed something this script does not know" >&2
  exit 1
fi
echo "$total_line"
written="$(grep -cE '^written	' "$out" || true)"
if [ "$written" -ne 0 ]; then
  echo "ERROR: $written theorem(s) written in jtv_proofs rest on an axiom (module, theorem, axioms):" >&2
  grep -E '^written	' "$out" | cut -f2- >&2
  exit 1
fi
echo "PASS: no theorem written in jtv_proofs rests on an axiom"

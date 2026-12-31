// SPDX-License-Identifier: MPL-2.0
//
// The generated programs shared by `reverse_gate_soundness.rs` and
// `typestate_tokens_experiment.rs`: `x` goes through a token-bound block, an
// optional conditional `reverse tok`, `abandon tok` or second block under the
// same token name, an optional reassignment and an optional unconditional
// `reverse tok` or `abandon tok`, and ends with a tokenless reverse step.
// Each entry is the program without its last step, and the whole program.

pub fn programs() -> Vec<(String, String)> {
    // A Float start matters: a Float step is undone from a snapshot, which
    // brings the old carrier back whatever `x` holds by then.
    let inits = ["x = 1", "x = 1/2", "x = 0.5"];
    let operands = ["1", "1/2", "0.5"];
    let mut blocks: Vec<String> = Vec::new();
    for k in operands {
        blocks.push(format!("  x += {k}\n"));
        blocks.push(format!("  x += 1\n  x += {k}\n"));
        blocks.push(format!("  x -= {k}\n"));
        for v in ["7", "2.5", "2/3"] {
            blocks.push(format!("  if x == 1 {{\n    x = {v}\n  }}\n  x += {k}\n"));
            // The same branch with an `else` that sets an Int: a checker that
            // looks only at the net effect of the `if` misses the change.
            blocks.push(format!(
                "  if x == 1 {{\n    x = {v}\n  }} else {{\n    x = 1\n  }}\n  x += {k}\n"
            ));
            blocks.push(format!(
                "  if x == 2 {{\n    x = 1\n  }} else {{\n    x = {v}\n  }}\n  x += {k}\n"
            ));
        }
    }
    let between = ["", "x = 5\n", "x = 2/3\n", "x = 2.5\n"];
    // `c` is 0 in every program, so a statement under `c == 0` runs and one
    // under `c == 1` does not. The checker cannot tell them apart, so a token
    // it has seen reversed or abandoned in a branch may still be live.
    let conditional = [
        "",
        "if c == 0 {\n  reverse tok\n}\n",
        "if c == 1 {\n  reverse tok\n}\n",
        "if c == 0 {\n  abandon tok\n}\n",
        "if c == 1 {\n  abandon tok\n}\n",
        // A second block under the same token name, in a branch. `x += x`
        // keeps whatever carrier `x` has, so the branch itself changes no
        // type (that would be hole H28, not a token question). Where the
        // branch does not run, the first token is still the live one.
        "if c == 0 {\n  reversible {\n    x += x\n  } -> tok\n}\n",
        "if c == 1 {\n  reversible {\n    x += x\n  } -> tok\n}\n",
        // The same with the token settled on both sides, as ADR-0023 D5 asks.
        "if c == 0 {\n  reverse tok\n} else {\n  abandon tok\n}\n",
        "if c == 1 {\n  reverse tok\n} else {\n  abandon tok\n}\n",
        "if c == 0 {\n  abandon tok\n  reversible {\n    x += x\n  } -> tok\n}\n",
        "if c == 1 {\n  abandon tok\n  reversible {\n    x += x\n  } -> tok\n}\n",
        "if c == 0 {\n  reverse tok\n  reversible {\n    x += x\n  } -> tok\n}\n",
        "if c == 1 {\n  reverse tok\n  reversible {\n    x += x\n  } -> tok\n}\n",
    ];
    let unconditional = ["", "reverse tok\n", "abandon tok\n"];
    let finals = ["1", "1/2"];

    let mut out = Vec::new();
    for init in inits {
        for block in &blocks {
            for first in conditional {
                for mid in between {
                    for last in unconditional {
                        for k in finals {
                            let prefix = format!(
                                "c = 0\n{init}\nreversible {{\n{block}}} -> tok\n\
                                 {first}{mid}{last}"
                            );
                            let full = format!("{prefix}reverse {{\n  x += {k}\n}}\n");
                            out.push((prefix, full));
                        }
                    }
                }
            }
        }
    }
    out
}

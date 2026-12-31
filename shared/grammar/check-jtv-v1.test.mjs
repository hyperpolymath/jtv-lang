// SPDX-License-Identifier: MPL-2.0
// Mutant tests for check-jtv-v1.mjs. Run: node check-jtv-v1.test.mjs
import { checkAbnf, checkProgram } from "./check-jtv-v1.mjs";
import { readFileSync } from "node:fs";
let pass = 0, fail = 0;
const ok = (name, src) => { try { checkProgram(src); pass++; } catch (e) { fail++; console.log(`FAIL ok/${name}: ${e.message}`); } };
const bad = (name, src) => { try { checkProgram(src); fail++; console.log(`FAIL bad/${name}: accepted`); } catch { pass++; } };

const abnf = readFileSync(new URL("./jtv-v1.abnf", import.meta.url), "utf8");
const r = checkAbnf(abnf);
if (r.errors.length === 0 && r.rules === r.reachable) pass++; else { fail++; console.log("ABNF self-check", r); }
// Mutant ABNF: undefined reference and unreachable rule must be caught.
if (checkAbnf("program = missing-rule\norphan = \"x\"\n").errors.length >= 2) pass++; else fail++;

ok("total-call", "fn add(a: Int, b: Int): Int @total { return a + b } x = add(1, 2)");
ok("condition", "x = 1 if x == 1 { print(x) } else { print(0) }");
ok("string", 'print("hello\\nworld")');
ok("rational", "x = 3/4");
ok("range", "for i in 1..10 { print(i) }");
ok("list-tuple", "x = [1, 2] y = (1, 2)");
ok("logical", "x = 1 if x == 1 && x < 2 || x > 5 { print(x) }");
ok("comment", "// hi\n/* block */ x = 1");
ok("hex-binary-symbolic", "x = 0xFF y = 0b101 z = #pi");

ok("exponent-sign", "x = 1.5e-3");

// ADR-0025: no minus operator and no negative literal, in any position.
bad("negative-literal", "x = -2");
bad("add-negative", "x = 14 + -2");
bad("negated-name", "y = 2 x = 14 + -y");
bad("binary-minus", "x = 14 - 2");
bad("negative-float", "x = -1.5");
bad("negative-denominator", "x = 3/-4");

bad("keyword-ident", "if = 3");
bad("impure-call", "fn f(): Int { return 1 } x = f()");
bad("unknown-call", "x = nosuch(1)");
bad("rational-zero", "x = 3/0");
bad("bad-escape", 'print("bad\\q")');
bad("unterminated-string", 'print("oops)');
bad("duplicate-fn", "fn f(): Int @total { return 1 } fn f(): Int @total { return 2 }");
bad("module-deferred", "module Geometry { }");
bad("import-deferred", "import Math");
bad("function-type-deferred", "fn g(f: Fn(Int) -> Int): Int { return 1 }");
bad("reverse-deferred", "reverse { x = 1 }");
bad("chained-comparison", "x = 1 if x < 2 < 3 { print(x) }");
bad("data-if", "x = if 1 { 2 }");
bad("trailing-comma", "x = [1, 2,]");

console.log(`tests: pass=${pass} fail=${fail}`);
process.exit(fail ? 1 : 0);

// SPDX-License-Identifier: MPL-2.0
// Functional checker for frozen JtV v1 (shared/grammar/jtv-v1.abnf).
// Two jobs: (1) ABNF self-check: every referenced rule defined, every
// defined rule reachable from program, no duplicate definitions.
// (2) Parse a JtV v1 program and enforce checker rules grammar cannot:
// reserved words are not identifiers, Data calls only to @total named
// functions, rational denominator nonzero, no duplicate fn definitions.
// Usage: node check-jtv-v1.mjs [--abnf jtv-v1.abnf] [program.jtv ...]
// Exit 0 = all pass, 1 = any failure. No dependencies.
import { readFileSync } from "node:fs";

export const RESERVED = new Set(["fn","if","else","while","for","in","return","print","module","import","as","Fn","reverse"]);
const TYPES = new Set(["Int","Float","Rational","Complex","Hex","Binary","Symbolic","Bool","String","List"]);

export function checkAbnf(text) {
  const errors = [], defined = new Map();
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.replace(/;.*$/, "");
    const m = line.match(/^([A-Za-z][A-Za-z0-9-]*)\s*=/);
    if (m) { if (defined.has(m[1])) errors.push(`duplicate rule ${m[1]}`); defined.set(m[1], line); }
    else if (line.trim() && defined.size) { const k=[...defined.keys()].at(-1); defined.set(k, defined.get(k)+" "+line); }
  }
  const core = new Set(["ALPHA","DIGIT","HEXDIG","DQUOTE","WSP","CR","LF","CRLF"]);
  const refs = new Map();
  for (const [name, body] of defined) {
    const rs = [...new Set([...body.replace(/%s"[^"]*"|"[^"]*"|%x[0-9A-Fa-f]+(?:-[0-9A-Fa-f]+)?/g,"").matchAll(/\b([A-Za-z][A-Za-z0-9-]*)\b/g)].map(x=>x[1])
      .filter(r => r !== name && !core.has(r)))];
    refs.set(name, rs);
    for (const r of rs) if (!defined.has(r)) errors.push(`${name} references undefined ${r}`);
  }
  const seen = new Set(), stack = ["program"];
  while (stack.length) { const n = stack.pop(); if (seen.has(n)) continue; seen.add(n); stack.push(...(refs.get(n) ?? [])); }
  for (const n of defined.keys()) if (!seen.has(n)) errors.push(`unreachable rule ${n}`);
  return { errors, rules: defined.size, reachable: seen.size };
}

// --- Tokeniser (maximal munch) ---
export function tokenise(src) {
  const toks = []; let i = 0;
  const err = m => { throw new Error(`${m} at offset ${i}`); };
  while (i < src.length) {
    const c = src[i];
    if (/\s/.test(c)) { i++; continue; }
    if (src.startsWith("//", i)) { while (i < src.length && src[i] !== "\n") i++; continue; }
    if (src.startsWith("/*", i)) { const e = src.indexOf("*/", i+2); if (e < 0) err("unterminated block comment"); i = e+2; continue; }
    if (c === '"') {
      let j = i+1, ok = false;
      while (j < src.length) { const d = src[j];
        if (d === '"') { ok = true; break; }
        if (d === "\\") { if (!"ntr\"\\".includes(src[j+1] ?? "")) err("bad escape"); j += 2; continue; }
        const cp = d.codePointAt(0);
        if (cp < 0x20 || (cp >= 0x7f && cp <= 0x9f) || (cp >= 0xd800 && cp <= 0xdfff)) err("raw control in string");
        j++; }
      if (!ok) err("unterminated string");
      toks.push({ t:"string", v:src.slice(i,j+1) }); i = j+1; continue;
    }
    let m;
    if ((m = src.slice(i).match(/^@total\b/))) { toks.push({t:"@total",v:m[0]}); i+=m[0].length; continue; }
    if ((m = src.slice(i).match(/^#[A-Za-z][A-Za-z0-9_]*/))) { toks.push({t:"number",v:m[0]}); i+=m[0].length; continue; }
    if ((m = src.slice(i).match(/^0x[0-9A-Fa-f]+/))) { toks.push({t:"number",v:m[0]}); i+=m[0].length; continue; }
    if ((m = src.slice(i).match(/^0b[01]+/))) { toks.push({t:"number",v:m[0]}); i+=m[0].length; continue; }
    if ((m = src.slice(i).match(/^\d+\.\d+(?:[eE][+-]?\d+)?/))) { toks.push({t:"number",v:m[0]}); i+=m[0].length; continue; }
    if ((m = src.slice(i).match(/^\d+\/\d+/))) { // rational, no spaces per grammar
      if (/\/0+$/.test(m[0])) err("rational denominator zero");
      toks.push({t:"number",v:m[0]}); i+=m[0].length; continue; }
    if ((m = src.slice(i).match(/^\d+/))) { toks.push({t:"number",v:m[0]}); i+=m[0].length; continue; }
    if ((m = src.slice(i).match(/^[A-Za-z][A-Za-z0-9_]*/))) { toks.push({t:"ident",v:m[0]}); i+=m[0].length; continue; }
    const two = src.slice(i,i+2);
    if (["==","!=","<=",">=","&&","||","..","->"].includes(two)) { toks.push({t:two,v:two}); i+=2; continue; }
    if ("{}()[],:=<>+!".includes(c)) { toks.push({t:c,v:c}); i++; continue; }
    if (c === "-") err("no minus sign or negative number in purist JtV (ADR-0025)");
    err(`unexpected character ${JSON.stringify(c)}`);
  }
  toks.push({t:"EOF",v:""}); return toks;
}

// --- Recursive-descent parser for frozen v1 + checker rules ---
export function checkProgram(src) {
  const toks = tokenise(src); let p = 0;
  const fns = new Map(), calls = [];
  const peek = () => toks[p], next = () => toks[p++];
  const err = m => { throw new Error(`${m} near ${JSON.stringify(peek().v)}`); };
  const expect = t => { if (peek().t !== t) err(`expected ${t}`); return next(); };
  const ident = () => { const t = expect("ident"); if (RESERVED.has(t.v)) err(`reserved word ${t.v} as identifier`); return t.v; };
  const kw = w => peek().t === "ident" && peek().v === w;

  function dataExpr() { term(); while (peek().t === "+") { next(); term(); } }
  function term() { factor(); }
  function factor() {
    const t = peek();
    if (t.t === "number" || t.t === "string") { next();
      if (peek().t === "ident" && peek().v === "i") next(); // complex suffix
      return; }
    if (t.t === "!") { next(); factor(); return; }
    if (t.t === "(") { next(); dataExpr();
      if (peek().t === ",") { while (peek().t === ",") { next(); dataExpr(); } }
      expect(")"); return; }
    if (t.t === "[") { next(); if (peek().t !== "]") { dataExpr(); while (peek().t === ",") { next(); dataExpr(); } } expect("]"); return; }
    if (t.t === "ident") { const name = ident();
      if (peek().t === "(") { next(); calls.push(name);
        if (peek().t !== ")") { dataExpr(); while (peek().t === ",") { next(); dataExpr(); } }
        expect(")"); }
      return; }
    err("expected data expression");
  }
  function comparison() { if (peek().t === "!") next(); dataExpr();
    if (["==","!=","<=",">=","<",">"].includes(peek().t)) { next(); dataExpr(); } }
  function controlExpr() { comparison(); while (peek().t === "&&" || peek().t === "||") { next(); comparison(); } }
  function typeAnn() { const t = expect("ident");
    if (!TYPES.has(t.v)) err(`unknown type ${t.v}`);
    if (t.v === "List") { expect("<"); typeAnn(); expect(">"); } }
  function block() { expect("{"); while (peek().t !== "}") { if (peek().t === "EOF") err("unterminated block"); controlStmt(); } expect("}"); }
  function controlStmt() {
    if (kw("if")) { next(); controlExpr(); block(); if (kw("else")) { next(); block(); } return; }
    if (kw("while")) { next(); controlExpr(); block(); return; }
    if (kw("for")) { next(); ident(); if (!kw("in")) err("expected in"); next();
      dataExpr(); expect(".."); dataExpr(); if (peek().t === "..") { next(); dataExpr(); } block(); return; }
    if (kw("return")) { next(); if (peek().t !== "}" && peek().t !== "EOF") dataExpr(); return; }
    if (kw("print")) { next(); expect("("); dataExpr(); while (peek().t === ",") { next(); dataExpr(); } expect(")"); return; }
    if (peek().t === "{") { block(); return; }
    ident(); expect("="); controlExpr();
  }
  while (peek().t !== "EOF") {
    if (kw("fn")) { next(); const name = ident(); expect("(");
      if (peek().t !== ")") { ident(); if (peek().t === ":") { next(); typeAnn(); }
        while (peek().t === ",") { next(); ident(); if (peek().t === ":") { next(); typeAnn(); } } }
      expect(")");
      if (peek().t === ":") { next(); typeAnn(); }
      const total = peek().t === "@total"; if (total) next();
      if (fns.has(name)) err(`duplicate function ${name}`);
      fns.set(name, total); block();
    } else controlStmt();
  }
  for (const c of calls) if (!fns.get(c)) throw new Error(`Data call to non-@total or unknown function ${c}`);
  return { functions: fns.size, calls: calls.length };
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const args = process.argv.slice(2); let abnf = null; const files = [];
  for (let i = 0; i < args.length; i++) args[i] === "--abnf" ? abnf = args[++i] : files.push(args[i]);
  let fail = 0;
  if (abnf) { const r = checkAbnf(readFileSync(abnf, "utf8"));
    console.log(`ABNF ${abnf}: rules=${r.rules} reachable=${r.reachable} errors=${r.errors.length}`);
    r.errors.forEach(e => console.log("  " + e)); if (r.errors.length) fail = 1; }
  for (const f of files) { try { const r = checkProgram(readFileSync(f, "utf8"));
      console.log(`OK ${f}: functions=${r.functions} calls=${r.calls}`); }
    catch (e) { console.log(`FAIL ${f}: ${e.message}`); fail = 1; } }
  process.exit(fail);
}

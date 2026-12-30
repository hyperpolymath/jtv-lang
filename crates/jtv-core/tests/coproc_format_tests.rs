// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 JtV Contributors
//
// `jtv fmt` and the pretty-printer must print `extern coproc` blocks in full.
// They once printed `{ /* N item(s) */ }`, so `jtv fmt --write` deleted code.

use jtv_core::formatter::format_code;
use jtv_core::parser::parse_program;
use jtv_core::pretty::pretty_print;

const PROGRAMS: &[&str] = &[
    // The program from the bug report.
    "extern coproc g {\n  intrinsic sense(): Int;\n}\nx = 1\n",
    "extern coproc empty {}",
    // Every purity marker, on both kinds of item.
    "extern coproc g {
        intrinsic a(): Int;
        @pure intrinsic b(x: Int): Float;
        @total intrinsic c(x, y: Bool): String;
        insn d(): Int;
        @pure insn e(x: Hex): Binary;
        @total insn f(x: Int, y): Complex;
    }",
    // Encodings: absent, present, empty, with escapes, and comment-like.
    r#"extern coproc g {
        insn a(x: Int): Int;
        insn b(x: Int): Int encoding ".insn r 0x0B, 0, 0, %0, %1, x0";
        @total insn c(): Int encoding "";
        insn d(): Int encoding "a \"q\" \\ \n\t\r z";
        insn e(): Int encoding "/* 1 item(s) */ // {};";
    }"#,
    // Compound types in parameters and return types.
    "extern coproc g {
        intrinsic a(x: List<List<Int>>, y: (Int, Rational)): (Symbolic, List<Bool>);
        insn b(f: @echo(Safe) @epi(Partial) Fn(Int, Int) -> Int): Fn() -> Int;
    }",
    // Several blocks among other top-level items.
    "import Math
    extern coproc g { intrinsic a(): Int; }
    extern coproc h { insn b(): Int encoding \"nop\"; }
    @pure fn f(x: Int): Int { return x + 1 }
    y = f(2)",
];

fn assert_round_trips(print: impl Fn(&str) -> String) {
    for source in PROGRAMS {
        let ast = parse_program(source).expect("source should parse");
        let once = print(source);
        let reparsed = parse_program(&once)
            .unwrap_or_else(|e| panic!("output should parse ({e:?}). Printed:\n{once}"));
        assert_eq!(ast, reparsed, "AST changed. Printed:\n{once}");
        assert_eq!(once, print(&once), "printing twice changed the text");
    }
}

#[test]
fn formatter_keeps_extern_coproc_items() {
    assert_round_trips(|source| format_code(source).expect("should format"));
}

#[test]
fn pretty_printer_keeps_extern_coproc_items() {
    assert_round_trips(|source| pretty_print(&parse_program(source).expect("should parse")));
}

#[test]
fn formatter_prints_every_part_of_an_item() {
    let source = r#"extern coproc g{intrinsic sense():Int;
        @total insn mac(a:Int,b):List<Int> encoding ".insn r 0x0B";}"#;
    assert_eq!(
        format_code(source).unwrap(),
        r#"extern coproc g {
    @pure intrinsic sense(): Int;
    @total insn mac(a: Int, b): List<Int> encoding ".insn r 0x0B";
}
"#
    );
}

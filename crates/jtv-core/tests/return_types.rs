// SPDX-License-Identifier: MPL-2.0
//
// A declared return type is true of the value a call returns (hole H29).
//
// The interpreter hands a returned value to the caller unchanged, binds
// arguments unchanged, and yields `()` when a body just ends. A declared
// return type is therefore true only if the checker makes it so. The rules are
// stated and proved in `theory/agda/src/Jtv/ReturnType.agda`; these tests pin
// the checker to them and compare its verdicts with what the interpreter does.
//
// Each rule has three parts: the program the checker used to accept, what the
// interpreter returns for it (a value that is not of the declared type), and
// the checker now refusing it. The last test generates small programs and
// checks every one the checker accepts against the interpreter.
//
// Scope. The generated programs call with literal arguments; variables as
// arguments, with the types top-level code gives them, are in
// `typestate_tokens.rs`.
// The interpreter is run without the checker here, which is how the tests
// can show what a refused program would have done.

use jtv_core::typechecker::Type;
use jtv_core::{number::Value, parser::parse_program, Interpreter, JtvError, TypeChecker};

fn check(src: &str) -> Result<(), JtvError> {
    let program = parse_program(src).unwrap_or_else(|e| panic!("does not parse: {e}\n{src}"));
    TypeChecker::new().check_program(&program)
}

/// The value of `r` after running `src` without checking it, or `None` if the
/// run fails.
fn run_r(src: &str) -> Option<Value> {
    let program = parse_program(src).unwrap_or_else(|e| panic!("does not parse: {e}\n{src}"));
    let mut interp = Interpreter::new();
    interp.run(&program).ok()?;
    interp
        .get_variables()
        .into_iter()
        .find(|(name, _)| name == "r")
        .map(|(_, value)| value)
}

/// The checker's type for a run-time value, or `None` for a value that is not
/// a number or `()`.
fn type_of(value: &Value) -> Option<Type> {
    Some(match value {
        Value::Int(_) => Type::Int,
        Value::Float(_) => Type::Float,
        Value::Rational(_) => Type::Rational,
        Value::Complex(_) => Type::Complex,
        Value::Hex(_) => Type::Hex,
        Value::Binary(_) => Type::Binary,
        Value::Symbolic(_) => Type::Symbolic,
        Value::Unit => Type::Unit,
        _ => return None,
    })
}

fn refused(src: &str) {
    match check(src) {
        Err(JtvError::TypeError(_)) => {}
        other => panic!("expected a type error, got {other:?}\n{src}"),
    }
}

/// `src` is refused, and running it anyway leaves `r` with a value that is not
/// of the type its function declares.
fn refused_and_would_return(src: &str, declared: Type, actual: Type) {
    refused(src);
    let value = run_r(src).unwrap_or_else(|| panic!("does not run:\n{src}"));
    assert_eq!(type_of(&value), Some(actual.clone()), "{src}");
    assert_ne!(actual, declared, "the example must show a wrong type");
}

/// `src` is accepted, and `r` has the declared type.
fn accepted_and_returns(src: &str, declared: Type) {
    check(src).unwrap_or_else(|e| panic!("refused: {e:?}\n{src}"));
    let value = run_r(src).unwrap_or_else(|| panic!("does not run:\n{src}"));
    assert_eq!(type_of(&value), Some(declared), "{src}");
}

// Rule 1 (`s-return`): a returned expression has exactly the declared type.
#[test]
fn a_returned_value_has_exactly_the_declared_type() {
    // The reported case.
    refused_and_would_return(
        "@pure fn half(): Int {\n  return 0.5\n}\nr = half()\n",
        Type::Int,
        Type::Float,
    );
    accepted_and_returns(
        "@pure fn half(): Float {\n  return 0.5\n}\nr = half()\n",
        Type::Float,
    );
    // No widening: an Int stays an Int when Float is declared.
    refused_and_would_return(
        "@pure fn m(x: Int): Float {\n  return x\n}\nr = m(1)\n",
        Type::Float,
        Type::Int,
    );
    // A sum is typed by the carrier it produces.
    accepted_and_returns(
        "@pure fn m(x: Int): Float {\n  return x + 0.5\n}\nr = m(1)\n",
        Type::Float,
    );
}

// A function with no declared return type is called for its effect: a call to
// it is typed `()`, so it may not return a value.
#[test]
fn a_function_without_a_return_type_returns_no_value() {
    refused_and_would_return(
        "@pure fn h(x: Int) {\n  return x\n}\nr = h(1)\n",
        Type::Unit,
        Type::Int,
    );
    accepted_and_returns("@pure fn h(x: Int) {\n  y = x\n}\nr = h(1)\n", Type::Unit);
}

// Rule 2 (`Returns`, `no-fall`): a body that declares a value returns on every
// path. A body that just ends yields `()`.
#[test]
fn a_function_that_declares_a_value_returns_on_every_path() {
    refused_and_would_return(
        "@pure fn g(c: Int): Int {\n  if c == 1 {\n    return 1\n  }\n}\nr = g(0)\n",
        Type::Int,
        Type::Unit,
    );
    refused("@pure fn g(c: Int): Int {\n  while c == 1 {\n    return 1\n  }\n}\nr = g(0)\n");
    accepted_and_returns(
        "@pure fn g(c: Int): Int {\n  if c == 1 {\n    return 1\n  } else {\n    return 2\n  }\n}\nr = g(0)\n",
        Type::Int,
    );
    accepted_and_returns(
        "@pure fn g(c: Int): Int {\n  if c == 1 {\n    return 1\n  }\n  return 2\n}\nr = g(0)\n",
        Type::Int,
    );
}

// Rule 3 (`Fits`): an argument has exactly the type of its parameter, unless
// the parameter is untyped. Arguments are bound unchanged.
#[test]
fn an_argument_has_exactly_the_type_of_its_parameter() {
    refused_and_would_return(
        "@pure fn f(x: Float): Float {\n  return x\n}\nr = f(1)\n",
        Type::Float,
        Type::Int,
    );
    accepted_and_returns(
        "@pure fn f(x: Float): Float {\n  return x\n}\nr = f(1.5)\n",
        Type::Float,
    );
    // An untyped parameter takes any argument.
    check("@pure fn show(x) {\n  y = x\n}\nr = show(1)\ns = show(0.5)\n")
        .expect("untyped parameter");
}

// Rule 4 (`t-addˡ`, `t-addʳ`): the type of an untyped parameter is not known,
// and neither is the type of a sum with it.
#[test]
fn an_unknown_type_stays_unknown() {
    refused_and_would_return(
        "@pure fn k(x): Int {\n  return x\n}\nr = k(0.5)\n",
        Type::Int,
        Type::Float,
    );
    refused_and_would_return(
        "@pure fn k(x): Int {\n  return x + 1\n}\nr = k(0.5)\n",
        Type::Int,
        Type::Float,
    );
    assert_eq!(Type::Any.add_result(&Type::Int), Some(Type::Any));
    assert_eq!(Type::Float.add_result(&Type::Any), Some(Type::Any));
}

// Rule 5 (`_≼_`, `s-if`, `s-while`): after a branch or a loop a variable keeps
// a type only if every path gives it that type.
#[test]
fn paths_through_a_function_body_are_joined() {
    // The branch does not run for `c = 0`, so `x` is still the Int.
    refused_and_would_return(
        "@pure fn f(x: Int, c: Int): Float {\n  if c == 1 {\n    x = 0.5\n  }\n  return x\n}\nr = f(1, 0)\n",
        Type::Float,
        Type::Int,
    );
    // And it does run for `c = 1`, so `x` is not an Int either.
    refused_and_would_return(
        "@pure fn f(x: Int, c: Int): Int {\n  if c == 1 {\n    x = 0.5\n  }\n  return x\n}\nr = f(1, 1)\n",
        Type::Int,
        Type::Float,
    );
    // The loop body does not run for `c = 0`.
    refused_and_would_return(
        "@pure fn f(x: Int, c: Int): Float {\n  while c == 1 {\n    x = 0.5\n    c = 0\n  }\n  return x\n}\nr = f(1, 0)\n",
        Type::Float,
        Type::Int,
    );
    refused_and_would_return(
        "@pure fn f(x: Int, c: Int): Float {\n  for i in 0..c {\n    x = 0.5\n  }\n  return x\n}\nr = f(1, 0)\n",
        Type::Float,
        Type::Int,
    );
    // Both paths give the same type: it is kept.
    accepted_and_returns(
        "@pure fn f(x: Int, c: Int): Float {\n  if c == 1 {\n    x = 0.5\n  } else {\n    x = 1.5\n  }\n  return x\n}\nr = f(1, 0)\n",
        Type::Float,
    );
    // A loop that keeps the type of everything it assigns is accepted.
    accepted_and_returns(
        "@pure fn f(x: Int): Int {\n  for i in 0..3 {\n    x = x + i\n  }\n  return x\n}\nr = f(1)\n",
        Type::Int,
    );
    accepted_and_returns(
        "@pure fn f(x: Int, c: Int): Int {\n  while c == 1 {\n    x = x + 1\n    c = 0\n  }\n  return x\n}\nr = f(1, 1)\n",
        Type::Int,
    );
}

// Rule 6 (`bind` in `FnOK`): a body is typed from its parameters alone. The
// interpreter scopes dynamically, so a name the body does not bind is read
// from the caller's frame or the globals, with whatever type that has.
#[test]
fn a_function_body_sees_only_its_parameters_and_locals() {
    // `k` is an Int where `f` is declared and a Float where it is called.
    refused_and_would_return(
        "k = 1\n@pure fn f(x: Int): Int {\n  return x + k\n}\n@pure fn g(a: Int): Float {\n  k = 0.5\n  return f(a)\n}\nr = f(1)\nk = 0.5\nr = f(1)\n",
        Type::Int,
        Type::Float,
    );
    // A local assigned on one path only is not bound on the other, where the
    // read would fall through to a caller.
    refused_and_would_return(
        "y = 0.5\n@pure fn f(c: Int): Int {\n  if c == 1 {\n    y = 1\n  }\n  return y\n}\nr = f(0)\n",
        Type::Int,
        Type::Float,
    );
    // A local assigned on every path is the body's own.
    accepted_and_returns(
        "y = 0.5\n@pure fn f(c: Int): Int {\n  if c == 1 {\n    y = 1\n  } else {\n    y = 2\n  }\n  return y\n}\nr = f(0)\n",
        Type::Int,
    );
    // The message names the function and the variable.
    let err = check("k = 1\n@pure fn f(x: Int): Int {\n  return x + k\n}\n").unwrap_err();
    let text = format!("{err:?}");
    assert!(text.contains("`f`") && text.contains("`k`"), "{text}");
}

// Inside a function body the interpreter runs a reversible block on a copy of
// the globals and writes every global into the frame, so after one no local
// type is known (`havoc` in the model).
#[test]
fn a_reversible_block_in_a_function_body_forgets_local_types() {
    refused_and_would_return(
        "x = 0.5\n@pure fn f(x: Int): Int {\n  reversible {\n    x += 1\n  } -> t\n  return x\n}\nr = f(1)\n",
        Type::Int,
        Type::Float,
    );
    refused_and_would_return(
        "x = 0.5\n@pure fn f(x: Int): Int {\n  reverse {\n    x += 1\n  }\n  return x\n}\nr = f(1)\n",
        Type::Int,
        Type::Float,
    );
    // The block itself is still accepted where nothing is returned.
    check("@pure fn f(x: Int) {\n  reverse {\n    x += 1\n  }\n}\n")
        .expect("reverse block in a body");
}

// A tokenless reverse step over a value of unknown type has no carrier to
// grade, so it is not graded Safe.
#[test]
fn a_tokenless_reverse_step_over_an_unknown_type_is_refused() {
    for src in [
        "@pure fn h(x, y: Int) {\n  reverse {\n    x += y\n  }\n}\n",
        "@pure fn h(x: Int, y) {\n  reverse {\n    x += y\n  }\n}\n",
        "@pure fn h(x: Int, c: Int) {\n  if c == 1 {\n    x = 0.5\n  }\n  reverse {\n    x += 1\n  }\n}\n",
    ] {
        assert!(matches!(check(src), Err(JtvError::EchoViolation(_))), "{src}");
    }
    // With a token the old value is kept. Its size has to be known (ADR-0023),
    // so the parameter needs a type, but the step may change it.
    let kept = "@keeps(64) @pure fn h(x: Int, y: Float) {\n  \
                reversible keeping x {\n    x += y\n  } -> t\n  abandon t\n}\n";
    check(kept).expect("token-bound step that changes the type");
    let untyped = kept.replace("x: Int", "x");
    assert!(
        matches!(check(&untyped), Err(JtvError::Budget(_))),
        "{untyped}"
    );
}

// `sumTy-agrees`: wherever the run time can add two numbers, the checker's
// table names the carrier the run time produces. The checker also types four
// pairs the run time refuses (hole H27); those fail at run time and never
// produce a value of the wrong type.
#[test]
fn the_sum_table_names_the_carrier_the_run_time_produces() {
    let literals = ["1", "0.5", "1/2", "1+2i", "0x1F", "0b101", "#a"];
    let mut both = 0;
    let mut checker_only = Vec::new();
    for a in literals {
        for b in literals {
            let src = format!("a = {a}\nb = {b}\nr = a + b\n");
            let operands = format!("a = {a}\nr = a\n");
            let ta = type_of(&run_r(&operands).expect("literal runs")).expect("a number");
            let tb = type_of(&run_r(&format!("a = {b}\nr = a\n")).expect("literal runs"))
                .expect("a number");
            let typed = ta.add_result(&tb);
            match (run_r(&src), typed) {
                (Some(value), Some(ty)) => {
                    assert_eq!(type_of(&value), Some(ty), "{a} + {b}");
                    both += 1;
                }
                (Some(_), None) => panic!("the run time adds {a} + {b} and the checker refuses it"),
                (None, Some(_)) => checker_only.push(format!("{a} + {b}")),
                (None, None) => {}
            }
        }
    }
    assert_eq!(both, 13, "the thirteen sums the run time has");
    assert_eq!(checker_only.len(), 6, "{checker_only:?}");
}

// Every generated program the checker accepts returns, when it returns, a
// value of the declared type.
#[test]
fn accepted_programs_return_the_declared_type() {
    let declared = [
        ("", Type::Unit),
        (": Int", Type::Int),
        (": Float", Type::Float),
        (": Rational", Type::Rational),
    ];
    let params = ["x: Int", "x: Float", "x: Rational", "x"];
    let before = [
        "",
        "  x = 0.5\n",
        "  x = x + 1\n",
        "  y = 1\n",
        "  if c == 1 {\n    x = 0.5\n  }\n",
        "  if c == 1 {\n    x = 0.5\n  } else {\n    x = 1.5\n  }\n",
        "  if c == 1 {\n    y = 1\n  }\n",
        "  if c == 1 {\n    y = 1\n  } else {\n    y = 2\n  }\n",
        "  while c == 1 {\n    x = 0.5\n    c = 0\n  }\n",
        "  while c == 1 {\n    x = x + 1\n    c = 0\n  }\n",
        "  for i in 0..c {\n    x = 1/2\n  }\n",
        "  for i in 0..2 {\n    x = x + i\n  }\n",
        "  reversible {\n    x += 1\n  } -> t\n  abandon t\n",
        "  reverse {\n    x += 1\n  }\n",
    ];
    let returns = [
        "",
        "  return x\n",
        "  return x + 1\n",
        "  return x + 0.5\n",
        "  return 1\n",
        "  return 0.5\n",
        "  return y\n",
        "  return x + y\n",
        "  return two()\n",
        "  return x + two()\n",
        "  if c == 1 {\n    return x\n  }\n",
        "  if c == 1 {\n    return x\n  } else {\n    return 1\n  }\n",
        "  if c == 1 {\n    return 0.5\n  }\n  return x\n",
    ];
    // Globals the body does not bind: what a dynamically scoped read, or a
    // block run on the globals, would pick up. They are Ints where the
    // function is declared and may be Floats by the time it is called, so a
    // body typed from the globals it was declared under is wrong at the call.
    let globals = ["", "x = 7\ny = 7\n"];
    let reassigned = ["", "x = 0.5\ny = 0.5\n"];
    let arguments = ["1", "0.5", "1/2"];

    let mut accepted = 0;
    let mut returned = 0;
    let mut generated = 0;
    for (annotation, ty) in &declared {
        for param in params {
            for pre in before {
                for ret in returns {
                    for (global, later) in globals
                        .iter()
                        .flat_map(|g| reassigned.iter().map(move |l| (g, l)))
                    {
                        for argument in arguments {
                            for c in ["0", "1"] {
                                generated += 1;
                                let src = format!(
                                    "{global}@total fn two(): Int {{\n  return 2\n}}\n\
                                     @pure fn f({param}, c: Int){annotation} {{\n{pre}{ret}}}\n\
                                     {later}r = f({argument}, {c})\n"
                                );
                                if check(&src).is_err() {
                                    continue;
                                }
                                accepted += 1;
                                let Some(value) = run_r(&src) else { continue };
                                returned += 1;
                                assert_eq!(
                                    type_of(&value).as_ref(),
                                    Some(ty),
                                    "accepted, but returns {value:?}:\n{src}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(generated, 69_888);
    // The comparison is not vacuous: programs are accepted, and they run.
    // The counts are pinned so that a checker that accepts more, or fewer,
    // of these programs is looked at.
    assert_eq!((accepted, returned), (3_848, 3_816));
}

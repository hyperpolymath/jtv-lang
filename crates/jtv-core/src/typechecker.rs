// Type checker for JtV
// Implements static type checking for the 7 number systems and compound types

use crate::ast::*;
use crate::echo::{self, Echo};
use crate::effect;
use crate::error::{JtvError, Result};
use crate::pretty::PrettyPrinter;
use crate::reversible::{expr_contains_var, is_constant};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};

/// The 7 number systems plus compound types
#[derive(Debug, Clone, PartialEq)]
pub enum Type {
    Int,
    Float,
    Rational,
    Complex,
    Hex,
    Binary,
    Symbolic,
    Bool,
    String,
    Unit,
    List(Box<Type>),
    Tuple(Vec<Type>),
    Function(Vec<Type>, Box<Type>, EffectGrade),
    /// A live reversal token, `Tok[r1 | r2 | ...]`: the records of the blocks
    /// it may have come from (ADR-0020). Sorted, without repeats, never empty.
    /// Then the most bits its receipt may hold (ADR-0023).
    Token(Vec<TokenRecord>, u64),
    Any, // For type inference placeholder
}

/// What one token-bound block did to the types of the variables it recorded:
/// `x: before => after, ...`, one entry per variable, in order of name.
#[derive(Debug, Clone, PartialEq)]
pub struct TokenRecord(Vec<(String, Type, Type)>);

impl TokenRecord {
    fn get(&self, name: &str) -> Option<&(String, Type, Type)> {
        self.0.iter().find(|(target, _, _)| target == name)
    }
}

impl std::fmt::Display for TokenRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, (name, before, after)) in self.0.iter().enumerate() {
            let sep = if i > 0 { ", " } else { "" };
            write!(f, "{sep}{name}: {before} => {after}")?;
        }
        Ok(())
    }
}

impl Type {
    /// Check if this type can be coerced to another
    pub fn coercible_to(&self, target: &Type) -> bool {
        if self == target {
            return true;
        }
        // Function types: same params/return, covariant in the effect grade — a
        // function that loses/reveals *less* is usable where *more* is allowed
        // (ADR-0009). Params/return are compared invariantly for now.
        if let (Type::Function(p1, r1, g1), Type::Function(p2, r2, g2)) = (self, target) {
            return p1 == p2 && r1 == r2 && grade_leq(*g1, *g2);
        }
        matches!(
            (self, target),
            // Int can be promoted
            (Type::Int, Type::Float)
                | (Type::Int, Type::Rational)
                | (Type::Int, Type::Complex)
                // Hex and Binary are int representations
                | (Type::Hex, Type::Int)
                | (Type::Binary, Type::Int)
                // Float can be promoted to Complex
                | (Type::Float, Type::Complex)
                // Any matches everything (for inference)
                | (Type::Any, _)
                | (_, Type::Any)
        )
    }

    /// Get the result type of adding two types
    pub fn add_result(&self, other: &Type) -> Option<Type> {
        match (self, other) {
            // A token is not a number, whatever the other operand is.
            (Type::Token(..), _) | (_, Type::Token(..)) => None,

            // Same types
            (Type::Int, Type::Int) => Some(Type::Int),
            (Type::Float, Type::Float) => Some(Type::Float),
            (Type::Rational, Type::Rational) => Some(Type::Rational),
            (Type::Complex, Type::Complex) => Some(Type::Complex),
            (Type::Hex, Type::Hex) => Some(Type::Hex),
            (Type::Binary, Type::Binary) => Some(Type::Binary),
            (Type::Symbolic, Type::Symbolic) => Some(Type::Symbolic),
            (Type::String, Type::String) => Some(Type::String),

            // Coercions
            (Type::Int, Type::Float) | (Type::Float, Type::Int) => Some(Type::Float),
            (Type::Int, Type::Rational) | (Type::Rational, Type::Int) => Some(Type::Rational),
            (Type::Int, Type::Complex) | (Type::Complex, Type::Int) => Some(Type::Complex),
            (Type::Float, Type::Complex) | (Type::Complex, Type::Float) => Some(Type::Complex),
            (Type::Hex, Type::Int) | (Type::Int, Type::Hex) => Some(Type::Int),
            (Type::Binary, Type::Int) | (Type::Int, Type::Binary) => Some(Type::Int),

            // A sum with an operand of unknown type has an unknown type: the
            // run-time carrier follows the value, not the other operand
            // (`x + 1` is a Float when an untyped `x` holds one).
            (Type::Any, _) | (_, Type::Any) => Some(Type::Any),

            _ => None,
        }
    }

    /// Get the result type of negating a type
    pub fn negate_result(&self) -> Option<Type> {
        match self {
            Type::Int => Some(Type::Int),
            Type::Float => Some(Type::Float),
            Type::Rational => Some(Type::Rational),
            Type::Complex => Some(Type::Complex),
            Type::Hex => Some(Type::Hex),
            Type::Binary => Some(Type::Binary),
            Type::Symbolic => Some(Type::Symbolic),
            Type::Any => Some(Type::Any),
            _ => None,
        }
    }
}

/// Covariant ordering on function-type effect grades: `sub`'s declared grade is
/// at most `sup`'s on each axis. `None` on `sup` is unconstrained (accepts
/// anything); `None` on `sub` against a `Some` bound cannot be guaranteed.
fn grade_leq(sub: EffectGrade, sup: EffectGrade) -> bool {
    let echo_ok = match (sub.echo, sup.echo) {
        (_, None) => true,
        (Some(s), Some(t)) => s.leq(t),
        (None, Some(_)) => false,
    };
    let epi_ok = match (sub.epi, sup.epi) {
        (_, None) => true,
        (Some(s), Some(t)) => s.leq(t),
        (None, Some(_)) => false,
    };
    echo_ok && epi_ok
}

impl std::fmt::Display for Type {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Type::Int => write!(f, "Int"),
            Type::Float => write!(f, "Float"),
            Type::Rational => write!(f, "Rational"),
            Type::Complex => write!(f, "Complex"),
            Type::Hex => write!(f, "Hex"),
            Type::Binary => write!(f, "Binary"),
            Type::Symbolic => write!(f, "Symbolic"),
            Type::Bool => write!(f, "Bool"),
            Type::String => write!(f, "String"),
            Type::Unit => write!(f, "()"),
            Type::List(t) => write!(f, "List<{}>", t),
            Type::Tuple(ts) => {
                write!(f, "(")?;
                for (i, t) in ts.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", t)?;
                }
                write!(f, ")")
            }
            Type::Function(params, ret, grade) => {
                if let Some(e) = grade.echo {
                    write!(
                        f,
                        "@echo({}) ",
                        match e {
                            Echo::Safe => "Safe",
                            Echo::Neutral => "Neutral",
                            Echo::Breaking => "Breaking",
                        }
                    )?;
                }
                if let Some(e) = grade.epi {
                    write!(
                        f,
                        "@epi({}) ",
                        match e {
                            Epistemic::Opaque => "Opaque",
                            Epistemic::Partial => "Partial",
                            Epistemic::Transparent => "Transparent",
                        }
                    )?;
                }
                write!(f, "Fn(")?;
                for (i, p) in params.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", p)?;
                }
                write!(f, ") -> {}", ret)
            }
            Type::Token(records, _) => {
                write!(f, "Tok[")?;
                for (i, record) in records.iter().enumerate() {
                    let sep = if i > 0 { " | " } else { "" };
                    write!(f, "{sep}{record}")?;
                }
                write!(f, "]")
            }
            Type::Any => write!(f, "Any"),
        }
    }
}

/// Type environment: maps variable names to types
#[derive(Debug, Clone)]
pub struct TypeEnv {
    vars: HashMap<String, Type>,
    funcs: HashMap<String, (Vec<Type>, Type, Purity)>, // (params, return, purity)
}

impl TypeEnv {
    pub fn new() -> Self {
        TypeEnv {
            vars: HashMap::new(),
            funcs: HashMap::new(),
        }
    }

    pub fn get_var(&self, name: &str) -> Option<&Type> {
        self.vars.get(name)
    }

    pub fn set_var(&mut self, name: String, ty: Type) {
        self.vars.insert(name, ty);
    }

    pub fn get_func(&self, name: &str) -> Option<&(Vec<Type>, Type, Purity)> {
        self.funcs.get(name)
    }

    pub fn set_func(&mut self, name: String, params: Vec<Type>, ret: Type, purity: Purity) {
        self.funcs.insert(name, (params, ret, purity));
    }
}

impl Default for TypeEnv {
    fn default() -> Self {
        Self::new()
    }
}

/// The type of a variable where two paths meet (ADR-0020 D4). It keeps a type
/// both paths agree on, and a token live on both keeps the records of both:
/// `Tok[r1]` and `Tok[r2]` meet as `Tok[r1 | r2]`, charged at the larger of the
/// two receipts (ADR-0023 D4). Otherwise it is unknown.
fn join_types(a: &Type, b: &Type) -> Type {
    match (a, b) {
        _ if a == b => a.clone(),
        (Type::Token(left, a), Type::Token(right, b)) => {
            let mut records = left.clone();
            records.extend(right.iter().filter(|r| !left.contains(r)).cloned());
            records.sort_by_cached_key(ToString::to_string);
            Type::Token(records, *a.max(b))
        }
        _ => Type::Any,
    }
}

/// The live tokens among `vars`, with their records.
fn tokens(vars: &HashMap<String, Type>) -> HashMap<&String, &Vec<TokenRecord>> {
    vars.iter()
        .filter_map(|(name, ty)| match ty {
            Type::Token(records, _) => Some((name, records)),
            _ => None,
        })
        .collect()
}

/// Make the live tokens of `to` those of `from`.
fn copy_tokens(from: &HashMap<String, Type>, to: &mut HashMap<String, Type>) {
    let is_token = |ty: &Type| matches!(ty, Type::Token(..));
    to.retain(|_, ty| !is_token(ty));
    let live = from.iter().filter(|(_, ty)| is_token(ty));
    to.extend(live.map(|(name, ty)| (name.clone(), ty.clone())));
}

/// The bits that the live tokens among `vars` hold together (ADR-0023 D4).
fn live_bits(vars: &HashMap<String, Type>) -> u64 {
    vars.values().fold(0, |sum, ty| match ty {
        Type::Token(_, bits) => sum.saturating_add(*bits),
        _ => sum,
    })
}

/// What a reversible block with a token stores so that it can be undone.
#[derive(Default)]
struct Receipt {
    /// Each value stored, as the block must name it, and its size in bits.
    items: Vec<(ControlExpr, u64)>,
    /// The most the block stores: of an `if`, only the side that runs.
    bits: u64,
}

impl Receipt {
    fn store(&mut self, item: ControlExpr, bits: u64) {
        self.items.push((item, bits));
        self.bits = self.bits.saturating_add(bits);
    }

    /// Add what an `if` stores: which side ran, and the values of that side.
    fn branch(&mut self, condition: &ControlExpr, then: Receipt, other: Receipt) {
        self.store(condition.clone(), 1);
        self.bits = self.bits.saturating_add(then.bits.max(other.bits));
        self.items.extend(then.items);
        self.items.extend(other.items);
    }

    /// The names the block has to give, each once, in the order they are stored.
    fn names(&self) -> Vec<&ControlExpr> {
        let mut names = Vec::new();
        for (item, _) in &self.items {
            if !names.contains(&item) {
                names.push(item);
            }
        }
        names
    }

    /// Check that `keeping` names exactly what is stored (ADR-0023 D2, D3).
    fn check_names(&self, tok: &str, keeping: &[ControlExpr]) -> Result<()> {
        let show = |item: &ControlExpr| PrettyPrinter::new().print_control_expr(item);
        let needed = self.names();
        if let Some(extra) = keeping.iter().find(|item| !needed.contains(item)) {
            let instead = match needed.is_empty() {
                true => "It stores nothing, so leave `keeping` out".to_string(),
                false => format!("Write `{}`", self.clause()),
            };
            return Err(JtvError::Budget(format!(
                "the reversible block that binds `{tok}` names `{}`, but does not store it. {instead}",
                show(extra)
            )));
        }
        if needed.iter().all(|item| keeping.contains(item)) {
            return Ok(());
        }
        let sizes: Vec<_> = self
            .items
            .iter()
            .map(|(item, bits)| format!("`{}` takes {}", show(item), in_bits(*bits)))
            .collect();
        Err(JtvError::Budget(format!(
            "the reversible block that binds `{tok}` has to name every value it stores for \
             undoing. Write `{}`: {}",
            self.clause(),
            sizes.join(", ")
        )))
    }

    fn clause(&self) -> String {
        let printer = PrettyPrinter::new();
        let names: Vec<_> = self
            .names()
            .into_iter()
            .map(|item| printer.print_control_expr(item))
            .collect();
        format!("reversible keeping {} {{", names.join(", "))
    }
}

fn in_bits(bits: u64) -> String {
    match bits {
        1 => "1 bit".to_string(),
        _ => format!("{bits} bits"),
    }
}

/// The bits every value of a type takes, or `None` when that depends on the
/// value or the type is not known. Agrees with `Value::bits`.
fn fixed_size(ty: &Type) -> Option<u64> {
    match ty {
        Type::Int | Type::Hex | Type::Binary | Type::Float => Some(64),
        Type::Rational | Type::Complex => Some(128),
        Type::Bool => Some(1),
        Type::Unit => Some(0),
        Type::Tuple(items) => items.iter().map(fixed_size).sum(),
        Type::Symbolic
        | Type::String
        | Type::List(_)
        | Type::Function(..)
        | Type::Token(..)
        | Type::Any => None,
    }
}

/// The variables an expression reads.
fn variables<'a>(expr: &'a DataExpr, out: &mut Vec<&'a String>) {
    match expr {
        DataExpr::Number(_) | DataExpr::StringLit(_) => {}
        DataExpr::Identifier(name) => out.push(name),
        DataExpr::Add(left, right) => {
            variables(left, out);
            variables(right, out);
        }
        DataExpr::Negate(inner) => variables(inner, out),
        DataExpr::FunctionCall(call) => call.args.iter().for_each(|e| variables(e, out)),
        DataExpr::List(items) | DataExpr::Tuple(items) => {
            items.iter().for_each(|e| variables(e, out))
        }
    }
}

/// Whether every path through `stmts` reaches a `return`.
///
/// A loop body may run zero times, and the body of a reversible block may not
/// contain a `return`, so neither counts.
fn definitely_returns(stmts: &[ControlStmt]) -> bool {
    stmts.iter().any(|stmt| match stmt {
        ControlStmt::Return(_) => true,
        ControlStmt::If(if_stmt) => {
            definitely_returns(&if_stmt.then_branch)
                && if_stmt
                    .else_branch
                    .as_deref()
                    .is_some_and(definitely_returns)
        }
        ControlStmt::Block(body) => definitely_returns(body),
        _ => false,
    })
}

/// Type checker for JtV programs
pub struct TypeChecker {
    env: TypeEnv,
    errors: Vec<JtvError>,
    /// The variable types at each `return` met in the top-level statement being
    /// checked. The interpreter goes on with the next top-level statement after
    /// one, so these paths meet where the statement ends.
    returns: Vec<HashMap<String, Type>>,
    /// The types each loop settled on, by the address of its body in the
    /// program being checked. See `check_loop`.
    loop_heads: HashMap<usize, HashMap<String, Type>>,
    /// While a function body is being checked: the function's name and the
    /// return type it declares (`Unit` when it declares none). `None` at top
    /// level.
    current_fn: Option<(String, Type)>,
    /// The names marked `host` anywhere in the scope being checked. A variable
    /// is JtV's or the host's for its whole life (ADR-0022 D2).
    hosts: HashSet<String>,
    /// The names marked `host` at top level, also while a function is checked.
    global_hosts: HashSet<String>,
    /// The names a function holds when it runs a reversible block, and so may
    /// get from a top-level variable (see `refuse_host_copies`).
    overwritten: HashSet<String>,
    /// What the expression being checked may do with the host.
    host_use: HostUse,
    /// The `extern` functions, which only a `host` line may call.
    externs: HashMap<String, (Vec<Type>, Type)>,
    /// The bits each function says it may hold at once (ADR-0023 D6). Functions
    /// that share a name, in modules or not, share the largest figure, because
    /// the checker does not yet tell them apart (ADR-0017 D4).
    keeps: HashMap<String, u64>,
    /// The most bits that receipts may hold at once in what has been checked of
    /// the program, or of the function being checked. A cell, because a call
    /// inside an expression counts too.
    peak: Cell<u64>,
    /// Every type a top-level variable has been given.
    top_types: HashMap<String, Vec<Type>>,
    /// The variables that token-bound blocks in functions work on: the
    /// function, the variable and its type there. See `check_frames`.
    block_vars: Vec<(String, String, Type)>,
}

/// What an expression may do with the host (ADR-0022 D2).
#[derive(Clone, Copy, PartialEq)]
enum HostUse {
    /// Nothing: JtV is computing or deciding something.
    None,
    /// Read host variables: the value offered in a claim, or printed.
    Read,
    /// Read them and call `extern` functions: a `host` line.
    Ask,
}

fn host_copy(name: &str) -> JtvError {
    JtvError::TypeError(format!(
        "`{name}` is the host's at top level, and a function that reverses something also \
         uses the name `{name}`. Reversing inside a function copies the top-level variables \
         into it, so the host's value would replace the function's own: rename one of them"
    ))
}

/// Collect the names marked `host` in `stmts`, at any depth.
fn host_names(stmts: &[ControlStmt], out: &mut HashSet<String>) {
    for stmt in stmts {
        match stmt {
            ControlStmt::Host(h) => {
                out.insert(h.target.clone());
            }
            ControlStmt::If(i) => {
                host_names(&i.then_branch, out);
                host_names(i.else_branch.as_deref().unwrap_or(&[]), out);
            }
            ControlStmt::While(w) => host_names(&w.body, out),
            ControlStmt::For(f) => host_names(&f.body, out),
            ControlStmt::Block(body) => host_names(body, out),
            // The `if` branches of a reversible block hold assignments only.
            _ => {}
        }
    }
}

impl TypeChecker {
    pub fn new() -> Self {
        TypeChecker {
            env: TypeEnv::new(),
            errors: vec![],
            returns: vec![],
            loop_heads: HashMap::new(),
            current_fn: None,
            hosts: HashSet::new(),
            global_hosts: HashSet::new(),
            overwritten: HashSet::new(),
            host_use: HostUse::None,
            externs: HashMap::new(),
            keeps: HashMap::new(),
            peak: Cell::new(0),
            top_types: HashMap::new(),
            block_vars: Vec::new(),
        }
    }

    /// Check a complete program
    pub fn check_program(&mut self, program: &Program) -> Result<()> {
        // Addresses in another program mean nothing here.
        self.loop_heads.clear();

        self.register_keeps(&program.statements);
        self.peak.set(live_bits(&self.env.vars));

        // First pass: collect function signatures
        for stmt in &program.statements {
            if let TopLevel::Function(func) = stmt {
                self.register_function(func)?;
            }
        }

        self.register_host(&program.statements)?;

        // Second pass: type check everything
        for stmt in &program.statements {
            self.check_top_level(stmt)?;
        }

        self.check_frames()?;
        self.check_purse(program)?;

        // Third pass: Echo + Epistemic annotation check (ADR-0009 D1/D2, upper-bound).
        self.check_effect_annotations(program)?;

        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(self.errors[0].clone())
        }
    }

    fn register_keeps(&mut self, items: &[TopLevel]) {
        for item in items {
            match item {
                TopLevel::Module(module) => self.register_keeps(&module.body),
                TopLevel::Function(func) => {
                    let most = self.keeps.entry(func.name.clone()).or_default();
                    *most = (*most).max(func.keeps.unwrap_or(0));
                }
                _ => {}
            }
        }
    }

    /// Count `bits` on top of every live receipt.
    fn hold(&self, bits: u64) {
        let held = live_bits(&self.env.vars).saturating_add(bits);
        self.peak.set(self.peak.get().max(held));
    }

    /// Refuse a program whose receipts may hold more than its purse. A program
    /// without a purse may hold nothing (ADR-0023 D4).
    fn check_purse(&self, program: &Program) -> Result<()> {
        let mut purses = program.statements.iter().filter_map(|item| match item {
            TopLevel::Purse(bits) => Some(*bits),
            _ => None,
        });
        let purse = purses.next();
        if purses.next().is_some() {
            return Err(JtvError::Budget(
                "a program has one purse, but this one has more than one `purse` line".to_string(),
            ));
        }
        let most = self.peak.get();
        if most <= purse.unwrap_or(0) {
            return Ok(());
        }
        let has = match purse {
            Some(bits) => format!("its purse is {}", in_bits(bits)),
            None => "it has no purse".to_string(),
        };
        Err(JtvError::Budget(format!(
            "this program may hold {} for undoing at once, but {has}. Write `purse {}`, or \
             reverse or abandon a token sooner",
            in_bits(most),
            in_bits(most)
        )))
    }

    /// Refuse a token-bound block in a function that works on a variable which
    /// has another type at top level. The interpreter runs the block on the
    /// top-level variables (ADR-0017 D3 is not implemented yet), so what it
    /// stores would not have the size the function was charged.
    fn check_frames(&self) -> Result<()> {
        for (func, name, ty) in &self.block_vars {
            let others = self.top_types.get(name).into_iter().flatten();
            if let Some(other) = others.into_iter().find(|other| *other != ty) {
                return Err(JtvError::Budget(format!(
                    "a reversible block in function `{func}` works on `{name}`, which is {ty} \
                     there and {other} at top level. For now such a block uses the top-level \
                     variable, so the size of what it stores is not known: rename one of them"
                )));
            }
        }
        Ok(())
    }

    /// Refuse to give the name of a live token another value (ADR-0023 D5).
    fn settled(&self, name: &str) -> Result<()> {
        match self.env.get_var(name) {
            Some(Type::Token(..)) => Err(JtvError::TypeError(format!(
                "`{name}` is a live reversal token, so its name cannot be used again yet: \
                 reverse or abandon `{name}` first"
            ))),
            _ => Ok(()),
        }
    }

    /// Refuse to leave a function while a token is live: nothing could reverse
    /// or abandon it afterwards, and every call would leave another behind.
    fn settled_function(&self) -> Result<()> {
        let live = tokens(&self.env.vars).into_keys().min();
        match (&self.current_fn, live) {
            (Some((func, _)), Some(tok)) => Err(JtvError::TypeError(format!(
                "function `{func}` can end while its reversal token `{tok}` is live: reverse \
                 or abandon `{tok}` first"
            ))),
            _ => Ok(()),
        }
    }

    /// Both ways to a point must leave the same tokens live (ADR-0023 D5).
    fn same_tokens(&self, a: &HashMap<String, Type>, b: &HashMap<String, Type>) -> Result<()> {
        let (left, right) = (tokens(a), tokens(b));
        let one_sided = left
            .keys()
            .chain(right.keys())
            .filter(|t| left.contains_key(*t) != right.contains_key(*t));
        match one_sided.min() {
            Some(tok) => Err(JtvError::TypeError(format!(
                "reversal token `{tok}` is live on some paths only after this point: every \
                 path has to leave the same tokens live, so reverse or abandon `{tok}` on \
                 the paths where it is live"
            ))),
            None => Ok(()),
        }
    }

    /// The bits that storing `item`, a value of type `ty`, takes.
    fn stored_bits(&self, item: &ControlExpr, ty: &Type) -> Result<u64> {
        if let Some(bits) = fixed_size(ty) {
            return Ok(bits);
        }
        let item = PrettyPrinter::new().print_control_expr(item);
        Err(JtvError::Budget(match ty {
            Type::Any => format!(
                "a reversible block may store `{item}`, but its type is not known at this \
                 point, so neither is its size. In a function, give the parameter a type, \
                 and note that types are not known after an earlier reversal"
            ),
            _ => format!(
                "a reversible block would store `{item}`, which has type {ty}. Its size \
                 depends on what it holds when the program runs, so it cannot be checked \
                 ahead. JtV cannot yet keep such a value for undoing"
            ),
        }))
    }

    /// What a step `target += expr` or `target -= expr` stores: nothing for an
    /// amount written out in the program, the amount otherwise, or the old value
    /// where taking the amount away would not bring that back. Follows
    /// `execute_reversible_stmt` and `needs_snapshot`.
    fn step_receipt(&mut self, target: &str, expr: &DataExpr, tys: [&Type; 3]) -> Result<Receipt> {
        let [before, amount, after] = tys;
        let old = ControlExpr::Data(DataExpr::Identifier(target.to_string()));
        self.note_step_vars(target, expr);

        let mut receipt = Receipt::default();
        // Which of the two is stored depends on both types.
        if *before == Type::Any {
            self.stored_bits(&old, before)?;
        }
        if *amount == Type::Any {
            self.stored_bits(&ControlExpr::Data(expr.clone()), amount)?;
        }
        let snapshot = expr_contains_var(expr, target)
            || before != after
            || matches!(
                before,
                Type::Float | Type::Complex | Type::Symbolic | Type::String
            );
        if snapshot {
            let bits = self.stored_bits(&old, before)?;
            receipt.store(old, bits);
        } else if !is_constant(expr) {
            let item = ControlExpr::Data(expr.clone());
            let bits = self.stored_bits(&item, amount)?;
            receipt.store(item, bits);
        }
        Ok(receipt)
    }

    /// Remember the target and every variable read by `expr` in a token-bound
    /// block inside a function (`check_frames`).
    fn note_step_vars(&mut self, target: &str, expr: &DataExpr) {
        let mut names = vec![target];
        let mut read = Vec::new();
        variables(expr, &mut read);
        names.extend(read.into_iter().map(String::as_str));
        self.note_block_vars(&names);
    }

    /// Remember the variables a block in a function works on (`check_frames`).
    fn note_block_vars(&mut self, names: &[&str]) {
        let Some((func, _)) = &self.current_fn else {
            return;
        };
        for name in names {
            if let Some(ty) = self.env.get_var(name) {
                let seen = (func.clone(), name.to_string(), ty.clone());
                if !self.block_vars.contains(&seen) {
                    self.block_vars.push(seen);
                }
            }
        }
    }

    /// Verify each `@echo(...)` / `@epi(...)` annotation is an upper bound on the
    /// function's inferred (composed) grade — `inferred ⊑ annotated` (ADR-0009
    /// D1/D2). A function may declare *more* loss / revelation than it incurs,
    /// never less. The inferred grade is the carrier-aware, call-graph-composed
    /// `resolved_effects`, so a caller can be checked against a callee's declared
    /// ceiling (modular).
    fn check_effect_annotations(&self, program: &Program) -> Result<()> {
        fn echo_name(e: Echo) -> &'static str {
            match e {
                Echo::Safe => "Safe",
                Echo::Neutral => "Neutral",
                Echo::Breaking => "Breaking",
            }
        }
        fn epi_name(e: Epistemic) -> &'static str {
            match e {
                Epistemic::Opaque => "Opaque",
                Epistemic::Partial => "Partial",
                Epistemic::Transparent => "Transparent",
            }
        }
        let effects = effect::resolved_effects(program);
        for stmt in &program.statements {
            if let TopLevel::Function(func) = stmt {
                let inferred = effects
                    .get(&func.name)
                    .copied()
                    .unwrap_or(effect::FunctionEffect::SAFE);
                if let Some(annotated) = func.echo_annotation {
                    if !inferred.echo.leq(annotated) {
                        return Err(JtvError::EchoViolation(format!(
                            "function `{}` declares `@echo({})` but its inferred echo is `{}` — \
                             a function may declare more loss than it incurs, never less",
                            func.name,
                            echo_name(annotated),
                            echo_name(inferred.echo),
                        )));
                    }
                }
                if let Some(annotated) = func.epi_annotation {
                    if !inferred.epi.leq(annotated) {
                        return Err(JtvError::EchoViolation(format!(
                            "function `{}` declares `@epi({})` but its inferred epistemic grade is \
                             `{}` — a function may declare more revelation than it incurs, never less",
                            func.name,
                            epi_name(annotated),
                            epi_name(inferred.epi),
                        )));
                    }
                }
            }
        }
        Ok(())
    }

    /// Collect the `extern` functions and the names marked `host` at top level.
    fn register_host(&mut self, items: &[TopLevel]) -> Result<()> {
        let mut names = HashSet::new();
        for item in items {
            match item {
                TopLevel::Module(module) => self.register_host(&module.body)?,
                TopLevel::Control(stmt) => host_names(std::slice::from_ref(stmt), &mut names),
                TopLevel::ExternCoproc(block) => {
                    for item in &block.items {
                        let (name, params, ret) = match item {
                            CoprocItem::Intrinsic(i) => (&i.name, &i.params, &i.return_type),
                            CoprocItem::Insn(i) => (&i.name, &i.params, &i.return_type),
                        };
                        let params = params
                            .iter()
                            .map(|p| self.annotation_to_type(&p.type_annotation))
                            .collect();
                        let ret = self.annotation_to_type(&Some(ret.clone()));
                        self.externs.insert(name.clone(), (params, ret));
                    }
                }
                TopLevel::Purse(_) | TopLevel::Import(_) | TopLevel::Function(_) => {}
            }
        }
        // A checker may be given one program after another.
        for name in names {
            if !self.hosts.contains(&name) && self.env.get_var(&name).is_some() {
                return Err(JtvError::TypeError(format!(
                    "`{name}` is already JtV's, so it cannot become the host's: use another name"
                )));
            }
            if self.overwritten.contains(&name) {
                return Err(host_copy(&name));
            }
            self.global_hosts.insert(name.clone());
            self.hosts.insert(name);
        }
        Ok(())
    }

    /// Refuse a reversible block, or `reverse tok`, in a function that holds a
    /// name which is the host's at top level. The interpreter runs these on a
    /// copy of the top-level variables and writes them all into the function
    /// (ADR-0017 D3 is not implemented yet), so the function's own value would
    /// be replaced by the host's.
    fn refuse_host_copies(&mut self) -> Result<()> {
        for name in self.env.vars.keys() {
            if self.global_hosts.contains(name) {
                return Err(host_copy(name));
            }
            self.overwritten.insert(name.clone());
        }
        Ok(())
    }

    /// Refuse to let JtV write to a name that is the host's.
    fn own_target(&self, name: &str) -> Result<()> {
        if !self.hosts.contains(name) {
            return Ok(());
        }
        Err(JtvError::TypeError(format!(
            "`{name}` is the host's, because a `host {name} = ...` line marks it, so it \
             cannot also hold a value of JtV's: use another name, or write \
             `host {name} = ...` here too"
        )))
    }

    /// Infer the type of an expression that may use the host in the given way.
    fn infer_with_host(&mut self, expr: &DataExpr, host_use: HostUse) -> Result<Type> {
        let outer = std::mem::replace(&mut self.host_use, host_use);
        let ty = self.infer_data_expr(expr);
        self.host_use = outer;
        ty
    }

    fn register_function(&mut self, func: &FunctionDecl) -> Result<()> {
        let params: Vec<Type> = func
            .params
            .iter()
            .map(|p| self.annotation_to_type(&p.type_annotation))
            .collect();

        let ret = func
            .return_type
            .as_ref()
            .map(|t| self.annotation_to_type(&Some(t.clone())))
            .unwrap_or(Type::Unit);

        self.env
            .set_func(func.name.clone(), params, ret, func.purity.clone());
        Ok(())
    }

    fn annotation_to_type(&self, ann: &Option<TypeAnnotation>) -> Type {
        match ann {
            None => Type::Any,
            Some(TypeAnnotation::Basic(basic)) => match basic {
                BasicType::Int => Type::Int,
                BasicType::Float => Type::Float,
                BasicType::Rational => Type::Rational,
                BasicType::Complex => Type::Complex,
                BasicType::Hex => Type::Hex,
                BasicType::Binary => Type::Binary,
                BasicType::Symbolic => Type::Symbolic,
                BasicType::Bool => Type::Bool,
                BasicType::String => Type::String,
            },
            Some(TypeAnnotation::List(inner)) => {
                Type::List(Box::new(self.annotation_to_type(&Some(*inner.clone()))))
            }
            Some(TypeAnnotation::Tuple(types)) => Type::Tuple(
                types
                    .iter()
                    .map(|t| self.annotation_to_type(&Some(t.clone())))
                    .collect(),
            ),
            Some(TypeAnnotation::Function(params, ret, grade)) => {
                let param_types: Vec<Type> = params
                    .iter()
                    .map(|t| self.annotation_to_type(&Some(t.clone())))
                    .collect();
                Type::Function(
                    param_types,
                    Box::new(self.annotation_to_type(&Some(*ret.clone()))),
                    *grade,
                )
            }
        }
    }

    fn check_top_level(&mut self, top_level: &TopLevel) -> Result<()> {
        match top_level {
            TopLevel::Module(module) => {
                for stmt in &module.body {
                    self.check_top_level(stmt)?;
                }
                Ok(())
            }
            TopLevel::Purse(_) => Ok(()),  // Read by `check_purse`
            TopLevel::Import(_) => Ok(()), // Imports handled separately
            TopLevel::Function(func) => self.check_function(func),
            TopLevel::Control(stmt) => {
                self.check_control_stmt(stmt)?;
                for vars in std::mem::take(&mut self.returns) {
                    self.same_tokens(&vars, &self.env.vars)?;
                    self.env.vars = self.join_vars(&vars, &self.env.vars);
                }
                Ok(())
            }
            // ExternCoproc blocks have no JtV-side type-checking obligation
            // here; PataCL resolution happens before the type-checker runs,
            // and dead blocks are already dropped. Live blocks are registered
            // in the CoprocNamespace, not in the JtV type environment.
            TopLevel::ExternCoproc(_) => Ok(()),
        }
    }

    fn check_function(&mut self, func: &FunctionDecl) -> Result<()> {
        // Create new scope with parameters
        let old_env = self.env.clone();

        // A body sees its parameters and its own locals, nothing else
        // (ADR-0017 D1, D5). The interpreter still scopes dynamically, so a
        // name the body does not bind would be read from whichever caller's
        // frame or global holds it, with whatever type that has.
        self.env.vars.clear();
        let outer_hosts = std::mem::take(&mut self.hosts);
        host_names(&func.body, &mut self.hosts);
        if let Some(param) = func.params.iter().find(|p| self.hosts.contains(&p.name)) {
            let refused = self.own_target(&param.name);
            self.hosts = outer_hosts;
            self.env = old_env;
            return refused;
        }
        for param in &func.params {
            let ty = self.annotation_to_type(&param.type_annotation);
            self.env.set_var(param.name.clone(), ty);
        }

        let declared = func
            .return_type
            .as_ref()
            .map(|t| self.annotation_to_type(&Some(t.clone())))
            .unwrap_or(Type::Unit);
        let outer_fn = self
            .current_fn
            .replace((func.name.clone(), declared.clone()));
        let outer_peak = self.peak.replace(0);

        // Check function body
        let mut checked = func
            .body
            .iter()
            .try_for_each(|stmt| self.check_control_stmt(stmt));

        // A call yields `()` when the body ends without reaching a `return`,
        // so a function that declares a value must return on every path
        // (H29; `Jtv.ReturnType` `Returns`, `no-fall`).
        if checked.is_ok() && declared != Type::Unit && !definitely_returns(&func.body) {
            checked = Err(JtvError::TypeError(format!(
                "function `{}` declares return type {} but its body can end without a `return`",
                func.name, declared
            )));
        }

        if checked.is_ok() && !definitely_returns(&func.body) {
            checked = self.settled_function();
        }
        let most = self.peak.replace(outer_peak);
        if checked.is_ok() && most > func.keeps.unwrap_or(0) {
            let says = match func.keeps {
                Some(bits) => format!("says {}", in_bits(bits)),
                None => "does not say so".to_string(),
            };
            checked = Err(JtvError::Budget(format!(
                "function `{}` may hold {} for undoing at once, but {says}. Write \
                 `@keeps({most})` before `fn`",
                func.name,
                in_bits(most)
            )));
        }

        // Restore environment
        self.current_fn = outer_fn;
        self.hosts = outer_hosts;
        self.env = old_env;
        checked
    }

    fn check_stmts(&mut self, stmts: &[ControlStmt]) -> Result<()> {
        stmts
            .iter()
            .try_for_each(|stmt| self.check_control_stmt(stmt))
    }

    /// The variable types where two paths meet.
    ///
    /// A variable set on one path only is dropped in a function body, so a read
    /// after the join never falls through to a caller's frame (ADR-0017 D5). At
    /// top level it stays readable, with an unknown type. A token live on one
    /// path only has been refused already (`same_tokens`).
    fn join_vars(
        &self,
        a: &HashMap<String, Type>,
        b: &HashMap<String, Type>,
    ) -> HashMap<String, Type> {
        let mut joined = HashMap::new();
        for (name, ty) in a
            .iter()
            .chain(b.iter().filter(|(n, _)| !a.contains_key(*n)))
        {
            let ty = match (a.get(name), b.get(name)) {
                (Some(left), Some(right)) => join_types(left, right),
                _ if self.current_fn.is_some() || matches!(ty, Type::Token(..)) => continue,
                _ => Type::Any,
            };
            joined.insert(name.clone(), ty);
        }
        joined
    }

    /// Check two paths from here, each by its own function, and join them.
    ///
    /// `leaves` says which of them leave the function. Such a path has settled its
    /// tokens and nothing follows it, so the other one says what is live.
    fn check_paths(
        &mut self,
        leaves: [bool; 2],
        then: impl FnOnce(&mut Self) -> Result<()>,
        otherwise: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let before = self.env.vars.clone();
        then(self)?;
        let mut after_then = std::mem::replace(&mut self.env.vars, before);
        otherwise(self)?;
        match leaves {
            [true, _] => copy_tokens(&self.env.vars, &mut after_then),
            [_, true] => copy_tokens(&after_then, &mut self.env.vars),
            _ => {}
        }
        self.same_tokens(&after_then, &self.env.vars)?;
        self.env.vars = self.join_vars(&after_then, &self.env.vars);
        Ok(())
    }

    fn check_control_stmt(&mut self, stmt: &ControlStmt) -> Result<()> {
        let reverses = matches!(
            stmt,
            ControlStmt::ReverseBlock(_)
                | ControlStmt::ReversibleBlock(_)
                | ControlStmt::ReverseToken(_)
        );
        if self.current_fn.is_some() && reverses {
            self.refuse_host_copies()?;
            // The types become unknown below, those of tokens included, so a
            // token still live here could never be settled.
            let used = match stmt {
                ControlStmt::ReverseToken(tok) => Some(tok),
                _ => None,
            };
            let live = tokens(&self.env.vars)
                .into_keys()
                .filter(|t| Some(*t) != used);
            if let Some(tok) = live.min() {
                return Err(JtvError::TypeError(format!(
                    "reversal token `{tok}` is still live: in a function, for now, it has to be \
                     reversed or abandoned before anything else is made reversible or reversed"
                )));
            }
        }
        self.check_control_stmt_typed(stmt)?;
        // Inside a function body the interpreter runs a reversible block, and
        // `reverse tok`, on a copy of the globals and then writes every global
        // into the current frame. Afterwards any local may hold a global's
        // value, so no local type is known, and no token of the body is known
        // to be live. The block's own token is bound after that, so it is.
        if self.current_fn.is_some() && reverses {
            let bound = match stmt {
                ControlStmt::ReversibleBlock(rb) => rb.token_binding.as_ref(),
                _ => None,
            };
            for (name, ty) in self.env.vars.iter_mut() {
                if Some(name) != bound {
                    *ty = Type::Any;
                }
            }
        }
        if self.current_fn.is_none() {
            self.note_top_types();
        }
        Ok(())
    }

    /// Remember the types of the top-level variables (`check_frames`).
    fn note_top_types(&mut self) {
        for (name, ty) in &self.env.vars {
            let seen = self.top_types.get(name);
            // Where two paths differ, each type was noted on its own path.
            if *ty != Type::Any && !seen.is_some_and(|types| types.contains(ty)) {
                let types = self.top_types.entry(name.clone()).or_default();
                types.push(ty.clone());
            }
        }
    }

    /// Check a loop body to a fixed point. The body may run any number of
    /// times, including none, so the types at the head of the loop are the join
    /// of the types before it and the types after an iteration. Each round
    /// keeps or weakens the head, so the rounds end.
    ///
    /// A loop inside another is checked again in each round of the outer one,
    /// from types that are the same or weaker, so it starts from the types it
    /// settled on before. Without that the rounds double with each level.
    ///
    /// The body must leave the live tokens as it found them (ADR-0020 D5).
    fn check_loop(&mut self, loop_var: Option<&str>, body: &[ControlStmt]) -> Result<()> {
        let key = body.as_ptr() as usize;
        let mut head = self.env.vars.clone();
        if let Some(settled) = self.loop_heads.get(&key) {
            for (name, ty) in &mut head {
                match settled.get(name) {
                    Some(old)
                        if !matches!((&*ty, old), (Type::Token(..), _) | (_, Type::Token(..))) =>
                    {
                        *ty = join_types(ty, old);
                    }
                    _ => {}
                }
            }
        }
        loop {
            self.env.vars = head.clone();
            if let Some(var) = loop_var {
                self.env.set_var(var.to_string(), Type::Int);
                if self.current_fn.is_none() {
                    self.note_top_types();
                }
            }
            self.check_stmts(body)?;
            let (at_head, at_end) = (tokens(&head), tokens(&self.env.vars));
            let mut names: Vec<_> = at_head.keys().chain(at_end.keys()).collect();
            names.sort();
            if let Some(tok) = names.iter().find(|n| at_head.get(**n) != at_end.get(**n)) {
                return Err(JtvError::TypeError(format!(
                    "a loop body must leave reversal tokens as it found them, but this one \
                     starts with {} and ends with {}: reverse or abandon in the body the \
                     tokens it binds, and leave the others alone",
                    live_or_not(tok, head.get(**tok)),
                    live_or_not(tok, self.env.vars.get(**tok)),
                )));
            }
            let joined = self.join_vars(&head, &self.env.vars);
            if joined == head {
                // Empty bodies share an address, and settle at once anyway.
                if !body.is_empty() {
                    self.loop_heads.insert(key, joined.clone());
                }
                self.env.vars = joined;
                return Ok(());
            }
            head = joined;
        }
    }

    /// Check an assignment in an `if` branch of a reversible block. The runtime
    /// allows no other statement there.
    ///
    /// Under a token the variable must have a type and keep it: `reverse tok`
    /// brings its old value back, and the types after the block would otherwise
    /// depend on which branch ran (ADR-0020 D2; `Jtv.Typestate` `keep`). This is
    /// asked of every assignment, not of the branch as a whole.
    ///
    /// Gives what the assignment stores: the old value.
    fn check_branch_assignment(
        &mut self,
        stmt: &ControlStmt,
        token_bound: bool,
    ) -> Result<Receipt> {
        let ControlStmt::Assignment(Assignment {
            target,
            value: Expr::Data(value),
        }) = stmt
        else {
            return Err(JtvError::TypeError(
                "an `if` branch in a reversible block may contain only assignments of data \
                 expressions"
                    .to_string(),
            ));
        };
        self.own_target(target)?;
        let ty = self.infer_data_expr(value)?;
        // There is no old value to go back to.
        let Some(current) = self.env.get_var(target).cloned() else {
            return Err(JtvError::UndefinedVariable(target.clone()));
        };
        if matches!(ty, Type::Token(..)) || matches!(current, Type::Token(..)) {
            return Err(JtvError::TypeError(format!(
                "a reversible block may not move or overwrite a reversal token (`{target}`)"
            )));
        }
        // In a function body every local becomes unknown after the block, so
        // there an unknown target restores nothing.
        let unknown = current == Type::Any;
        if token_bound && !(unknown && self.current_fn.is_some()) {
            if unknown {
                return Err(unknown_in_block(target));
            }
            if ty != current {
                return Err(JtvError::TypeError(format!(
                    "an `if` branch in a reversible block gives `{target}` the type {ty}, but \
                     it had type {current}; reversing the block's token could not restore it"
                )));
            }
        }
        let mut receipt = Receipt::default();
        if token_bound {
            self.note_step_vars(target, value);
            let old = ControlExpr::Data(DataExpr::Identifier(target.clone()));
            let bits = self.stored_bits(&old, &current)?;
            receipt.store(old, bits);
        }
        self.env.set_var(target.clone(), ty);
        Ok(receipt)
    }

    /// Remove `tok` from the environment and return the records it may hold.
    fn use_token(&mut self, tok: &str, action: &str) -> Result<Vec<TokenRecord>> {
        if let Some(Type::Token(..)) = self.env.get_var(tok) {
            if let Some(Type::Token(records, _)) = self.env.vars.remove(tok) {
                return Ok(records);
            }
        }
        let why = match self.env.get_var(tok) {
            Some(Type::Any) => "what it holds is not known at this point".to_string(),
            Some(other) => format!("it has type {other}"),
            None => "it was never bound, has been used, or is live on some paths only".to_string(),
        };
        Err(JtvError::TypeError(format!(
            "cannot {action} `{tok}`: it is not a live reversal token here; {why}"
        )))
    }

    fn check_control_stmt_typed(&mut self, stmt: &ControlStmt) -> Result<()> {
        match stmt {
            ControlStmt::Assignment(assign) => {
                self.own_target(&assign.target)?;
                let ty = match &assign.value {
                    Expr::Data(expr) => self.infer_data_expr(expr)?,
                    Expr::Control(expr) => self.infer_control_expr(expr)?,
                };
                // A token cannot be copied: assigning it to another name moves
                // it (ADR-0020 D3).
                self.settled(&assign.target)?;
                if let (Type::Token(..), Expr::Data(DataExpr::Identifier(from))) =
                    (&ty, &assign.value)
                {
                    self.env.vars.remove(from);
                }
                self.env.set_var(assign.target.clone(), ty);
                Ok(())
            }
            ControlStmt::If(if_stmt) => {
                // Condition must be evaluable
                self.infer_control_expr(&if_stmt.condition)?;

                let other = if_stmt.else_branch.as_deref().unwrap_or(&[]);
                let in_function = self.current_fn.is_some();
                let leaves = |side: &[ControlStmt]| in_function && definitely_returns(side);
                self.check_paths(
                    [leaves(&if_stmt.then_branch), leaves(other)],
                    |c| c.check_stmts(&if_stmt.then_branch),
                    |c| c.check_stmts(other),
                )
            }
            ControlStmt::While(while_stmt) => {
                self.infer_control_expr(&while_stmt.condition)?;
                self.check_loop(None, &while_stmt.body)?;
                // The condition runs again after each turn, when variables may
                // have other types and the tokens may hold more.
                self.infer_control_expr(&while_stmt.condition)?;
                Ok(())
            }
            ControlStmt::For(for_stmt) => {
                self.own_target(&for_stmt.variable)?;
                self.settled(&for_stmt.variable)?;
                // Range endpoints must be integers
                let start_ty = self.infer_data_expr(&for_stmt.range.start)?;
                let end_ty = self.infer_data_expr(&for_stmt.range.end)?;

                if !start_ty.coercible_to(&Type::Int) {
                    return Err(JtvError::TypeError(format!(
                        "Range start must be Int, got {}",
                        start_ty
                    )));
                }
                if !end_ty.coercible_to(&Type::Int) {
                    return Err(JtvError::TypeError(format!(
                        "Range end must be Int, got {}",
                        end_ty
                    )));
                }
                if let Some(step) = &for_stmt.range.step {
                    let step_ty = self.infer_data_expr(step)?;
                    if !step_ty.coercible_to(&Type::Int) {
                        return Err(JtvError::TypeError(format!(
                            "Range step must be Int, got {step_ty}"
                        )));
                    }
                }

                // Loop variable is Int
                self.check_loop(Some(&for_stmt.variable), &for_stmt.body)
            }
            ControlStmt::Return(expr) => {
                let returned = match expr {
                    Some(e) => self.infer_data_expr(e)?,
                    None => Type::Unit,
                };
                // The interpreter hands the returned value to the caller
                // unchanged, so the declared type is true of it only when the
                // returned expression has exactly that type: `Int` where
                // `Float` is declared stays an Int at run time (H29;
                // `Jtv.ReturnType` `s-return`, `return-sound`).
                if let Some((name, declared)) = &self.current_fn {
                    if returned != *declared {
                        return Err(JtvError::TypeError(format!(
                            "function `{name}` declares return type {declared} \
                             but returns {returned}"
                        )));
                    }
                } else {
                    self.returns.push(self.env.vars.clone());
                }
                self.settled_function()
            }
            ControlStmt::Print(exprs) => {
                for expr in exprs {
                    self.infer_with_host(expr, HostUse::Read)?;
                }
                Ok(())
            }
            ControlStmt::ReverseBlock(block) => {
                // Echo admissibility is a *structural* property of the block
                // (does any statement destroy information, e.g. `x += x`?),
                // independent of the variables' type bindings — so gate on it
                // FIRST, then type-check the individual statements. Doing it the
                // other way round let an unbound/ill-typed variable mask the
                // Echo violation behind a type error.
                if block
                    .body
                    .iter()
                    .any(|stmt| matches!(stmt, ReversibleStmt::If(_)))
                {
                    // Nothing records which branch ran, so the reversal would
                    // test a condition the block may have changed (H22).
                    return Err(JtvError::EchoViolation(
                        "reverse block contains an `if`, which cannot be reversed without \
                         a token. Use `reversible { } -> tok` and `reverse tok`."
                            .to_string(),
                    ));
                }
                self.check_echo_admissible(&block.body)?;
                for stmt in &block.body {
                    self.check_reversible_stmt(stmt, false)?;
                }
                Ok(())
            }
            ControlStmt::ReversibleBlock(rb) => {
                // The forward pass records a reversal log that a later
                // `reverse tok` inverts. Echo admissibility is checked
                // structurally and FIRST (like `ReverseBlock`). The policy
                // depends on whether a residue token is retained:
                //   * `reversible { } -> tok` (token bound): the residue policy
                //     — `EchoNeutral` (structured loss) IS admissible because a
                //     later `reverse tok` recovers it from the saved residue
                //     (Bennett); only `EchoBreaking` is rejected. This is the
                //     v2 "(c)" Neutral bridge.
                //   * `reversible { }` (no token): no residue is available to
                //     invert from, so it falls back to the Safe-only policy,
                //     exactly like a plain `reverse` block.
                if rb.token_binding.is_some() {
                    self.check_echo_admissible_with_residue(&rb.body)?;
                } else {
                    self.check_echo_admissible(&rb.body)?;
                }
                let before = self.env.vars.clone();
                let mut receipt = Receipt::default();
                for stmt in &rb.body {
                    let part = self.check_reversible_stmt(stmt, rb.token_binding.is_some())?;
                    receipt.bits = receipt.bits.saturating_add(part.bits);
                    receipt.items.extend(part.items);
                }
                let Some(tok) = &rb.token_binding else {
                    if !rb.keeping.is_empty() {
                        return Err(JtvError::Budget(
                            "a reversible block without a token keeps nothing: bind one with \
                             `-> tok`, or leave `keeping` out"
                                .to_string(),
                        ));
                    }
                    return Ok(());
                };
                self.own_target(tok)?;
                self.settled(tok)?;
                receipt.check_names(tok, &rb.keeping)?;
                // One entry per variable, however many steps update it: the
                // type before the whole block, and the type after it.
                let recorded: Vec<(String, Type, Type)> = block_targets(&rb.body)
                    .into_iter()
                    .filter_map(|x| {
                        let (was, is) = (before.get(x)?, self.env.get_var(x)?);
                        Some((x.clone(), was.clone(), is.clone()))
                    })
                    .collect();
                let ty = Type::Token(vec![TokenRecord(recorded)], receipt.bits);
                self.env.set_var(tok.clone(), ty);
                self.hold(0);
                Ok(())
            }
            ControlStmt::ReverseToken(tok) => {
                // ADR-0020 D3; `Jtv.Typestate` `c-reverse`. The run time brings
                // each recorded variable's old value and carrier back, so its
                // type goes back too, provided it still has the type the block
                // left it with. After another assignment the carrier would
                // depend on which inverse was recorded: a snapshot brings the
                // old one back, an arithmetic inverse keeps the new one.
                let records = self.use_token(tok, "reverse")?;
                if let Some((func, _)) = &self.current_fn {
                    // Until ADR-0017 D3 the run time undoes the top-level
                    // variables, and the function gets a wrong value back.
                    return Err(JtvError::TypeError(format!(
                        "function `{func}` reverses `{tok}`, but JtV cannot undo anything inside \
                         a function yet: `abandon {tok}` there, or do the undoing at top level"
                    )));
                }
                for (target, _, after) in records.iter().flat_map(|r| &r.0) {
                    if self.env.get_var(target) != Some(after) {
                        return Err(JtvError::TypeError(format!(
                            "cannot reverse `{tok}`: `{target}` had type {after} when its \
                             reversible block ended and may have another type now"
                        )));
                    }
                }
                // Which record the token holds is not known before the program
                // runs, so a variable gets the type they agree on, or none.
                let mut restored: HashMap<String, Type> = HashMap::new();
                for (target, _, _) in records.iter().flat_map(|r| &r.0) {
                    let types = records.iter().filter_map(|r| match r.get(target) {
                        Some((_, before, _)) => Some(before),
                        None => self.env.get_var(target),
                    });
                    if let Some(ty) = types.cloned().reduce(|a, b| join_types(&a, &b)) {
                        restored.insert(target.clone(), ty);
                    }
                }
                self.env.vars.extend(restored);
                Ok(())
            }
            ControlStmt::AbandonToken(tok) => self.use_token(tok, "abandon").map(|_| ()),
            ControlStmt::Host(h) => {
                let ty = self.infer_with_host(&h.value, HostUse::Ask)?;
                refuse_token(&ty, "given to the host")?;
                self.env.set_var(h.target.clone(), ty);
                Ok(())
            }
            ControlStmt::Claim(c) => {
                self.own_target(&c.target)?;
                let offer = self.infer_with_host(&c.offer, HostUse::Read)?;
                let mut types = vec![("the value claimed", offer)];
                match &c.claim {
                    Claim::Root { of } => {
                        types.push(("the number after `of`", self.infer_data_expr(of)?))
                    }
                    Claim::Part { of, by } => {
                        types.push(("the number after `of`", self.infer_data_expr(of)?));
                        types.push(("the number after `by`", self.infer_data_expr(by)?));
                    }
                }
                // The run time looks at the values as well, since a host may
                // answer with something other than it declares.
                for (what, ty) in types {
                    if !matches!(ty, Type::Int | Type::Any) {
                        return Err(JtvError::TypeError(format!(
                            "a claim is about whole numbers, but {what} has type {ty}"
                        )));
                    }
                }
                self.settled(&c.target)?;
                self.env.set_var(c.target.clone(), Type::Int);
                Ok(())
            }
            ControlStmt::Block(stmts) => self.check_stmts(stmts),
        }
    }

    /// Build the Echo `CarrierEnv` from the current type environment, so that
    /// reverse-block classification is *carrier-aware*: every numeric variable
    /// in scope (parameter or inferred local) contributes its number system, and
    /// a `+=` over a `float` carrier therefore grades `Neutral` rather than
    /// `Safe` (ADR-0010 / `JtvEcho.lean` SECTION 6). This is what makes the
    /// Safe-only reversal gate *sound* over float *locals*: locals carry no
    /// annotation, but their type has been inferred and recorded in `self.env`
    /// by the time a reverse block is reached. Non-numeric and not-yet-inferred
    /// (`Any`) variables are omitted — they fall back to the default `Int`
    /// carrier (`Safe`) in `carrier_echo`.
    fn carrier_env(&self) -> echo::CarrierEnv {
        self.env
            .vars
            .iter()
            .filter_map(|(name, ty)| Some((name.clone(), numeric_carrier(ty)?)))
            .collect()
    }

    /// Enforce the Echo admissibility rule for a plain `reverse { }` block (and
    /// a tokenless `reversible { }`) (spec v2 §9) under the **Safe-only**
    /// reversal policy: the block is well-typed iff its aggregate echo is
    /// `EchoSafe` — i.e. every statement is bijective (`+`/`-` with no
    /// self-reference). `EchoNeutral` (structured, residue-retaining loss) and
    /// `EchoBreaking` (total erasure) are both rejected, since neither is
    /// invertible without a retained token. This is the type-checker
    /// realisation of `blockEcho_admissible` in `jtv_proofs/JtvEcho.lean`; the
    /// residue (token) policy is `check_echo_admissible_with_residue`.
    fn check_echo_admissible(&self, body: &[ReversibleStmt]) -> Result<()> {
        // A step over a value whose type is not known here (an untyped
        // parameter, or a local that differs between two paths of a function
        // body) has no carrier to grade. The carrier env would fall back to
        // Int for it, which is `Safe`; an unknown carrier is not.
        let unknown = body.iter().any(|stmt| match stmt {
            ReversibleStmt::AddAssign(target, expr) | ReversibleStmt::SubAssign(target, expr) => {
                self.env.get_var(target) == Some(&Type::Any)
                    || matches!(self.infer_data_expr(expr), Ok(Type::Any))
            }
            ReversibleStmt::If(_) => false,
        });
        if unknown {
            return Err(JtvError::EchoViolation(format!(
                "reverse block updates a value whose number system is not known at this \
                 point, so the step cannot be graded {}. Give the parameter a type, or \
                 bind a token with `reversible {{ }} -> tok`.",
                Echo::Safe
            )));
        }
        let aggregate = echo::classify_stmts_in_env(body, &self.carrier_env());
        if !aggregate.admissible_in_reverse() {
            return Err(JtvError::EchoViolation(format!(
                "reverse block has echo {aggregate}: it is not fully reversible. \
                 Reverse blocks may only contain {} statements (bijective +/-); \
                 lossy ({} / {}) operations are not invertible here.",
                Echo::Safe,
                Echo::Neutral,
                Echo::Breaking
            )));
        }
        Ok(())
    }

    /// Enforce the Echo admissibility rule for a `reversible { } -> tok` block
    /// (spec v2 §9) under the **residue-retaining** (Bennett) policy: the block
    /// is well-typed iff its aggregate echo is not `EchoBreaking` — i.e. every
    /// statement is either bijective (`EchoSafe`) or structured-loss
    /// (`EchoNeutral`) whose residue the bound token retains for a later
    /// `reverse tok`. Only `EchoBreaking` (total erasure) is rejected. This is
    /// the type-checker realisation of `blockEcho_admissibleWithResidue` in
    /// `jtv_proofs/JtvEcho.lean` (the v2 "(c)" Neutral bridge).
    fn check_echo_admissible_with_residue(&self, body: &[ReversibleStmt]) -> Result<()> {
        let aggregate = echo::classify_stmts_in_env(body, &self.carrier_env());
        if !aggregate.admissible_with_residue() {
            return Err(JtvError::EchoViolation(format!(
                "reversible block has echo {aggregate}: it destroys information. \
                 A `reversible {{ }} -> tok` block may contain {} and {} statements \
                 (the token retains the residue to invert them), but not {} \
                 (total erasure), which no token can recover.",
                Echo::Safe,
                Echo::Neutral,
                Echo::Breaking
            )));
        }
        Ok(())
    }

    /// Check one step, and give what it stores when a token is bound.
    fn check_reversible_stmt(
        &mut self,
        stmt: &ReversibleStmt,
        token_bound: bool,
    ) -> Result<Receipt> {
        match stmt {
            ReversibleStmt::AddAssign(target, expr) | ReversibleStmt::SubAssign(target, expr) => {
                self.own_target(target)?;
                let expr_ty = self.infer_data_expr(expr)?;
                let target_ty = match self.env.get_var(target) {
                    Some(ty) => ty.clone(),
                    None if token_bound => return Err(JtvError::UndefinedVariable(target.clone())),
                    None => Type::Any,
                };
                // ADR-0020 D2: a token's type says what the block did to each
                // variable, so the types have to be known. In a function body
                // no local type is known after the block, and none is claimed.
                if token_bound
                    && self.current_fn.is_none()
                    && (target_ty == Type::Any || expr_ty == Type::Any)
                {
                    return Err(unknown_in_block(target));
                }

                let Some(result_ty) = target_ty.add_result(&expr_ty) else {
                    return Err(JtvError::TypeError(format!(
                        "Cannot add {} to {}",
                        expr_ty, target_ty
                    )));
                };
                let receipt = match token_bound {
                    true => self.step_receipt(target, expr, [&target_ty, &expr_ty, &result_ty])?,
                    false => Receipt::default(),
                };
                // The step leaves the target in the carrier of the sum. Record
                // it, as a plain assignment would, so that a later reverse
                // block is graded against the carrier the variable now has:
                // after a token-bound `x += 0.5` an Int `x` holds a Float, and
                // a tokenless `reverse { x += 1 }` must not be graded as Int.
                // An `Any` target stays `Any`.
                if target_ty != Type::Any {
                    self.env.set_var(target.clone(), result_ty);
                }
                Ok(receipt)
            }
            ReversibleStmt::If(if_stmt) => {
                self.infer_control_expr(&if_stmt.condition)?;
                let branch = |stmts: &[ControlStmt], receipt: &mut Receipt, c: &mut Self| {
                    stmts.iter().try_for_each(|s| {
                        let part = c.check_branch_assignment(s, token_bound)?;
                        receipt.bits = receipt.bits.saturating_add(part.bits);
                        receipt.items.extend(part.items);
                        Ok(())
                    })
                };
                let other = if_stmt.else_branch.as_deref().unwrap_or(&[]);
                let (mut then_side, mut other_side) = (Receipt::default(), Receipt::default());
                self.check_paths(
                    [false; 2],
                    |c| branch(&if_stmt.then_branch, &mut then_side, c),
                    |c| branch(other, &mut other_side, c),
                )?;
                let mut receipt = Receipt::default();
                if token_bound {
                    receipt.branch(&if_stmt.condition, then_side, other_side);
                }
                Ok(receipt)
            }
        }
    }

    /// Infer the type of a Data expression
    pub fn infer_data_expr(&self, expr: &DataExpr) -> Result<Type> {
        match expr {
            DataExpr::Number(num) => Ok(self.number_type(num)),
            DataExpr::StringLit(_) => Ok(Type::String),
            DataExpr::Identifier(name) => {
                if self.host_use == HostUse::None && self.hosts.contains(name) {
                    return Err(JtvError::TypeError(format!(
                        "`{name}` is the host's, and JtV may not compute or decide anything \
                         from it as it stands. If JtV can check it, let it in with a claim: \
                         `x = claim {name} as root of n` or `x = claim {name} as part of v by 4`"
                    )));
                }
                self.env
                    .get_var(name)
                    .cloned()
                    .ok_or_else(|| match &self.current_fn {
                        Some((func, _)) => JtvError::TypeError(format!(
                            "function `{func}` reads `{name}`, which is neither a parameter \
                             nor a local assigned on every path before this point; a function \
                             body sees only its own parameters and locals (ADR-0017)"
                        )),
                        None => JtvError::UndefinedVariable(name.clone()),
                    })
            }
            DataExpr::Add(left, right) => {
                let left_ty = self.infer_data_expr(left)?;
                let right_ty = self.infer_data_expr(right)?;

                left_ty.add_result(&right_ty).ok_or_else(|| {
                    JtvError::TypeError(format!("Cannot add {} and {}", left_ty, right_ty))
                })
            }
            DataExpr::Negate(inner) => {
                let inner_ty = self.infer_data_expr(inner)?;
                inner_ty
                    .negate_result()
                    .ok_or_else(|| JtvError::TypeError(format!("Cannot negate {}", inner_ty)))
            }
            DataExpr::FunctionCall(call) => {
                // Try qualified name first (Module::func), then unqualified
                let qualified = call.qualified_name();
                let func_info = self
                    .env
                    .get_func(&qualified)
                    .or_else(|| self.env.get_func(&call.name));

                if let Some((param_types, ret_ty, purity)) = func_info {
                    // Harvard Architecture enforcement: Data expressions
                    // may ONLY call Pure or Total functions. Impure functions
                    // could loop or perform IO, breaking the Totality guarantee
                    // that makes code injection grammatically impossible.
                    let purity = purity.clone();
                    let ret_ty = ret_ty.clone();
                    let param_types = param_types.clone();

                    if purity == Purity::Impure {
                        return Err(JtvError::PurityViolation(format!(
                            "Data expression calls impure function '{}'. \
                             Only @pure or @total functions may be called \
                             from data expressions (Harvard Architecture rule)",
                            call.qualified_name()
                        )));
                    }

                    // Check argument count
                    if call.args.len() != param_types.len() {
                        return Err(JtvError::ArityMismatch {
                            expected: param_types.len(),
                            got: call.args.len(),
                        });
                    }

                    // Check argument types
                    for (arg, expected_ty) in call.args.iter().zip(param_types.iter()) {
                        let arg_ty = self.infer_data_expr(arg)?;
                        refuse_token(&arg_ty, "passed to a function")?;
                        // The interpreter binds the argument value to the
                        // parameter unchanged. A parameter therefore holds its
                        // declared type only when the argument has exactly that
                        // type; a parameter with no annotation (`Any`) claims
                        // nothing (H29; `Jtv.ReturnType` `Fits`, `args-sound`).
                        if *expected_ty != Type::Any && arg_ty != *expected_ty {
                            return Err(JtvError::TypeError(format!(
                                "Expected {}, got {}",
                                expected_ty, arg_ty
                            )));
                        }
                    }

                    self.hold(self.keeps.get(&call.name).copied().unwrap_or(0));
                    Ok(ret_ty)
                } else if let Some((params, ret)) = self.externs.get(&call.name) {
                    if self.host_use != HostUse::Ask {
                        return Err(JtvError::TypeError(format!(
                            "`{0}` asks the host. Give the answer a name of the host's first: \
                             `host h = {0}(...)`",
                            call.name
                        )));
                    }
                    if call.args.len() != params.len() {
                        return Err(JtvError::ArityMismatch {
                            expected: params.len(),
                            got: call.args.len(),
                        });
                    }
                    for (arg, expected) in call.args.iter().zip(params) {
                        let ty = self.infer_data_expr(arg)?;
                        refuse_token(&ty, "passed to the host")?;
                        if *expected != Type::Any && ty != Type::Any && ty != *expected {
                            return Err(JtvError::TypeError(format!(
                                "Expected {expected}, got {ty}"
                            )));
                        }
                    }
                    Ok(ret.clone())
                } else {
                    Err(JtvError::UndefinedFunction(qualified))
                }
            }
            DataExpr::List(elements) => {
                if elements.is_empty() {
                    Ok(Type::List(Box::new(Type::Any)))
                } else {
                    let first_ty = self.infer_data_expr(&elements[0])?;
                    refuse_token(&first_ty, "put in a list")?;
                    // Check all elements have compatible types
                    for elem in &elements[1..] {
                        let elem_ty = self.infer_data_expr(elem)?;
                        if !elem_ty.coercible_to(&first_ty) && !first_ty.coercible_to(&elem_ty) {
                            return Err(JtvError::TypeError(format!(
                                "List elements must have consistent types: {} vs {}",
                                first_ty, elem_ty
                            )));
                        }
                    }
                    Ok(Type::List(Box::new(first_ty)))
                }
            }
            DataExpr::Tuple(elements) => {
                let types: Result<Vec<Type>> =
                    elements.iter().map(|e| self.infer_data_expr(e)).collect();
                let types = types?;
                for ty in &types {
                    refuse_token(ty, "put in a tuple")?;
                }
                Ok(Type::Tuple(types))
            }
        }
    }

    fn infer_control_expr(&self, expr: &ControlExpr) -> Result<Type> {
        match expr {
            ControlExpr::Data(data) => self.infer_data_expr(data),
            ControlExpr::Comparison(left, _, right) => {
                self.infer_data_expr(left)?;
                self.infer_data_expr(right)?;
                Ok(Type::Bool)
            }
            ControlExpr::Logical(left, _, right) => {
                self.infer_control_expr(left)?;
                self.infer_control_expr(right)?;
                Ok(Type::Bool)
            }
            ControlExpr::Not(inner) => {
                self.infer_control_expr(inner)?;
                Ok(Type::Bool)
            }
        }
    }

    fn number_type(&self, num: &Number) -> Type {
        match num {
            Number::Int(_) => Type::Int,
            Number::Float(_) => Type::Float,
            Number::Rational(_, _) => Type::Rational,
            Number::Complex(_, _) => Type::Complex,
            Number::Hex(_) => Type::Hex,
            Number::Binary(_) => Type::Binary,
            Number::Symbolic(_) => Type::Symbolic,
        }
    }
}

/// A token cannot be copied (ADR-0020 D3) or cross a function boundary (D6).
fn refuse_token(ty: &Type, what: &str) -> Result<()> {
    match ty {
        Type::Token(..) => Err(JtvError::TypeError(format!(
            "a reversal token may not be {what}"
        ))),
        _ => Ok(()),
    }
}

/// The error for a recorded step whose types are not known.
fn unknown_in_block(target: &str) -> JtvError {
    JtvError::TypeError(format!(
        "a reversible block with a token updates `{target}`, but the type of `{target}` or of \
         the value is not known at this point, so the token cannot say what to restore"
    ))
}

fn live_or_not(tok: &str, ty: Option<&Type>) -> String {
    match ty {
        Some(ty @ Type::Token(..)) => format!("`{tok}` live as {ty}"),
        _ => format!("`{tok}` not live"),
    }
}

/// The variables a reversible block records, sorted, without repeats: the targets of its steps and of the assignments in its branches.
fn block_targets(body: &[ReversibleStmt]) -> Vec<&String> {
    let mut targets = Vec::new();
    for stmt in body {
        match stmt {
            ReversibleStmt::AddAssign(x, _) | ReversibleStmt::SubAssign(x, _) => targets.push(x),
            ReversibleStmt::If(if_stmt) => targets.extend(
                if_stmt
                    .then_branch
                    .iter()
                    .chain(if_stmt.else_branch.iter().flatten())
                    .filter_map(|stmt| match stmt {
                        ControlStmt::Assignment(assign) => Some(&assign.target),
                        _ => None,
                    }),
            ),
        }
    }
    targets.sort();
    targets.dedup();
    targets
}

/// The numeric carrier of a type, or `None` for a non-numeric or
/// not-yet-inferred (`Any`) type.
fn numeric_carrier(ty: &Type) -> Option<BasicType> {
    Some(match ty {
        Type::Int => BasicType::Int,
        Type::Float => BasicType::Float,
        Type::Rational => BasicType::Rational,
        Type::Complex => BasicType::Complex,
        Type::Hex => BasicType::Hex,
        Type::Binary => BasicType::Binary,
        Type::Symbolic => BasicType::Symbolic,
        Type::String => BasicType::String,
        _ => return None,
    })
}

impl Default for TypeChecker {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_program;

    #[test]
    fn test_simple_type_check() {
        let code = "x = 5 + 3";
        let program = parse_program(code).unwrap();
        let mut checker = TypeChecker::new();
        assert!(checker.check_program(&program).is_ok());
    }

    #[test]
    fn test_different_types() {
        // Test that different variables can have different number types
        let code = r#"
            x = 5
            y = 3.14
        "#;
        let program = parse_program(code).unwrap();
        let mut checker = TypeChecker::new();
        // This should succeed - different variables can have different types
        assert!(checker.check_program(&program).is_ok());
    }

    #[test]
    fn test_function_type_check() {
        let code = r#"
            fn add(a: Int, b: Int): Int {
                return a + b
            }
        "#;
        let program = parse_program(code).unwrap();
        let mut checker = TypeChecker::new();
        assert!(checker.check_program(&program).is_ok());
    }

    #[test]
    fn test_reverse_block_rejects_self_reference() {
        // A plain `reverse { }` block is Safe-only: a self-referential statement
        // (EchoNeutral, `x += x`) is rejected because, without a token, its
        // residue is not available to invert from. With a token the
        // `reversible { } -> tok` form admits it — see the residue tests below.
        use crate::ast::*;
        let mut checker = TypeChecker::new();
        let block = ReverseBlock {
            body: vec![ReversibleStmt::AddAssign(
                "x".to_string(),
                DataExpr::Identifier("x".to_string()),
            )],
        };
        let stmt = ControlStmt::ReverseBlock(block);
        let result = checker.check_control_stmt(&stmt);
        assert!(matches!(result, Err(JtvError::EchoViolation(_))));
    }

    #[test]
    fn test_reverse_block_accepts_safe_echo() {
        use crate::ast::*;
        let mut checker = TypeChecker::new();
        checker.env.set_var("x".to_string(), Type::Int);
        let block = ReverseBlock {
            body: vec![ReversibleStmt::AddAssign(
                "x".to_string(),
                DataExpr::Number(Number::Int(5)),
            )],
        };
        let stmt = ControlStmt::ReverseBlock(block);
        assert!(checker.check_control_stmt(&stmt).is_ok());
    }

    #[test]
    fn test_reverse_block_rejects_float_carrier() {
        // Carrier-aware Safe-only gate: `reverse { x += 5.0 }` over a FLOAT `x`
        // is rejected even with no self-reference, because float reverse-add is
        // lossy (IEEE-754 non-associative) — EchoNeutral, not Safe (ADR-0010).
        use crate::ast::*;
        let mut checker = TypeChecker::new();
        checker.env.set_var("x".to_string(), Type::Float);
        let block = ReverseBlock {
            body: vec![ReversibleStmt::AddAssign(
                "x".to_string(),
                DataExpr::Number(Number::Float(5.0)),
            )],
        };
        assert!(matches!(
            checker.check_control_stmt(&ControlStmt::ReverseBlock(block)),
            Err(JtvError::EchoViolation(_))
        ));
        // Contrast: the same block shape over an INT `x` is admissible.
        let mut checker2 = TypeChecker::new();
        checker2.env.set_var("x".to_string(), Type::Int);
        let block2 = ReverseBlock {
            body: vec![ReversibleStmt::AddAssign(
                "x".to_string(),
                DataExpr::Number(Number::Int(5)),
            )],
        };
        assert!(checker2
            .check_control_stmt(&ControlStmt::ReverseBlock(block2))
            .is_ok());
    }

    #[test]
    fn test_reverse_block_rejects_inferred_float_local() {
        // The soundness slice, end-to-end: a float *local* carries no annotation,
        // but `x = 2.5` infers `x : Float` into the env, so the following
        // `reverse { x += 1.0 }` is correctly rejected — whereas the shape-only
        // classifier would have wrongly Safe-admitted it.
        use crate::ast::*;
        let mut checker = TypeChecker::new();
        let assign = ControlStmt::Assignment(Assignment {
            target: "x".to_string(),
            value: Expr::Data(DataExpr::Number(Number::Float(2.5))),
        });
        assert!(checker.check_control_stmt(&assign).is_ok());
        let block = ControlStmt::ReverseBlock(ReverseBlock {
            body: vec![ReversibleStmt::AddAssign(
                "x".to_string(),
                DataExpr::Number(Number::Float(1.0)),
            )],
        });
        assert!(matches!(
            checker.check_control_stmt(&block),
            Err(JtvError::EchoViolation(_))
        ));
    }

    #[test]
    fn test_reversible_token_admits_float_carrier() {
        // Float routes to the token policy: `reversible { x += 1.0 } -> tok` over
        // a float `x` is ADMITTED (the token retains the rounding residue), even
        // though plain `reverse {}` rejects it. Only EchoBreaking is rejected.
        use crate::ast::*;
        let mut checker = TypeChecker::new();
        checker.env.set_var("x".to_string(), Type::Float);
        let block = ReversibleBlockStmt {
            keeping: vec![ControlExpr::Data(DataExpr::Identifier("x".to_string()))],
            body: vec![ReversibleStmt::AddAssign(
                "x".to_string(),
                DataExpr::Number(Number::Float(1.0)),
            )],
            token_binding: Some("tok".to_string()),
        };
        assert!(checker
            .check_control_stmt(&ControlStmt::ReversibleBlock(block))
            .is_ok());
    }

    // Build a function whose inferred echo is Neutral: a self-referential
    // `reversible { x += x } -> tok` over a prior local `x`.
    fn neutral_function(annotation: Option<Echo>) -> Program {
        use crate::ast::*;
        Program {
            statements: vec![TopLevel::Function(FunctionDecl {
                name: "f".to_string(),
                params: vec![],
                return_type: None,
                purity: Purity::Impure,
                echo_annotation: annotation,
                epi_annotation: None,
                keeps: Some(64),
                body: vec![
                    ControlStmt::Assignment(Assignment {
                        target: "x".to_string(),
                        value: Expr::Data(DataExpr::Number(Number::Int(0))),
                    }),
                    ControlStmt::ReversibleBlock(ReversibleBlockStmt {
                        keeping: vec![ControlExpr::Data(DataExpr::Identifier("x".to_string()))],
                        body: vec![ReversibleStmt::AddAssign(
                            "x".to_string(),
                            DataExpr::Identifier("x".to_string()),
                        )],
                        token_binding: Some("tok".to_string()),
                    }),
                    ControlStmt::AbandonToken("tok".to_string()),
                ],
            })],
        }
    }

    #[test]
    fn echo_annotation_upper_bound_accepts_over_declaration() {
        // inferred Neutral ⊑ annotated Neutral (exact) and ⊑ Breaking (looser) → ok.
        for ann in [Echo::Neutral, Echo::Breaking] {
            let program = neutral_function(Some(ann));
            assert!(TypeChecker::new().check_program(&program).is_ok());
        }
    }

    #[test]
    fn echo_annotation_upper_bound_rejects_under_declaration() {
        // @echo(Safe) on a Neutral function: Neutral ⋢ Safe → rejected.
        let program = neutral_function(Some(Echo::Safe));
        assert!(matches!(
            TypeChecker::new().check_program(&program),
            Err(JtvError::EchoViolation(_))
        ));
    }

    #[test]
    fn echo_annotation_absent_is_unconstrained() {
        // No annotation → no ceiling check; the Neutral function type-checks.
        assert!(TypeChecker::new()
            .check_program(&neutral_function(None))
            .is_ok());
    }

    #[test]
    fn epi_annotation_upper_bound_accepts_over_declaration() {
        // An Opaque function (output independent of inputs) passes under any ceiling.
        for ann in ["Opaque", "Partial", "Transparent"] {
            let src = format!("@epi({ann}) fn f(x: Int): Int {{ return 0 }}");
            let program = parse_program(&src).unwrap();
            assert!(
                TypeChecker::new().check_program(&program).is_ok(),
                "@epi({ann}) over an Opaque function should pass"
            );
        }
    }

    #[test]
    fn epi_annotation_upper_bound_rejects_under_declaration() {
        // Returning a parameter is Transparent; @epi(Opaque|Partial) under-declares.
        for ann in ["Opaque", "Partial"] {
            let src = format!("@epi({ann}) fn f(x: Int): Int {{ return x }}");
            let program = parse_program(&src).unwrap();
            assert!(
                matches!(
                    TypeChecker::new().check_program(&program),
                    Err(JtvError::EchoViolation(_))
                ),
                "@epi({ann}) over a Transparent function should reject"
            );
        }
    }

    #[test]
    fn graded_function_type_is_covariant_in_the_grade() {
        use crate::ast::*;
        let fn_ty = |echo: Option<Echo>| {
            Type::Function(
                vec![Type::Int],
                Box::new(Type::Int),
                EffectGrade { echo, epi: None },
            )
        };
        // Safe ⊑ Neutral: a less-lossy function is usable where more loss is allowed.
        assert!(fn_ty(Some(Echo::Safe)).coercible_to(&fn_ty(Some(Echo::Neutral))));
        // Neutral ⋢ Safe: not the other way.
        assert!(!fn_ty(Some(Echo::Neutral)).coercible_to(&fn_ty(Some(Echo::Safe))));
        // An unconstrained target accepts anything.
        assert!(fn_ty(Some(Echo::Breaking)).coercible_to(&fn_ty(None)));
        // An unconstrained source cannot satisfy a specific ceiling.
        assert!(!fn_ty(None).coercible_to(&fn_ty(Some(Echo::Safe))));
        // Identical grades coerce (via ==).
        assert!(fn_ty(Some(Echo::Neutral)).coercible_to(&fn_ty(Some(Echo::Neutral))));
    }

    #[test]
    fn test_reversible_block_with_token_admits_self_reference() {
        // A `reversible { x += x } -> tok` block retains a residue (token) for
        // the self-referential (EchoNeutral) statement, so a later `reverse tok`
        // inverts it (Bennett). Under the residue policy it is ADMITTED — only
        // EchoBreaking (total erasure) is rejected. The v2 "(c)" Neutral bridge;
        // contrast `test_reverse_block_rejects_self_reference` (no token).
        use crate::ast::*;
        let mut checker = TypeChecker::new();
        checker.env.set_var("x".to_string(), Type::Int);
        let block = ReversibleBlockStmt {
            keeping: vec![ControlExpr::Data(DataExpr::Identifier("x".to_string()))],
            body: vec![ReversibleStmt::AddAssign(
                "x".to_string(),
                DataExpr::Identifier("x".to_string()),
            )],
            token_binding: Some("tok".to_string()),
        };
        let stmt = ControlStmt::ReversibleBlock(block);
        assert!(checker.check_control_stmt(&stmt).is_ok());
    }

    #[test]
    fn test_reversible_block_accepts_safe_echo() {
        use crate::ast::*;
        let mut checker = TypeChecker::new();
        checker.env.set_var("x".to_string(), Type::Int);
        let block = ReversibleBlockStmt {
            keeping: vec![],
            body: vec![ReversibleStmt::AddAssign(
                "x".to_string(),
                DataExpr::Number(Number::Int(5)),
            )],
            token_binding: Some("tok".to_string()),
        };
        let stmt = ControlStmt::ReversibleBlock(block);
        assert!(checker.check_control_stmt(&stmt).is_ok());
    }

    #[test]
    fn test_reversible_block_without_token_rejects_self_reference() {
        // Without a bound token there is no retained residue to invert from, so
        // a tokenless `reversible { x += x }` falls back to the Safe-only policy
        // and the self-referential (EchoNeutral) statement is rejected — the
        // token is exactly what unlocks the Neutral tier.
        use crate::ast::*;
        let mut checker = TypeChecker::new();
        let block = ReversibleBlockStmt {
            keeping: vec![],
            body: vec![ReversibleStmt::AddAssign(
                "x".to_string(),
                DataExpr::Identifier("x".to_string()),
            )],
            token_binding: None,
        };
        let stmt = ControlStmt::ReversibleBlock(block);
        let result = checker.check_control_stmt(&stmt);
        assert!(matches!(result, Err(JtvError::EchoViolation(_))));
    }

    #[test]
    fn test_coercion() {
        let code = r#"
            x = 5
            y = 3.14
            z = x + y
        "#;
        let program = parse_program(code).unwrap();
        let mut checker = TypeChecker::new();
        // Int + Float should coerce to Float
        assert!(checker.check_program(&program).is_ok());
    }
}

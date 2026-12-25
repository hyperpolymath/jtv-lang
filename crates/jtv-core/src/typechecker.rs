// Type checker for JtV
// Implements static type checking for the 7 number systems and compound types

use crate::ast::*;
use crate::echo::{self, Echo};
use crate::effect;
use crate::error::{JtvError, Result};
use std::collections::HashMap;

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
    Any, // For type inference placeholder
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

/// The variable types where two paths through a function body meet. A
/// variable survives only when both paths assign it, so a read after the
/// join never falls through to a caller's frame (ADR-0017 D5), and it keeps
/// a type only when the paths agree; otherwise its type is unknown.
fn join_vars(a: &HashMap<String, Type>, b: &HashMap<String, Type>) -> HashMap<String, Type> {
    a.iter()
        .filter_map(|(name, ty)| {
            let other = b.get(name)?;
            let joined = if ty == other { ty.clone() } else { Type::Any };
            Some((name.clone(), joined))
        })
        .collect()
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

/// What one token-bound block did to the types of its direct targets:
/// `(target, type before the block, type after it)`.
type TokenRecord = Vec<(String, Type, Type)>;

/// Type checker for JtV programs
pub struct TypeChecker {
    env: TypeEnv,
    errors: Vec<JtvError>,
    /// For each reversal token name, the records of every block the live
    /// token may have come from. A record holds, for each direct target of its
    /// block, the type the target had before the block and the type the block
    /// left it with. `reverse tok` restores the old value at run time, carrier
    /// included, so the checker restores the type with it, but only while the
    /// target still has the type the block left.
    ///
    /// There is more than one record when a block that may not run (one in a
    /// branch or a loop) binds a name that already has a record: the token is
    /// then the new one on the path where the block ran and the old one
    /// otherwise.
    token_types: HashMap<String, Vec<TokenRecord>>,
    /// While an `if` inside a token-bound block is being checked: the targets
    /// that block records, with the type each must keep. Empty otherwise.
    guarded: Vec<(String, Type)>,
    /// How many branches or loop bodies enclose the statement being checked.
    /// Inside one, a statement may or may not run.
    conditional_depth: usize,
    /// While a function body is being checked: the function's name and the
    /// return type it declares (`Unit` when it declares none). `None` at top
    /// level.
    current_fn: Option<(String, Type)>,
}

/// The variables that assignments directly in the branches of a reversible
/// `if` set. The runtime refuses any other statement there.
fn branch_targets(if_stmt: &IfStmt) -> impl Iterator<Item = &String> {
    if_stmt
        .then_branch
        .iter()
        .chain(if_stmt.else_branch.iter().flatten())
        .filter_map(|stmt| match stmt {
            ControlStmt::Assignment(assign) => Some(&assign.target),
            _ => None,
        })
}

impl TypeChecker {
    pub fn new() -> Self {
        TypeChecker {
            env: TypeEnv::new(),
            errors: vec![],
            token_types: HashMap::new(),
            guarded: Vec::new(),
            conditional_depth: 0,
            current_fn: None,
        }
    }

    /// Check a complete program
    pub fn check_program(&mut self, program: &Program) -> Result<()> {
        // First pass: collect function signatures
        for stmt in &program.statements {
            if let TopLevel::Function(func) = stmt {
                self.register_function(func)?;
            }
        }

        // Second pass: type check everything
        for stmt in &program.statements {
            self.check_top_level(stmt)?;
        }

        // Third pass: Echo + Epistemic annotation check (ADR-0009 D1/D2, upper-bound).
        self.check_effect_annotations(program)?;

        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(self.errors[0].clone())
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
            TopLevel::Import(_) => Ok(()), // Imports handled separately
            TopLevel::Function(func) => self.check_function(func),
            TopLevel::Control(stmt) => {
                self.check_control_stmt(stmt)?;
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
        // Token records are scoped like variables: a block in this body must
        // not replace or consume the record of an outer token of the same
        // name.
        let old_tokens = self.token_types.clone();

        // A body sees its parameters and its own locals, nothing else
        // (ADR-0017 D1, D5). The interpreter still scopes dynamically, so a
        // name the body does not bind would be read from whichever caller's
        // frame or global holds it, with whatever type that has.
        self.env.vars.clear();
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

        // Restore environment
        self.current_fn = outer_fn;
        self.env = old_env;
        self.token_types = old_tokens;
        checked
    }

    /// Check the statements of a branch or a loop body, which may not run.
    fn check_conditional_body(&mut self, stmts: &[ControlStmt]) -> Result<()> {
        self.conditional_depth += 1;
        let checked = stmts
            .iter()
            .try_for_each(|stmt| self.check_control_stmt(stmt));
        self.conditional_depth -= 1;
        checked
    }

    /// Give `name` the type `ty`, unless `name` is a guarded target and `ty`
    /// is not the type it must keep.
    ///
    /// An assignment in an `if` branch of a token-bound block may not run. If
    /// it gives a recorded target another type, the types the block leaves
    /// depend on which path ran, and no single recorded type is right. The
    /// check is made at every statement that sets a type, on every path, not
    /// on the net effect of the `if`: an `else` branch that sets the type back
    /// does not undo what the `then` branch did at run time.
    fn set_var_guarded(&mut self, name: &str, ty: Type) -> Result<()> {
        if let Some((_, kept)) = self.guarded.iter().find(|(target, _)| target == name) {
            if *kept != ty {
                return Err(JtvError::TypeError(format!(
                    "an `if` branch in a reversible block gives `{name}` the type {ty}, \
                     but the block also updates `{name}` (type {kept}) with `+=` or `-=`; \
                     reversing the block's token could not restore it"
                )));
            }
        }
        self.env.set_var(name.to_string(), ty);
        Ok(())
    }

    fn check_control_stmt(&mut self, stmt: &ControlStmt) -> Result<()> {
        self.check_control_stmt_typed(stmt)?;
        // Inside a function body the interpreter runs a reversible block, and
        // `reverse tok`, on a copy of the globals and then writes every global
        // into the current frame. Afterwards any local may hold a global's
        // value, so no local type is known.
        if self.current_fn.is_some()
            && matches!(
                stmt,
                ControlStmt::ReverseBlock(_)
                    | ControlStmt::ReversibleBlock(_)
                    | ControlStmt::ReverseToken(_)
            )
        {
            for ty in self.env.vars.values_mut() {
                *ty = Type::Any;
            }
        }
        Ok(())
    }

    /// Check a loop body in a function to a fixed point. The body may run any
    /// number of times, including none, so the types at the head of the loop
    /// are the join of the types before it and the types after an iteration.
    /// Each round keeps or weakens the head, so the rounds end.
    fn check_loop(&mut self, loop_var: Option<&str>, body: &[ControlStmt]) -> Result<()> {
        let mut head = self.env.vars.clone();
        let tokens = self.token_types.clone();
        loop {
            self.env.vars = head.clone();
            self.token_types = tokens.clone();
            if let Some(var) = loop_var {
                self.set_var_guarded(var, Type::Int)?;
            }
            self.check_conditional_body(body)?;
            let joined = join_vars(&head, &self.env.vars);
            if joined == head {
                self.env.vars = joined;
                return Ok(());
            }
            head = joined;
        }
    }

    fn check_control_stmt_typed(&mut self, stmt: &ControlStmt) -> Result<()> {
        match stmt {
            ControlStmt::Assignment(assign) => {
                let ty = match &assign.value {
                    Expr::Data(expr) => self.infer_data_expr(expr)?,
                    Expr::Control(expr) => self.infer_control_expr(expr)?,
                };
                self.set_var_guarded(&assign.target, ty)
            }
            ControlStmt::If(if_stmt) => {
                // Condition must be evaluable
                self.infer_control_expr(&if_stmt.condition)?;

                // At top level the checker keeps the last assignment it saw
                // on any path (hole H28). In a function body the two paths
                // are joined, so a declared return type holds on both.
                if self.current_fn.is_none() {
                    self.check_conditional_body(&if_stmt.then_branch)?;
                    if let Some(else_branch) = &if_stmt.else_branch {
                        self.check_conditional_body(else_branch)?;
                    }
                    return Ok(());
                }
                let before = self.env.vars.clone();
                self.check_conditional_body(&if_stmt.then_branch)?;
                let after_then = std::mem::replace(&mut self.env.vars, before);
                if let Some(else_branch) = &if_stmt.else_branch {
                    self.check_conditional_body(else_branch)?;
                }
                self.env.vars = join_vars(&after_then, &self.env.vars);
                Ok(())
            }
            ControlStmt::While(while_stmt) => {
                self.infer_control_expr(&while_stmt.condition)?;
                if self.current_fn.is_some() {
                    return self.check_loop(None, &while_stmt.body);
                }
                self.check_conditional_body(&while_stmt.body)
            }
            ControlStmt::For(for_stmt) => {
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

                if self.current_fn.is_some() {
                    return self.check_loop(Some(&for_stmt.variable), &for_stmt.body);
                }

                // Loop variable is Int
                self.set_var_guarded(&for_stmt.variable, Type::Int)?;

                self.check_conditional_body(&for_stmt.body)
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
                }
                Ok(())
            }
            ControlStmt::Print(exprs) => {
                for expr in exprs {
                    self.infer_data_expr(expr)?;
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
                    self.check_reversible_stmt(stmt)?;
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
                // The types the block's targets have now, which is what
                // `reverse tok` will bring back. Direct `+=`/`-=` steps and
                // assignments in `if` branches are both recorded at run time.
                let mut before: Vec<(String, Type)> = Vec::new();
                for stmt in &rb.body {
                    match stmt {
                        ReversibleStmt::AddAssign(target, _)
                        | ReversibleStmt::SubAssign(target, _) => {
                            if let Some(ty) = self.env.get_var(target) {
                                before.push((target.clone(), ty.clone()));
                            }
                        }
                        ReversibleStmt::If(if_stmt) => {
                            for target in branch_targets(if_stmt) {
                                match self.env.get_var(target) {
                                    // In a function body every local becomes
                                    // `Any` after the block, so an `Any`
                                    // target needs no guard there.
                                    Some(Type::Any) if self.current_fn.is_some() => {}
                                    Some(ty) => before.push((target.clone(), ty.clone())),
                                    // With no old value there is nothing for
                                    // `reverse tok` to restore.
                                    None if rb.token_binding.is_some() => {
                                        return Err(JtvError::UndefinedVariable(target.clone()))
                                    }
                                    None => {}
                                }
                            }
                        }
                    }
                }
                for stmt in &rb.body {
                    // Only token-bound blocks restore types at `reverse tok`,
                    // so only their `if` statements are guarded (see
                    // `set_var_guarded`). Each recorded target must keep, on
                    // every path through the `if`, the type it has when the
                    // `if` begins.
                    if rb.token_binding.is_some() && matches!(stmt, ReversibleStmt::If(_)) {
                        let kept: Vec<(String, Type)> = before
                            .iter()
                            .filter_map(|(target, _)| {
                                Some((target.clone(), self.env.get_var(target)?.clone()))
                            })
                            .collect();
                        // A token-bound block nested in a branch of another
                        // adds its guards to the enclosing ones; it does not
                        // replace them. The enclosing entries stay first,
                        // because `set_var_guarded` takes the first match.
                        let mut scoped = self.guarded.clone();
                        scoped.extend(kept);
                        let outer = std::mem::replace(&mut self.guarded, scoped);
                        let checked = self.check_reversible_stmt(stmt);
                        self.guarded = outer;
                        checked?;
                    } else {
                        self.check_reversible_stmt(stmt)?;
                    }
                }
                if let Some(tok) = &rb.token_binding {
                    // One entry per target, however many steps update it:
                    // every entry holds the type before the whole block, and
                    // a second one would be compared with the type the first
                    // had just restored.
                    let mut recorded: TokenRecord = Vec::new();
                    for (target, ty) in before {
                        if recorded.iter().any(|(seen, _, _)| *seen == target) {
                            continue;
                        }
                        if let Some(after) = self.env.get_var(&target).cloned() {
                            recorded.push((target, ty, after));
                        }
                    }
                    // Where this block is sure to run, the name now holds its
                    // token and nothing else. In a branch or a loop it may not
                    // run, and a token bound earlier under the same name may
                    // still be the live one, so its record is kept alongside.
                    let live = self.token_types.entry(tok.clone()).or_default();
                    if self.conditional_depth == 0 {
                        live.clear();
                    }
                    live.push(recorded);
                }
                Ok(())
            }
            ControlStmt::ReverseToken(tok) => {
                // tok must be bound; we can't verify it's a ReversalToken statically
                // (the variable may be assigned at runtime). Accept unconditionally.
                //
                // Reversing restores each target's old value and carrier, so
                // its type goes back too. Leaving the promoted type in place
                // is unsound, not merely strict: after `Int += 1/2` and
                // `reverse tok` the variable is an Int again, and a tokenless
                // `reverse { x += 1/2 }` graded as Rational += Rational would
                // be admitted while it promotes at run time. Every entry was
                // read before the block's first step.
                //
                // That holds only while the target still has the type the
                // block left it with. If it was reassigned to another type in
                // between, the recorded inverse is applied to a value the block
                // never produced, and the carrier it leaves depends on which
                // inverse was recorded: a snapshot brings back the old carrier,
                // an arithmetic inverse keeps the new one. The checker cannot
                // tell which, so it rejects the reversal instead of guessing.
                //
                // The record is dropped only where this statement is sure to
                // run. In a branch or a loop the token may still be live
                // afterwards, and a later `reverse tok` must be checked
                // against the same record. On the path where this one did
                // run, that later reversal fails at run time (the token is
                // gone), so keeping the record admits nothing wrong.
                let sure_to_run = self.conditional_depth == 0;
                let records = if sure_to_run {
                    self.token_types.remove(tok)
                } else {
                    self.token_types.get(tok).cloned()
                }
                .unwrap_or_default();
                // The type afterwards is known exactly only when this
                // reversal is sure to run and the token can have come from
                // one block only. Otherwise it depends on the path: on
                // whether the reversal ran, or on which block bound the
                // token. That is harmless only if no candidate block changed
                // a type, so that every path leaves the same types.
                let one_candidate = records.len() == 1;
                for recorded in records {
                    if !sure_to_run || !one_candidate {
                        if let Some((target, before, after)) =
                            recorded.iter().find(|(_, before, after)| before != after)
                        {
                            let why = if sure_to_run {
                                "the token may come from more than one reversible block"
                            } else {
                                "whether this reversal runs is not known when checking"
                            };
                            return Err(JtvError::TypeError(format!(
                                "cannot reverse `{tok}` here: a block that binds it changed \
                                 `{target}` from {before} to {after}, and {why}"
                            )));
                        }
                    }
                    for (target, before, after) in recorded {
                        if self.env.get_var(&target) != Some(&after) {
                            return Err(JtvError::TypeError(format!(
                                "cannot reverse `{tok}`: `{target}` had type {after} when its \
                                 reversible block ended and has been given another type since"
                            )));
                        }
                        self.set_var_guarded(&target, before)?;
                    }
                }
                Ok(())
            }
            ControlStmt::AbandonToken(tok) => {
                // An abandoned token is never reversed, so its record is dead,
                // but only where the `abandon` is sure to run. In a branch or
                // a loop the token may still be live afterwards; dropping the
                // record there would let a later `reverse tok` bring back a
                // type the checker no longer knows about. On the path where
                // the `abandon` did run, that reversal fails at run time.
                if self.conditional_depth == 0 {
                    self.token_types.remove(tok);
                }
                Ok(())
            }
            ControlStmt::Block(stmts) => {
                for stmt in stmts {
                    self.check_control_stmt(stmt)?;
                }
                Ok(())
            }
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

    fn check_reversible_stmt(&mut self, stmt: &ReversibleStmt) -> Result<()> {
        match stmt {
            ReversibleStmt::AddAssign(target, expr) | ReversibleStmt::SubAssign(target, expr) => {
                let expr_ty = self.infer_data_expr(expr)?;
                let target_ty = self.env.get_var(target).cloned().unwrap_or(Type::Any);

                let Some(result_ty) = target_ty.add_result(&expr_ty) else {
                    return Err(JtvError::TypeError(format!(
                        "Cannot add {} to {}",
                        expr_ty, target_ty
                    )));
                };
                // The step leaves the target in the carrier of the sum. Record
                // it, as a plain assignment would, so that a later reverse
                // block is graded against the carrier the variable now has:
                // after a token-bound `x += 0.5` an Int `x` holds a Float, and
                // a tokenless `reverse { x += 1 }` must not be graded as Int.
                // An `Any` target stays `Any`. `reverse tok` restores the old
                // value and carrier at run time, and the `ReverseToken` arm
                // restores the type to match.
                if target_ty != Type::Any {
                    self.set_var_guarded(target, result_ty)?;
                }
                Ok(())
            }
            ReversibleStmt::If(if_stmt) => {
                self.infer_control_expr(&if_stmt.condition)?;
                self.check_conditional_body(&if_stmt.then_branch)?;
                if let Some(else_branch) = &if_stmt.else_branch {
                    self.check_conditional_body(else_branch)?;
                }
                Ok(())
            }
        }
    }

    /// Infer the type of a Data expression
    pub fn infer_data_expr(&self, expr: &DataExpr) -> Result<Type> {
        match expr {
            DataExpr::Number(num) => Ok(self.number_type(num)),
            DataExpr::StringLit(_) => Ok(Type::String),
            DataExpr::Identifier(name) => {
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

                    Ok(ret_ty)
                } else {
                    Err(JtvError::UndefinedFunction(qualified))
                }
            }
            DataExpr::List(elements) => {
                if elements.is_empty() {
                    Ok(Type::List(Box::new(Type::Any)))
                } else {
                    let first_ty = self.infer_data_expr(&elements[0])?;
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
                Ok(Type::Tuple(types?))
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
                body: vec![
                    ControlStmt::Assignment(Assignment {
                        target: "x".to_string(),
                        value: Expr::Data(DataExpr::Number(Number::Int(0))),
                    }),
                    ControlStmt::ReversibleBlock(ReversibleBlockStmt {
                        body: vec![ReversibleStmt::AddAssign(
                            "x".to_string(),
                            DataExpr::Identifier("x".to_string()),
                        )],
                        token_binding: Some("tok".to_string()),
                    }),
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

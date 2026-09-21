//! AST for the Mentaculus concrete syntax (sketch — language.md, open question #2).

use crate::lexer::Span;

#[derive(Debug, Clone, PartialEq)]
pub struct Spanned<T> {
    pub node: T,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompKind {
    List,
    Map,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ast {
    Int(i64),
    Float(f64),
    /// Escape-decoded string content.
    Str(String),
    /// Variables, placeholders (`_`).
    Ident(String),
    /// `[..]`
    List(Vec<Spanned<Ast>>),
    /// `{..}` — entries are boxes.
    Map(Vec<Spanned<Ast>>),
    /// `foo.bar(123)` — head may be a dotted ident or an operator (`=(a, b)`).
    Box { head: String, items: Vec<Spanned<Ast>> },
    /// `[p, q]:: body end`
    ListClause(Vec<Spanned<Ast>>, Vec<Spanned<Ast>>),
    /// `some.clause(p):: body end`
    BoxClause(String, Vec<Spanned<Ast>>, Vec<Spanned<Ast>>),
    BinaryOp {
        op: String,
        lhs: Box<Spanned<Ast>>,
        rhs: Box<Spanned<Ast>>,
    },
    PrefixOp {
        op: String,
        operand: Box<Spanned<Ast>>,
    },
    /// `[x for goals]` / `{x for goals}`
    Comprehension {
        kind: CompKind,
        binding: String,
        goals: Vec<Spanned<Ast>>,
    },
}

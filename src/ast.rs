//! AST for the Mentaculus concrete syntax (sketch — language.md, open question #2).

use crate::lexer::Span;

#[derive(Debug, Clone, PartialEq)]
pub struct Spanned<T> {
    pub node: T,
    pub span: Span,
}

/// A brace-collection item: a bare key-only entry, or a `key => value` pair
/// (ADR-0005). There is deliberately no general pair *expression* — pairs are
/// structurally impossible outside maps.
#[derive(Debug, Clone, PartialEq)]
pub enum MapItem {
    /// A key-only item (a set member).
    Bare(Spanned<Ast>),
    /// `key => value`; the whole-item span is carried by the outer
    /// `Spanned<MapItem>` (key start .. value end).
    Pair {
        key: Box<Spanned<Ast>>,
        value: Box<Spanned<Ast>>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ast {
    Int(i64),
    Float(f64),
    /// Escape-decoded string content.
    Str(String),
    /// `$`-prefixed hex bytes literal (ADR-0027): case-folded at parse —
    /// `$FF` and `$ff` are the same literal; `$` alone is empty bytes.
    Bytes(Vec<u8>),
    /// Variables, placeholders (`_`).
    Ident(String),
    /// `[..]`
    List(Vec<Spanned<Ast>>),
    /// `{..}` — entries are boxes or `key => value` pairs.
    Map(Vec<Spanned<MapItem>>),
    /// `foo.bar(123)` — head may be a dotted ident or an operator (`=(a, b)`).
    Box {
        head: String,
        items: Vec<Spanned<Ast>>,
    },
    /// `[p, q]:: body end`
    ListClause(Vec<Spanned<Ast>>, Vec<Spanned<Ast>>),
    /// `some.clause(p):: body end`
    BoxClause(String, Vec<Spanned<Ast>>, Vec<Spanned<Ast>>),
    /// `err:: body end` — a clause literal whose head is a bare variable
    /// (the catch-all handler form; ADR-0016 — as the `catch` handler it
    /// supplies the bare-variable pattern). The head is a variable pattern,
    /// not a name: predicate position is rejected at lowering (a bare head has no
    /// (name, arity) store key — ADR-0022(e)); expression position lowers to
    /// a headful clause with the variable as its head (`_::` lowers the head
    /// as a fresh unnamed var — the `_` placeholder precedent).
    VarClause(String, Vec<Spanned<Ast>>),
    BinaryOp {
        op: String,
        lhs: Box<Spanned<Ast>>,
        rhs: Box<Spanned<Ast>>,
    },
    PrefixOp {
        op: String,
        operand: Box<Spanned<Ast>>,
    },
    /// `[x for predicates]` — `list.collect` in expression position; the binding
    /// is a clause-head parameter slot (ADR-0015): full expressions allowed
    /// exactly as clause heads allow.
    ListComp {
        binding: Box<Spanned<Ast>>,
        predicates: Vec<Spanned<Ast>>,
    },
    /// `try B1 and B2 end` (ADR-0030(6)) — the conjunction block construct,
    /// predicate position only. The successor of the retired `try_and([...],
    /// [...])` call form: v1 lowers to sequential conjunction (ADR-0022(b));
    /// ADR-0011's concurrent version lands over the same node.
    TryAnd {
        blocks: Vec<Vec<Spanned<Ast>>>,
    },
    /// `try B1 then B2 [else B3] end` (ADR-0030(6)) — the soft-cut
    /// conditional block construct, predicate position only. The successor
    /// of the retired `try_then_else` call form; the else-less form fails
    /// when the try block has no solutions (empty else block).
    TryThenElse {
        try_block: Vec<Spanned<Ast>>,
        then_block: Vec<Spanned<Ast>>,
        else_block: Option<Vec<Spanned<Ast>>>,
    },
    /// `{x for predicates}` — key-only (set) collection in expression position;
    /// the binding is a clause-head parameter slot (ADR-0015).
    SetComp {
        binding: Box<Spanned<Ast>>,
        predicates: Vec<Spanned<Ast>>,
    },
    /// `{k => v for predicates}` — `map.collect` with a two-name inline clause
    /// (ADR-0005); both binding sides are clause-head parameter slots
    /// (ADR-0015).
    MapComp {
        key: Box<Spanned<Ast>>,
        value: Box<Spanned<Ast>>,
        predicates: Vec<Spanned<Ast>>,
    },
}

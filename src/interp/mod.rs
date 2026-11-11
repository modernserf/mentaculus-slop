//! The prototype interpreter: a tree-walking REPL over a desugared IR
//! (ADR-0022). Module roles: `ir` (desugared terms/predicates), `lower` (AST → IR,
//! ADR-0012/0013 rewrites plus phase ③'s comprehension and control-construct
//! desugarings and phase ④'s catch lowering + headful clause-literal value
//! shapes), `unify` (unification + materialization, ADR-0022(c) pins),
//! `machine` (DFS kernel + session clause store + the phase-③ soft-cut
//! machinery and checkpointed enumeration + phase ④'s handler choicepoint
//! and one-at-a-time throw unwind, ADR-0022(b)/(e)), `builtins`
//! (operator boxes, `ok`/`fail`/`log`, the range predicates of ADR-0017, the
//! collect builtins of ADR-0014, `apply`, `string.concat`, and phase ④'s
//! `throw/1`), `printer` (value rendering + session reverse-ident table +
//! phase ④'s native standard-error message table, ADR-0022(f)), `repl`
//! (CLI session, phase ④: the `db.error.unhandled` root wrap, ADR-0022(h)).
//!
//! The IR is exactly the input a future bytecode compiler would consume
//! (ADR-0007), so lowering is not throwaway work.

pub mod builtins;
pub mod ir;
pub mod lower;
pub mod machine;
pub mod printer;
pub mod repl;
pub mod unify;

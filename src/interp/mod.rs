//! The prototype interpreter: a tree-walking REPL over a desugared IR
//! (ADR-0022). Module roles: `ir` (desugared terms/goals), `lower` (AST → IR,
//! ADR-0012/0013 rewrites plus phase ③'s comprehension and control-construct
//! desugarings), `unify` (unification + materialization, ADR-0022(c) pins),
//! `machine` (DFS kernel + session clause store + the phase-③ soft-cut
//! machinery and checkpointed enumeration, ADR-0022(b)/(e)), `builtins`
//! (operator boxes, `ok`/`fail`/`log`, the range goals of ADR-0017, and —
//! phase ③ — the collect builtins of ADR-0014, `apply`, and
//! `string.concat`), `printer` (value rendering + session reverse-ident
//! table, ADR-0022(f)), `repl` (CLI session).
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

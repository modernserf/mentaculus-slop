//! Recursive-descent parser + precedence climbing for the Mentaculus
//! concrete syntax (sketch — language.md, open question #2).

use crate::ast::{Ast, MapItem, Spanned};
use crate::lexer::{Span, Tok, TokType, lex};

#[derive(Debug, Clone)]
pub struct ParseError {
    pub span: Span,
    pub message: String,
    /// ADR-0063 decision 4: the failure is exhaustion — the input ran out
    /// where more could have continued it (an unclosed bracket, an
    /// unterminated string, a `::`/`try` awaiting its `end`), so a longer
    /// input could still parse. Everything else is invalid: no continuation
    /// can fix the prefix. This is the incomplete-vs-invalid classification
    /// `string.parse` surfaces — the REPL's enter decision consumes it
    /// (incomplete → keep editing; invalid → submit so the transcript
    /// records the error), and it fully subsumes the retired CLI continuation
    /// heuristic, whose four cases are all exhaustion failures.
    pub incomplete: bool,
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    errors: Vec<ParseError>,
}

/// Parse a whole DB-notation / program source: a Separator-delimited sequence
/// of top-level expressions, EOF-terminated. Recovers at Separator boundaries,
/// so multiple parse errors can be collected.
pub fn parse_top(src: &str) -> Result<Vec<Spanned<Ast>>, Vec<ParseError>> {
    let toks = lex(src).map_err(|e| {
        vec![ParseError {
            span: e.span,
            message: e.message,
            incomplete: e.incomplete,
        }]
    })?;
    let mut p = Parser {
        toks,
        pos: 0,
        errors: Vec::new(),
    };
    p.skip_separators();
    let seq = p.parse_seq(&[]);
    if !p.errors.is_empty() {
        return Err(p.errors);
    }
    Ok(seq)
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    /// Next non-separator token, without consuming anything.
    fn peek_nosep(&self) -> Option<&Tok> {
        let mut i = self.pos;
        while matches!(self.toks.get(i).map(|t| t.ty), Some(TokType::Separator)) {
            i += 1;
        }
        self.toks.get(i)
    }

    fn bump(&mut self) -> Option<Tok> {
        self.skip_separators();
        let t = self.toks.get(self.pos).cloned();
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn skip_separators(&mut self) {
        while matches!(self.peek().map(|t| t.ty), Some(TokType::Separator)) {
            self.pos += 1;
        }
    }

    /// If (skipping separators) the next token is `ty`, consume everything up
    /// to and including it and return true.
    fn eat_after_separators(&mut self, ty: TokType) -> bool {
        let mut scan = self.pos;
        while matches!(self.toks.get(scan).map(|t| t.ty), Some(TokType::Separator)) {
            scan += 1;
        }
        if matches!(self.toks.get(scan).map(|t| t.ty), Some(t) if t == ty) {
            self.pos = scan + 1;
            true
        } else {
            false
        }
    }

    fn error(&mut self, span: Span, message: impl Into<String>) {
        self.errors.push(ParseError {
            span,
            message: message.into(),
            incomplete: false,
        });
    }

    /// The exhaustion form: the input ended where more could have continued
    /// it — the incomplete classification (ADR-0063 decision 4).
    fn error_eof(&mut self, message: impl Into<String>) {
        let end = self.last_span_end();
        self.errors.push(ParseError {
            span: Span { start: end, end },
            message: message.into(),
            incomplete: true,
        });
    }

    fn expect(&mut self, ty: TokType, what: &str) -> Option<Tok> {
        self.skip_separators();
        match self.peek() {
            Some(t) if t.ty == ty => self.bump(),
            Some(t) => {
                let span = t.span;
                self.error(span, format!("expected {what}, found {:?}", t.text));
                None
            }
            None => {
                self.error_eof(format!("expected {what}, found end of input"));
                None
            }
        }
    }

    /// Separator-delimited expression sequence. Stops (without consuming) at
    /// any terminator or at EOF. On a per-expression error, records it and
    /// skips to the next Separator (recovery point).
    fn parse_seq(&mut self, terminators: &[TokType]) -> Vec<Spanned<Ast>> {
        let mut out = Vec::new();
        loop {
            self.skip_separators();
            match self.peek() {
                None => return out,
                Some(t) if terminators.contains(&t.ty) => return out,
                _ => {}
            }
            match self.parse_expr() {
                Some(e) => out.push(e),
                None => {
                    // recover: skip to next Separator (consumed) or terminator
                    while let Some(t) = self.peek() {
                        if t.ty == TokType::Separator {
                            self.pos += 1;
                            break;
                        }
                        if terminators.contains(&t.ty) {
                            break;
                        }
                        self.pos += 1;
                    }
                }
            }
        }
    }

    fn parse_expr(&mut self) -> Option<Spanned<Ast>> {
        self.parse_cmp()
    }

    fn is_op(&self, text: &str) -> bool {
        matches!(self.peek_nosep(), Some(t) if t.ty == TokType::Operator && t.text == text)
    }

    /// Peek past *soft* separators (whitespace/newline runs) but stop at a
    /// comma. The infix ladders detect operators through this: an operator
    /// may continue an expression across a newline (`a = 1\n+ 2` is one
    /// predicate — newlines are soft, per language.md's separator
    /// interchangeability), but never across a comma. A comma is a hard item
    /// boundary — `parse_seq` splits arguments, list elements, map entries,
    /// and clause bodies on it — so what follows a comma belongs to the NEXT
    /// item: `foo(1, -2)` is two arguments (the second a folded negative
    /// literal) and `test.eq(a, -b)` is a unary minus on the second
    /// argument, not `a - b` misread across the comma (the pre-ADR-0026
    /// misparse this fixes; pinned by `parses_comma_is_a_hard_boundary`).
    fn peek_soft(&self) -> Option<&Tok> {
        let mut i = self.pos;
        loop {
            match self.toks.get(i) {
                // separator runs collapse into one token; a run containing a
                // comma is a hard boundary
                Some(t) if t.ty == TokType::Separator && !t.text.contains(',') => i += 1,
                other => return other,
            }
        }
    }

    /// Operator detection for the infix ladders: like [`Self::is_op`], but
    /// through [`Self::peek_soft`] — commas are hard boundaries.
    fn is_soft_op(&self, text: &str) -> bool {
        matches!(self.peek_soft(), Some(t) if t.ty == TokType::Operator && t.text == text)
    }

    /// The box-head carve-out's lookahead: an operator followed (across
    /// separators) by `(`. At item and operand start — where nothing precedes
    /// — this is unconditionally the operator-as-box-head form (ADR-0024's
    /// entries, the data spellings `+(1, 2)` and `-(x)`, `@ (x)` a box not a
    /// splat). After a complete expression the infix ladders refine it with
    /// [`Self::peek_op_paren_box_head`] — the paren's shape decides
    /// (ADR-0154).
    fn peek_op_then_paren(&self) -> bool {
        let mut i = self.pos;
        while matches!(self.toks.get(i).map(|t| t.ty), Some(TokType::Separator)) {
            i += 1;
        }
        if !matches!(self.toks.get(i).map(|t| t.ty), Some(TokType::Operator)) {
            return false;
        }
        i += 1;
        while matches!(self.toks.get(i).map(|t| t.ty), Some(TokType::Separator)) {
            i += 1;
        }
        matches!(self.toks.get(i).map(|t| t.ty), Some(TokType::OpenParen))
    }

    /// The grouped-operand refinement of [`Self::peek_op_then_paren`]
    /// (ADR-0154): after a complete expression, the operator + `(` ahead is
    /// decided in two steps. A newline between the expression and the
    /// operator is the statement-item signal — the box-head form
    /// unconditionally (`x = 1` then `+(sum, 2, 3)` is two predicates; the
    /// operator-entry sequence `<(db.doc("lt"))\n>=(db.doc("ge"))` stays two
    /// entries — the ADR-0024 discipline). On the same line the paren's
    /// shape decides: speculatively parse the body as one expression — a
    /// single expression closing with `)` is a grouped operand and the
    /// infix ladder continues (`a + (b * c)` is one predicate); a top-level
    /// comma inside the parens, an empty body, a non-expression, or an
    /// unclosed paren is an argument list and the item ends (the juxtaposed
    /// `x = 1 +(sum, 2, 3)` spelling, as before). The speculation rolls
    /// back position and any errors it recorded; the caller re-parses
    /// whatever it chose.
    fn peek_op_paren_box_head(&mut self) -> bool {
        if !self.peek_op_then_paren() {
            return false;
        }
        // Walk the separator run(s) between the completed expression and the
        // operator: a newline anywhere in them puts the operator on its own
        // line — the next item, unconditionally.
        let mut i = self.pos;
        let mut newline = false;
        while matches!(self.toks.get(i).map(|t| t.ty), Some(TokType::Separator)) {
            newline |= self.toks[i].text.contains('\n');
            i += 1;
        }
        if newline {
            return true;
        }
        let saved = self.pos;
        let saved_errors = self.errors.len();
        let mut box_head = true;
        self.skip_separators();
        if matches!(
            self.toks.get(self.pos).map(|t| t.ty),
            Some(TokType::Operator)
        ) {
            self.pos += 1;
            self.skip_separators();
            if matches!(
                self.toks.get(self.pos).map(|t| t.ty),
                Some(TokType::OpenParen)
            ) {
                self.pos += 1;
                let operand = self.parse_cmp();
                box_head = !(operand.is_some()
                    && matches!(self.peek_nosep().map(|t| t.ty), Some(TokType::CloseParen)));
            }
        }
        self.pos = saved;
        self.errors.truncate(saved_errors);
        box_head
    }

    fn parse_cmp(&mut self) -> Option<Spanned<Ast>> {
        let lhs = self.parse_add()?;
        let comp = ["=", "==", "<", ">", "<=", ">=", "!="];
        let has_op = matches!(self.peek_soft(), Some(t) if t.ty == TokType::Operator && comp.contains(&t.text.as_str()));
        if !has_op {
            return Some(lhs);
        }
        // `=(arg, list)`, `<(`, ... — an argument-list paren: the operator
        // heads the next item; end this one (ADR-0154). A grouped operand —
        // `a = (b)`, `a == (b == c)` — is infix and continues below.
        if self.peek_op_paren_box_head() {
            return Some(lhs);
        }
        let op = match self.peek_soft() {
            Some(t) => t.text.clone(),
            None => return Some(lhs),
        };
        self.bump();
        let rhs = self.parse_add()?;
        // comparisons are mutually non-associative: `a = b = c` is an error
        // — but an operator headed by an argument list (`==(a, b)`) is the
        // next ITEM, not a chain (the ADR-0154 shape check, same as above)
        if !self.peek_op_paren_box_head()
            && matches!(self.peek_soft(), Some(t) if t.ty == TokType::Operator && comp.contains(&t.text.as_str()))
        {
            let span = self.peek_soft().unwrap().span;
            self.error(span, "chained comparison operators are not allowed");
        }
        let span = Span {
            start: lhs.span.start,
            end: rhs.span.end,
        };
        Some(Spanned {
            node: Ast::BinaryOp {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            },
            span,
        })
    }

    fn parse_add(&mut self) -> Option<Spanned<Ast>> {
        let mut lhs = self.parse_mul()?;
        loop {
            let op = if self.is_soft_op("+") {
                "+"
            } else if self.is_soft_op("-") {
                "-"
            } else {
                break;
            };
            // `+(arg, list)` — box-head form, not infix continuation;
            // `+(grouped operand)` — infix continues (ADR-0154)
            if self.peek_op_paren_box_head() {
                break;
            }
            self.bump();
            let rhs = self.parse_mul()?;
            let span = Span {
                start: lhs.span.start,
                end: rhs.span.end,
            };
            lhs = Spanned {
                node: Ast::BinaryOp {
                    op: op.into(),
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }
        Some(lhs)
    }

    fn parse_mul(&mut self) -> Option<Spanned<Ast>> {
        let mut lhs = self.parse_unary()?;
        loop {
            let op = if self.is_soft_op("*") {
                "*"
            } else if self.is_soft_op("/") {
                "/"
            } else {
                break;
            };
            // `*(arg, list)` — box-head form, not infix continuation;
            // `*(grouped operand)` — infix continues (ADR-0154)
            if self.peek_op_paren_box_head() {
                break;
            }
            self.bump();
            let rhs = self.parse_unary()?;
            let span = Span {
                start: lhs.span.start,
                end: rhs.span.end,
            };
            lhs = Spanned {
                node: Ast::BinaryOp {
                    op: op.into(),
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }
        Some(lhs)
    }

    fn parse_unary(&mut self) -> Option<Spanned<Ast>> {
        // `-(` is the box-head form (ADR-0024 entries, `-(x)` data boxes),
        // not unary minus — the carve-out outranks the minus fold; the
        // generic prefix branch below falls through to parse_primary.
        if self.is_op("-") && self.peek_op_then_paren() {
            return self.parse_primary();
        }
        if self.is_op("-") {
            let minus = self.bump()?;
            // fold `-1` / `-1.5` into the literal
            let folded = match self.peek() {
                Some(t) if t.ty == TokType::Int => {
                    let t = self.bump();
                    Some(t.and_then(|t| {
                        t.text.parse::<i64>().ok().map(|v| Spanned {
                            node: Ast::Int(-v),
                            span: Span {
                                start: minus.span.start,
                                end: t.span.end,
                            },
                        })
                    }))
                }
                Some(t) if t.ty == TokType::Float => {
                    let t = self.bump();
                    Some(t.and_then(|t| {
                        t.text.parse::<f64>().ok().map(|v| Spanned {
                            node: Ast::Float(-v),
                            span: Span {
                                start: minus.span.start,
                                end: t.span.end,
                            },
                        })
                    }))
                }
                _ => None,
            };
            if let Some(folded) = folded {
                return Some(folded.unwrap_or_else(|| {
                    self.error(minus.span, "numeric literal out of range");
                    Spanned {
                        node: Ast::Int(0),
                        span: minus.span,
                    }
                }));
            }
            let operand = self.parse_unary()?;
            let span = Span {
                start: minus.span.start,
                end: operand.span.end,
            };
            return Some(Spanned {
                node: Ast::PrefixOp {
                    op: "-".into(),
                    operand: Box::new(operand),
                },
                span,
            });
        }
        // Generic prefix operator: `@foo(1)` — any Operator
        // token in prefix position (before an operand) becomes a PrefixOp
        // node. If it *is* followed by `(`, it is the operator-as-box-head
        // form (`=(a, b)`), which parse_primary handles. The lookahead looks
        // past the operator token itself.
        //
        // Deliberately permissive: ANY operator is accepted in prefix
        // position, including infix-only ones (`a + *b` parses as
        // `a + PrefixOp("*", b)`). Semantic validation is not the front
        // end's job; pinned by `parses_infix_operator_in_prefix_position`.
        // Locate the next non-separator token (parse_primary's `bump` skips
        // separators too, so this is the token it would see).
        let mut i = self.pos;
        while matches!(self.toks.get(i).map(|t| t.ty), Some(TokType::Separator)) {
            i += 1;
        }
        let is_operator = matches!(self.toks.get(i).map(|t| t.ty), Some(TokType::Operator));
        let followed_by_paren = matches!(
            self.toks
                .get(i + 1..)
                .unwrap_or(&[])
                .iter()
                .find(|t| t.ty != TokType::Separator)
                .map(|t| t.ty),
            Some(TokType::OpenParen)
        );
        if is_operator && !followed_by_paren {
            let op = self.bump()?;
            let operand = self.parse_unary()?;
            let span = Span {
                start: op.span.start,
                end: operand.span.end,
            };
            return Some(Spanned {
                node: Ast::PrefixOp {
                    op: op.text,
                    operand: Box::new(operand),
                },
                span,
            });
        }

        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Option<Spanned<Ast>> {
        let Some(tok) = self.bump() else {
            self.error_eof("expected an expression, found end of input");
            return None;
        };
        match tok.ty {
            TokType::Int => {
                // ADR-0030(3): strip the `_` separators before the numeric
                // parse — the token text carries them, Rust's parser does
                // not accept them
                let text: String = tok.text.chars().filter(|c| *c != '_').collect();
                let v: i64 = match text.parse() {
                    Ok(v) => v,
                    Err(_) => {
                        self.error(tok.span, "integer literal out of range");
                        return None;
                    }
                };
                Some(Spanned {
                    node: Ast::Int(v),
                    span: tok.span,
                })
            }
            TokType::Float => {
                let text: String = tok.text.chars().filter(|c| *c != '_').collect();
                let v: f64 = match text.parse() {
                    Ok(v) => v,
                    Err(_) => {
                        self.error(tok.span, "float literal out of range");
                        return None;
                    }
                };
                Some(Spanned {
                    node: Ast::Float(v),
                    span: tok.span,
                })
            }
            TokType::Str => {
                let content = decode_escapes(&tok.text)
                    .map_err(|m| self.error(tok.span, m))
                    .ok()?;
                Some(Spanned {
                    node: Ast::Str(content),
                    span: tok.span,
                })
            }
            TokType::Bytes => {
                // ADR-0027: the bytes literal — case-folded at decode, so
                // `$FF` and `$ff` are the same literal. The lexer validated
                // the shape (even digit count, `_` placement, ident-char
                // stop); decode failure is unreachable but reported rather
                // than unwrapped.
                match decode_hex_bytes(&tok.text) {
                    Some(bytes) => Some(Spanned {
                        node: Ast::Bytes(bytes),
                        span: tok.span,
                    }),
                    None => {
                        self.error(tok.span, "malformed bytes literal");
                        None
                    }
                }
            }
            TokType::Ident => self.finish_ident(tok),
            TokType::Try => self.parse_try_block(tok),
            TokType::Operator => {
                // operator-as-box-head: `=(a, b)` is the prefix form of `a = b`
                if matches!(self.peek_nosep().map(|t| t.ty), Some(TokType::OpenParen)) {
                    let items = self.parse_paren_items()?;
                    let end = self.last_span_end();
                    Some(Spanned {
                        node: Ast::Box {
                            head: tok.text,
                            items,
                        },
                        span: Span {
                            start: tok.span.start,
                            end,
                        },
                    })
                } else {
                    // Unreachable via parse_unary: any Operator token in prefix
                    // position that is not followed by `(` is taken by the
                    // generic prefix-operator branch above. Reaching here with
                    // no `(` after the operator means an internal invariant
                    // broke; report it rather than guessing.
                    self.error(tok.span, format!("unexpected operator {:?}", tok.text));
                    None
                }
            }
            TokType::OpenParen => {
                // ADR-0154: the grouped operand — `( expr )`, exactly one
                // expression. The call and box-head parens route through
                // finish_ident and the Operator arm before reaching here, so
                // this `(` is always a grouping. `(a, b)` is an error (no
                // tuples — collections go in `[..]` / `{..}`); so is `()`
                // (no unit value — the operator-as-value box is `+()`,
                // spelled with its operator head). Unclosed parens classify
                // incomplete (expect's exhaustion form, ADR-0063 decision
                // 4). The `(` is already consumed by parse_primary's bump,
                // so the body parses in place — parse_paren_items' shape
                // minus its opening expect.
                self.skip_separators();
                let mut items = self.parse_seq(&[TokType::CloseParen]);
                self.expect(TokType::CloseParen, "')'")?;
                if items.len() != 1 {
                    self.error(
                        tok.span,
                        "grouping parens hold a single expression — `(a, b)` is not a value in this language",
                    );
                    return None;
                }
                let only = items.pop().unwrap();
                let end = self.last_span_end();
                Some(Spanned {
                    node: only.node,
                    span: Span {
                        start: tok.span.start,
                        end,
                    },
                })
            }
            TokType::OpenBracket => self.parse_bracket(),
            TokType::OpenBrace => self.parse_brace(),
            t => {
                self.error(tok.span, format!("unexpected token {:?}", tok.text));
                let _ = t;
                None
            }
        }
    }

    /// `try` — the control-construct block constructs (ADR-0030(6)):
    ///
    /// - `try B1 and B2 end` — conjunction (v1 sequential, ADR-0022(b);
    ///   ADR-0011's concurrent reading lands over the same AST node).
    /// - `try B1 then B2 end` — soft-cut conditional, else-less: try failure
    ///   yields zero solutions.
    /// - `try B1 then B2 else B3 end` — the full soft cut.
    ///
    /// Blocks are separator-delimited predicate sequences sharing the
    /// enclosing scope (their variables co-refer with surrounding
    /// predicates — the retired call forms' documented block discipline).
    /// The mid-keywords and `end` are hard separators: operator lookahead
    /// never crosses them (they are keyword tokens, not operators — the
    /// infix ladders already stop at non-operator tokens). Bare `try ... end`
    /// (no mid-keyword) is a parse error: a lone block is not a construct.
    ///
    /// The constructs parse in any expression position the parser reaches
    /// (predicate items and arguments go through the same path); lowering
    /// rejects them outside predicate position — the retired call forms'
    /// inert-box expression reading is gone with the forms themselves.
    fn parse_try_block(&mut self, try_tok: Tok) -> Option<Spanned<Ast>> {
        let first = self.parse_seq(&[TokType::And, TokType::Then, TokType::End]);
        self.skip_separators();
        match self.peek().map(|t| t.ty) {
            Some(TokType::And) => {
                self.bump();
                let second = self.parse_seq(&[TokType::End]);
                self.expect(TokType::End, "'end' (closing the try/and block)")?;
                Some(Spanned {
                    node: Ast::TryAnd {
                        blocks: vec![first, second],
                    },
                    span: Span {
                        start: try_tok.span.start,
                        end: self.last_span_end(),
                    },
                })
            }
            Some(TokType::Then) => {
                // ADR-0245: the flat guard chain `try B1 then B2 (or B3 then
                // B4)* [else B5] end`, desugared into right-nested
                // `TryThenElse` nodes (one per arm, the later arms living in
                // the previous arm's else block). The last arm's span extends
                // through the chain's single `end`; nested `else try` input
                // produces ordinary nested nodes and stays legal.
                self.bump();
                let mut arms: Vec<(usize, Vec<Spanned<Ast>>, Vec<Spanned<Ast>>)> = Vec::new();
                let mut arm_start = try_tok.span.start;
                let mut arm_try = first;
                let mut arm_then = self.parse_seq(&[TokType::Else, TokType::End, TokType::Or]);
                let final_else: Option<Vec<Spanned<Ast>>> = loop {
                    arms.push((arm_start, arm_try, arm_then));
                    self.skip_separators();
                    match self.peek().map(|t| t.ty) {
                        Some(TokType::Or) => {
                            let or_tok = self.bump().unwrap();
                            let next_try = self.parse_seq(&[TokType::Then, TokType::End]);
                            self.skip_separators();
                            match self.peek().map(|t| t.ty) {
                                Some(TokType::Then) => {
                                    self.bump();
                                    arm_start = or_tok.span.start;
                                    arm_try = next_try;
                                    arm_then =
                                        self.parse_seq(&[TokType::Else, TokType::End, TokType::Or]);
                                }
                                None => {
                                    self.error_eof(
                                        "expected 'then' after 'or' arm, found end of input",
                                    );
                                    return None;
                                }
                                Some(t) => {
                                    let span = self.peek().unwrap().span;
                                    let text = self.peek().unwrap().text.clone();
                                    self.error(
                                        span,
                                        format!("expected 'then' after 'or' arm, found {:?}", text),
                                    );
                                    let _ = t;
                                    return None;
                                }
                            }
                        }
                        Some(TokType::Else) => {
                            self.bump();
                            let else_block = self.parse_seq(&[TokType::End]);
                            self.expect(TokType::End, "'end' (closing the try/then/or chain)")?;
                            break Some(else_block);
                        }
                        Some(TokType::End) => {
                            self.bump();
                            break None;
                        }
                        None => {
                            self.error_eof(
                                "expected 'else', 'or', or 'end' in try/then chain, found end of input",
                            );
                            return None;
                        }
                        Some(_) => {
                            let span = self.peek().unwrap().span;
                            let text = self.peek().unwrap().text.clone();
                            self.error(
                                span,
                                format!(
                                    "expected 'else', 'or', or 'end' in try/then chain, found {:?}",
                                    text
                                ),
                            );
                            return None;
                        }
                    }
                };
                let end_end = self.last_span_end();
                let mut built: Option<Spanned<Ast>> = None;
                for (start, try_block, then_block) in arms.into_iter().rev() {
                    let else_block = if let Some(child) = built.take() {
                        Some(vec![child])
                    } else {
                        final_else.clone()
                    };
                    built = Some(Spanned {
                        node: Ast::TryThenElse {
                            try_block,
                            then_block,
                            else_block,
                        },
                        span: Span {
                            start,
                            end: end_end,
                        },
                    });
                }
                built
            }
            _ => {
                // Bare `try ... end`, or a mid-keyword mismatch (`try ... else`).
                match self.peek() {
                    // Exhaustion: `try` and nothing after it is the
                    // incomplete form (ADR-0063 decision 4).
                    None => self.error_eof(
                        "try block needs `and`, `then`, or `else` (a lone block is not a construct), found end of input",
                    ),
                    Some(t) => self.error(
                        t.span,
                        "try block needs `and`, `then`, or `else` (a lone block is not a construct)",
                    ),
                }
                None
            }
        }
    }

    /// After an `Ident`: either a `Box`, a `BoxClause` (`h(args):: body
    /// end`), a `VarClause` (`err:: body end` — the bare-head form), or a
    /// bare variable reference. `::` after a bare ident is legal only as the
    /// bare-head clause form (previously a parse error — legalizing it
    /// accepts exactly what ADR-0016/stdlib.md's catch-all handler form
    /// already shows in the decided docs). A stropped ident (`` `try` ``)
    /// arrives here as an ordinary `Ident` token — the stropped text is the
    /// name — so keywords and non-charset names flow through unchanged
    /// (ADR-0030(7)).
    fn finish_ident(&mut self, head_tok: Tok) -> Option<Spanned<Ast>> {
        // The call-paren lookahead is comma-hard (peek_soft): `foo(a, (b))`
        // is two arguments — the second the grouped value `b` — never a call
        // `a(b)` reached across the comma (ADR-0154; the pre-shape-check
        // lookahead crossed it, silently folding the next argument into the
        // call). Newlines stay soft, as the ladders' operator lookahead does.
        if matches!(self.peek_soft(), Some(t) if t.ty == TokType::OpenParen) {
            let params = self.parse_paren_items()?;
            if self.eat_after_separators(TokType::ColonColon) {
                let body = self.parse_clause_body();
                let end = self.last_span_end();
                return Some(Spanned {
                    node: Ast::BoxClause(head_tok.text, params, body),
                    span: Span {
                        start: head_tok.span.start,
                        end,
                    },
                });
            }
            let end = self.last_span_end();
            return Some(Spanned {
                node: Ast::Box {
                    head: head_tok.text,
                    items: params,
                },
                span: Span {
                    start: head_tok.span.start,
                    end,
                },
            });
        }
        if self.eat_after_separators(TokType::ColonColon) {
            let body = self.parse_clause_body();
            let end = self.last_span_end();
            return Some(Spanned {
                node: Ast::VarClause(head_tok.text, body),
                span: Span {
                    start: head_tok.span.start,
                    end,
                },
            });
        }
        Some(Spanned {
            node: Ast::Ident(head_tok.text),
            span: head_tok.span,
        })
    }

    fn parse_paren_items(&mut self) -> Option<Vec<Spanned<Ast>>> {
        self.expect(TokType::OpenParen, "'('")?;
        let items = self.parse_seq(&[TokType::CloseParen]);
        self.expect(TokType::CloseParen, "')'")?;
        Some(items)
    }

    fn parse_clause_body(&mut self) -> Vec<Spanned<Ast>> {
        let body = self.parse_seq(&[TokType::End]);
        self.expect(TokType::End, "'end'");
        body
    }

    fn last_span_end(&self) -> usize {
        self.toks
            .get(self.pos.saturating_sub(1))
            .map(|t| t.span.end)
            .unwrap_or(0)
    }

    /// `[` — list literal, list clause literal (`[params]::`), or list
    /// comprehension (`[x for predicates]`). Decided by lookahead.
    fn parse_bracket(&mut self) -> Option<Spanned<Ast>> {
        let open = self.toks[self.pos - 1].span.start; // `[` (consumed by caller)
        self.skip_separators();
        let close = |p: &Self| Span {
            start: open,
            end: p.last_span_end(),
        };
        if matches!(self.peek().map(|t| t.ty), Some(TokType::CloseBracket)) {
            self.bump();
            // `[]::` anonymous clause with no params
            if self.eat_after_separators(TokType::ColonColon) {
                let body = self.parse_clause_body();
                return Some(Spanned {
                    node: Ast::ListClause(Vec::new(), body),
                    span: close(self),
                });
            }
            return Some(Spanned {
                node: Ast::List(Vec::new()),
                span: close(self),
            });
        }
        // `for` right after `[` is not a valid comprehension
        if matches!(self.peek().map(|t| t.ty), Some(TokType::For)) {
            let span = self.peek().unwrap().span;
            self.error(span, "comprehension needs a binding before 'for'");
            self.bump();
            let _ = self.parse_seq(&[TokType::CloseBracket]);
            self.expect(TokType::CloseBracket, "']'")?;
            return None;
        }
        let first = self.parse_expr()?;
        if matches!(self.peek_nosep().map(|t| t.ty), Some(TokType::For)) {
            self.bump();
            // binding slots are clause-head slots (ADR-0015): the binding is
            // whatever expression a clause head accepts, no ident check.
            let predicates = self.parse_seq(&[TokType::CloseBracket]);
            self.expect(TokType::CloseBracket, "']'")?;
            return Some(Spanned {
                node: Ast::ListComp {
                    binding: Box::new(first),
                    predicates,
                },
                span: close(self),
            });
        }
        // ordinary list literal (possibly a clause literal's parameter list)
        let mut items = vec![first];
        loop {
            self.skip_separators();
            match self.peek().map(|t| t.ty) {
                Some(TokType::CloseBracket) => {
                    self.bump();
                    break;
                }
                Some(TokType::End) | Some(TokType::CloseParen) | Some(TokType::CloseBrace) => {
                    let span = self.peek().unwrap().span;
                    self.error(span, "expected ']'");
                    break;
                }
                None => {
                    self.error_eof("expected ']', found end of input");
                    break;
                }
                _ => match self.parse_expr() {
                    Some(e) => items.push(e),
                    None => break,
                },
            }
        }
        if self.eat_after_separators(TokType::ColonColon) {
            let body = self.parse_clause_body();
            return Some(Spanned {
                node: Ast::ListClause(items, body),
                span: close(self),
            });
        }
        Some(Spanned {
            node: Ast::List(items),
            span: close(self),
        })
    }

    /// `{` — brace literal or comprehension: `{x for predicates}` (set form) or
    /// `{k => v for predicates}` (map form). A fat arrow after an item's key
    /// expression promotes it to a pair (ADR-0005).
    fn parse_brace(&mut self) -> Option<Spanned<Ast>> {
        let open = self.toks[self.pos - 1].span.start; // `{` (consumed by caller)
        let close = |p: &Self| Span {
            start: open,
            end: p.last_span_end(),
        };
        self.skip_separators();
        if matches!(self.peek().map(|t| t.ty), Some(TokType::CloseBrace)) {
            self.bump();
            return Some(Spanned {
                node: Ast::Map(Vec::new()),
                span: close(self),
            });
        }
        let first = self.parse_expr()?;
        // set comprehension: `{x for ...predicates...}` — key-only collection.
        // Binding slots are clause-head slots (ADR-0015): no ident check.
        if matches!(self.peek_nosep().map(|t| t.ty), Some(TokType::For)) {
            self.bump();
            let predicates = self.parse_seq(&[TokType::CloseBrace]);
            self.expect(TokType::CloseBrace, "'}'")?;
            return Some(Spanned {
                node: Ast::SetComp {
                    binding: Box::new(first),
                    predicates,
                },
                span: close(self),
            });
        }
        // A fat arrow after the first key expression makes it a pair — either
        // a pair-bound comprehension (`{k => v for ...}`) or a plain map pair.
        let first_item = self.pair_or_bare(first)?;
        // map comprehension: `{k => v for ...predicates...}` ≡
        // `map.collect(map, [k, v]:: ... end)` (ADR-0005, decision 3): the
        // inline clause takes a two-name list.
        if matches!(&first_item.node, MapItem::Pair { .. })
            && matches!(self.peek_nosep().map(|t| t.ty), Some(TokType::For))
        {
            let MapItem::Pair { key, value } = first_item.node else {
                unreachable!("pair-checked above")
            };
            self.bump();
            // binding slots are clause-head slots (ADR-0015): both pair sides
            // are full expressions, exactly as clause heads allow.
            let predicates = self.parse_seq(&[TokType::CloseBrace]);
            self.expect(TokType::CloseBrace, "'}'")?;
            return Some(Spanned {
                node: Ast::MapComp {
                    key,
                    value,
                    predicates,
                },
                span: close(self),
            });
        }
        let mut items = vec![first_item];
        loop {
            self.skip_separators();
            match self.peek().map(|t| t.ty) {
                Some(TokType::CloseBrace) => {
                    self.bump();
                    break;
                }
                Some(TokType::End) | Some(TokType::CloseParen) | Some(TokType::CloseBracket) => {
                    let span = self.peek().unwrap().span;
                    self.error(span, "expected '}'");
                    break;
                }
                None => {
                    self.error_eof("expected '}', found end of input");
                    break;
                }
                _ => match self.parse_expr().and_then(|e| self.pair_or_bare(e)) {
                    Some(item) => items.push(item),
                    None => break,
                },
            }
        }
        Some(Spanned {
            node: Ast::Map(items),
            span: close(self),
        })
    }

    /// Promote a parsed brace-item expression to a `MapItem`: bare, or a
    /// `key => value` pair when a fat arrow follows. The nested-pair check
    /// (`{a => b => c}` is a parse error) lives here so the first-item and
    /// item-loop paths reject it identically (ADR-0005).
    ///
    /// Precedence (ADR-0005, decision 2): `=>` is deliberately not an infix
    /// operator, so the precedence-climbing chain inside `parse_expr` stops
    /// at the fat-arrow token — the key and value sides are full expressions,
    /// and separators still cut between items.
    fn pair_or_bare(&mut self, key: Spanned<Ast>) -> Option<Spanned<MapItem>> {
        if !self.eat_after_separators(TokType::FatArrow) {
            let span = key.span;
            return Some(Spanned {
                node: MapItem::Bare(key),
                span,
            });
        }
        let value = self.parse_expr()?;
        if matches!(self.peek_nosep().map(|t| t.ty), Some(TokType::FatArrow)) {
            let span = self.peek_nosep().unwrap().span;
            self.error(span, "map pairs cannot nest");
            self.bump(); // consume the stray arrow so recovery resumes after it
        }
        let span = Span {
            start: key.span.start,
            end: value.span.end,
        };
        Some(Spanned {
            node: MapItem::Pair {
                key: Box::new(key),
                value: Box::new(value),
            },
            span,
        })
    }
}

/// Decode string escapes in a lexed `Str` token's raw text (including the
/// surrounding quotes). The closed escape set (ADR-0030(1)): `\"`, `\\`,
/// `\n`, `\t`, and `\u{...}` — 1–6 hex digits in braces denoting a Unicode
/// scalar value (surrogates D800–DFFF and values above 0x10FFFF are parse
/// errors). Raw UTF-8 bytes — including CR and raw newlines — are legal
/// content without escapes: reading is byte-exact, no normalization.
fn decode_escapes(raw: &str) -> Result<String, String> {
    let inner = &raw[1..raw.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('u') => {
                // \u{...} — braces required, 1–6 hex digits, valid scalar.
                let mut digits = String::new();
                if chars.next() != Some('{') {
                    return Err("`\\u` escape needs a braced scalar: \\u{...}".into());
                }
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some(d @ ('0'..='9' | 'a'..='f' | 'A'..='F')) => digits.push(d),
                        Some(other) => {
                            return Err(format!("invalid `\\u` escape digit `{other}`"));
                        }
                        None => return Err("unterminated `\\u` escape".into()),
                    }
                    if digits.len() > 6 {
                        return Err("`\\u` escape takes at most 6 hex digits".into());
                    }
                }
                if digits.is_empty() {
                    return Err("empty `\\u` escape".into());
                }
                let v = u32::from_str_radix(&digits, 16)
                    .map_err(|_| "invalid `\\u` escape".to_string())?;
                if (0xD800..=0xDFFF).contains(&v) {
                    return Err(format!("`\\u{{{v}}}` is a surrogate, not a Unicode scalar"));
                }
                let scalar = char::from_u32(v)
                    .filter(|c| *c as u32 <= 0x10FFFF)
                    .ok_or_else(|| format!("`\\u{{{v}}}` is above the Unicode scalar maximum"))?;
                out.push(scalar);
            }
            Some(other) => return Err(format!("unknown string escape `\\{other}`")),
            None => return Err("dangling backslash in string literal".into()),
        }
    }
    Ok(out)
}

/// Decode a lexed `Bytes` token's raw text (`$` + hex digits + `_`,
/// ADR-0027) into bytes, case-folded. The lexer validated the shape — even
/// digit count, `_` placement, ident-char stop — so only the pair decode
/// remains; `None` is unreachable but kept as the honest failure path.
fn decode_hex_bytes(raw: &str) -> Option<Vec<u8>> {
    let hex: String = raw.chars().filter(|c| *c != '$' && *c != '_').collect();
    if hex.len() % 2 != 0 {
        return None;
    }
    (0..hex.len())
        .step_by(2)
        .map(|k| u8::from_str_radix(&hex[k..k + 2], 16).ok())
        .collect()
}

/// Coarse kind name, for concise test assertions.
impl Ast {
    #[cfg_attr(not(test), allow(dead_code))]
    fn kind(&self) -> &'static str {
        match self {
            Ast::Box { .. } => "Box",
            Ast::List(_) => "List",
            Ast::Map(_) => "Map",
            Ast::ListClause(_, _) => "ListClause",
            Ast::BoxClause(_, _, _) => "BoxClause",
            Ast::VarClause(_, _) => "VarClause",
            Ast::ListComp { .. } => "ListComp",
            Ast::SetComp { .. } => "SetComp",
            Ast::MapComp { .. } => "MapComp",
            Ast::BinaryOp { .. } => "BinaryOp",
            Ast::PrefixOp { .. } => "PrefixOp",
            Ast::TryAnd { .. } => "TryAnd",
            Ast::TryThenElse { .. } => "TryThenElse",
            _ => "Other",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(src: &str) -> Vec<Spanned<Ast>> {
        parse_top(src).unwrap_or_else(|e| panic!("unexpected parse errors: {e:?}"))
    }

    fn err(src: &str) -> Vec<ParseError> {
        match parse_top(src) {
            Ok(ast) => panic!("expected parse errors, got {ast:?}"),
            Err(e) => e,
        }
    }

    fn fmt(src: &str) -> String {
        format!("{:?}", ok(src))
    }

    #[test]
    fn parses_box_and_nested_boxes() {
        let ast = ok("foo.bar(123, \"hello\", baz.quux())");
        assert_eq!(ast[0].node.kind(), "Box");
        assert!(fmt("foo.bar(123)").starts_with("[Spanned { node: Box { head: \"foo.bar\""));
    }

    #[test]
    fn parses_operators_and_precedence() {
        // a = b -> BinaryOp("=", Ident(a), Ident(b))
        assert_eq!(
            ok("a = b")[0].node,
            Ast::BinaryOp {
                op: "=".into(),
                lhs: Box::new(Spanned {
                    node: Ast::Ident("a".into()),
                    span: Span { start: 0, end: 1 }
                }),
                rhs: Box::new(Spanned {
                    node: Ast::Ident("b".into()),
                    span: Span { start: 4, end: 5 }
                }),
            }
        );
        // * binds tighter than +
        if let Ast::BinaryOp { op, rhs, .. } = &ok("a + b * c")[0].node {
            assert_eq!(op, "+");
            assert!(matches!(rhs.node, Ast::BinaryOp { .. }));
        } else {
            panic!("expected binary op");
        }
        // unary minus folds into int literals
        assert!(matches!(ok("x = -1")[0].node, Ast::BinaryOp { .. }));
        // unary minus on non-literal becomes PrefixOp
        assert!(fmt("x = -y").contains("PrefixOp"));
        // operator as box head
        assert_eq!(ok("=(a, b)")[0].node.kind(), "Box");
    }

    #[test]
    fn parses_eq_and_reserved_float_literals() {
        // `==` joins the comparison tier (ADR-0026); mutual
        // non-associativity covers it like its siblings
        assert!(fmt("a == b").contains("BinaryOp"));
        assert!(fmt("x == 1.5").contains("BinaryOp"));
        assert!(
            err("a == b == c")
                .iter()
                .any(|e| e.message.contains("chained"))
        );
        // reserved float literals (ADR-0026(2)): they ride the float path;
        // unary minus folds (`-inf`, `-nan`)
        assert!(fmt("x = inf").contains("Float"));
        assert!(fmt("x = nan").contains("Float"));
        assert!(fmt("x = -inf").contains("Float"));
        assert!(fmt("x = -nan").contains("Float"));
        // `nan.foo` is a namespace ident, not the literal
        assert!(fmt("nan.foo").contains("Ident"));
        // `==` heads a box (the operator-entity entry form, ADR-0024)
        assert_eq!(ok("==(a, b)")[0].node.kind(), "Box");
    }

    #[test]
    fn parses_bytes_literals() {
        // ADR-0027: `$` hex decoded at the parser, case-folded
        if let Ast::BinaryOp { rhs, .. } = &ok("x = $A9F4_F00F")[0].node {
            assert_eq!(rhs.node, Ast::Bytes(vec![0xA9, 0xF4, 0xF0, 0x0F]));
        } else {
            panic!("expected binary op");
        }
        // case-folding: `$ff` and `$fF` are the same literal
        assert_eq!(ok("$ff")[0].node, ok("$fF")[0].node);
        // `$` alone is empty bytes (the zero-digit case)
        assert_eq!(ok("$")[0].node, Ast::Bytes(vec![]));
        // in collection context
        assert_eq!(ok("[$00, $ff]")[0].node.kind(), "List");
        // no unary-minus fold: `-$ff` is the inert prefix box, like -y
        assert!(fmt("x = -$ff").contains("PrefixOp"));
    }

    #[test]
    fn parses_comma_is_a_hard_boundary() {
        // commas are hard: what follows a comma is the NEXT item, never a
        // binary continuation (the pre-ADR-0026 quirk where the infix
        // ladders peeked across separators and stole a leading minus)
        let ast = ok("foo(1, -2)");
        assert_eq!(ast[0].node.kind(), "Box");
        assert!(fmt("foo(1, -2)").contains("Int(-2)"));
        assert!(fmt("foo(1, -2.5)").contains("Float(-2.5)"));
        // a non-foldable minus is the next argument's prefix operator
        ok("foo(a, -b)");
        assert!(fmt("foo(a, -b)").contains("PrefixOp"));
        // lists and clause bodies split the same way
        assert!(fmt("[10, -1]").contains("Int(-1)"));
        assert!(fmt("[p]:: g(p, -1) end").contains("Int(-1)"));
        // no comma: the newline is soft, the operator continues the
        // expression (pinned — the other half of the policy)
        assert!(fmt("a = 1\n+ 2").contains("BinaryOp"));
        // the operator-headed-predicate carve-out still ends the item across a
        // newline (`x = 1` then `==(2, 3)` is two predicates, not a chain)
        let ast = ok("x = 1\n==(2, 3)");
        assert_eq!(ast.len(), 2);
        // ...and across a comma the second argument is the box form
        ok("foo(a, +(b, c))");
        assert!(fmt("foo(a, +(b, c))").contains("Box"));
    }

    #[test]
    fn parses_clause_literals() {
        let ast = ok("apply([choice, 1, 2], [x, y, z]:: x = z end)");
        assert_eq!(ast.len(), 1);
        assert!(fmt("[a, b]:: g(a, b) end").contains("ListClause"));
        assert!(fmt("test():: ok() end").contains("BoxClause"));
        assert!(fmt("some.clause(p):: g(p) end").contains("BoxClause"));
    }

    #[test]
    fn parses_bare_head_clause_literals() {
        // phase ④: `err:: body end` — the bare-head clause literal (the
        // ADR-0016/stdlib.md catch-all handler form). `::` after a bare
        // ident was previously a parse error; this legalizes exactly that.
        let ast = ok("err:: log(err) end");
        assert_eq!(ast[0].node.kind(), "VarClause");
        let Ast::VarClause(name, body) = &ast[0].node else {
            panic!("expected VarClause, got {:?}", ast[0].node)
        };
        assert_eq!(name, "err");
        assert_eq!(body.len(), 1);
        // formats back (Debug round-trip shape)
        assert!(fmt("err:: ok() end").contains("VarClause"));
        // as data in expression position
        assert_eq!(ok("x = err:: ok() end")[0].node.kind(), "BinaryOp");
        // `_::` is the anonymous catch-all spelling
        let ast = ok("_:: ok() end");
        let Ast::VarClause(name, _) = &ast[0].node else {
            panic!("expected VarClause")
        };
        assert_eq!(name, "_");
        // nested as a call argument (the catch handler position)
        let ast = ok("catch(err:: ok() end, [ok()])");
        assert_eq!(ast.len(), 1);
        assert!(fmt("catch(err:: ok() end, [ok()])").contains("VarClause"));
        // a headful handler is unchanged
        assert!(fmt("catch(bar(m):: ok() end, [ok()])").contains("BoxClause"));
    }

    #[test]
    fn parses_comprehensions_and_maps() {
        assert!(fmt("list = [x for predicate(y), another_predicate(x, y)]").contains("ListComp"));
        assert!(fmt("{x for predicate(x)}").contains("SetComp"));
        assert!(fmt("{k => v for predicate(x)}").contains("MapComp"));
        assert!(fmt("{foo(), bar(123), baz(quux())}").contains("Map"));
        assert!(fmt("[]").contains("List"));
        assert!(fmt("db.shape([])").contains("head: \"db.shape\""));
    }

    #[test]
    fn parses_map_pairs_mixed() {
        // `{a => 1, b}` — one Pair, then one Bare (ADR-0005)
        let ast = ok("{a => 1, b}");
        let Ast::Map(items) = &ast[0].node else {
            panic!("expected Map, got {:?}", ast[0].node)
        };
        assert_eq!(items.len(), 2);
        let MapItem::Pair { key, value } = &items[0].node else {
            panic!("expected a Pair first, got {:?}", items[0].node)
        };
        assert!(matches!(key.node, Ast::Ident(ref k) if k == "a"));
        assert!(matches!(value.node, Ast::Int(1)));
        let MapItem::Bare(bare) = &items[1].node else {
            panic!("expected a Bare second, got {:?}", items[1].node)
        };
        assert!(matches!(bare.node, Ast::Ident(ref b) if b == "b"));
    }

    #[test]
    fn parses_pair_in_nonfirst_position() {
        // `{a, b => c}` — the fat arrow is recognized in the item loop,
        // not just the first-item path (ADR-0005)
        let ast = ok("{a, b => c}");
        let Ast::Map(items) = &ast[0].node else {
            panic!("expected Map")
        };
        assert_eq!(items.len(), 2);
        assert!(matches!(&items[0].node, MapItem::Bare(_)));
        let MapItem::Pair { key, value } = &items[1].node else {
            panic!(
                "expected Pair in non-first position, got {:?}",
                items[1].node
            )
        };
        assert!(matches!(key.node, Ast::Ident(ref k) if k == "b"));
        assert!(matches!(value.node, Ast::Ident(ref v) if v == "c"));
    }

    #[test]
    fn parses_pair_with_infix_sides() {
        // `{a + b => c * d, e}` — the key and value sides are the full infix
        // expressions: `=>` sits above the infix layer and separators still
        // cut items (ADR-0005, decision 2)
        let ast = ok("{a + b => c * d, e}");
        let Ast::Map(items) = &ast[0].node else {
            panic!("expected Map")
        };
        assert_eq!(items.len(), 2);
        let MapItem::Pair { key, value } = &items[0].node else {
            panic!("expected Pair, got {:?}", items[0].node)
        };
        let Ast::BinaryOp { op: kop, .. } = &key.node else {
            panic!("expected BinaryOp key")
        };
        assert_eq!(kop, "+");
        let Ast::BinaryOp { op: vop, .. } = &value.node else {
            panic!("expected BinaryOp value")
        };
        assert_eq!(vop, "*");
        assert!(matches!(&items[1].node, MapItem::Bare(_)));
    }

    #[test]
    fn parses_unicode_escapes() {
        // ADR-0030(1): \u{...} — a braced Unicode scalar, 1–6 hex digits
        let Ast::Str(s) = &ok(r#""a\u{e9}b\u{1F600}c""#)[0].node else {
            panic!("expected Str")
        };
        assert_eq!(s, "a\u{e9}b\u{1F600}c");
        // raw UTF-8 and raw CR are legal content without escapes (byte-exact
        // reading — the escape is input sugar, not a requirement)
        let Ast::Str(s) = &ok("\"a\u{e9}b\"")[0].node else {
            panic!("expected Str")
        };
        assert_eq!(s, "a\u{e9}b");
        // errors: surrogate, too many digits, empty, unbraced
        assert!(err(r#""\u{d800}""#)[0].message.contains("surrogate"));
        assert!(err(r#""\u{110000}""#)[0].message.contains("maximum"));
        assert!(err(r#""\u{}""#)[0].message.contains("empty"));
        assert!(err(r#""\u41""#)[0].message.contains("braced"));
    }

    #[test]
    fn parses_separated_numeric_literals() {
        // ADR-0030(3): the separators strip before the numeric parse
        assert!(matches!(ok("1_000_000")[0].node, Ast::Int(1000000)));
        assert!(matches!(ok("1_000.000_1")[0].node, Ast::Float(f) if (f - 1000.0001).abs() < 1e-9));
        assert!(matches!(ok("1000000")[0].node, Ast::Int(1000000)));
    }

    #[test]
    fn parses_stropped_idents() {
        // ADR-0030(7): stropping reaches keywords and non-charset names —
        // the stropped text is the name, legal anywhere an ident is
        // (variable, box head)
        let ast = ok("`end` = 5");
        assert!(matches!(ast[0].node, Ast::BinaryOp { ref op, .. } if op == "="));
        let ast = ok("`foo-bar`(1)");
        let Ast::Box { head, items } = &ast[0].node else {
            panic!("expected Box")
        };
        assert_eq!(head, "foo-bar");
        assert_eq!(items.len(), 1);
        // a stropped name as a clause-definition head
        let ast = ok("`try.and`(x):: x = 1 end");
        let Ast::BoxClause(head, params, body) = &ast[0].node else {
            panic!("expected BoxClause")
        };
        assert_eq!(head, "try.and");
        assert_eq!(params.len(), 1);
        assert_eq!(body.len(), 1);
    }

    #[test]
    fn parses_try_block_shapes() {
        // ADR-0030(6): the three block shapes, single- and multi-line
        assert!(matches!(ok("try a and b end")[0].node, Ast::TryAnd { .. }));
        assert!(matches!(
            ok("try a then b end")[0].node,
            Ast::TryThenElse {
                else_block: None,
                ..
            }
        ));
        assert!(matches!(
            ok("try a then b else c end")[0].node,
            Ast::TryThenElse {
                else_block: Some(_),
                ..
            }
        ));
        // separators are interchangeable inside blocks; mid-keywords are
        // hard terminators (operator lookahead never crosses them)
        let ast = ok("try\n a = 1\n+ 2\nand\n b = 3\nend");
        let Ast::TryAnd { blocks } = &ast[0].node else {
            panic!("expected TryAnd")
        };
        assert_eq!(blocks.len(), 2);
        assert!(matches!(blocks[0][0].node, Ast::BinaryOp { .. }));
        // nested blocks: the inner try consumes its own end
        let ast = ok("try try a and b end and c end");
        let Ast::TryAnd { blocks } = &ast[0].node else {
            panic!("expected TryAnd")
        };
        assert!(matches!(blocks[0][0].node, Ast::TryAnd { .. }));
        // a bare try block is not a construct
        assert!(err("try a end")[0].message.contains("try block needs"));
    }

    fn ident_list(block: &[Spanned<Ast>]) -> Vec<String> {
        block
            .iter()
            .map(|e| match &e.node {
                Ast::Ident(s) => s.clone(),
                other => panic!("expected Ident, got {other:?}"),
            })
            .collect()
    }

    fn chain_shape(node: &Spanned<Ast>) -> (Vec<(Vec<String>, Vec<String>)>, Option<Vec<String>>) {
        let Ast::TryThenElse {
            try_block,
            then_block,
            else_block,
        } = &node.node
        else {
            panic!("expected TryThenElse")
        };
        let mut arms = vec![(ident_list(try_block), ident_list(then_block))];
        let mut terminal = else_block.as_deref();
        while let Some(block) = terminal {
            if block.len() == 1
                && let Ast::TryThenElse {
                    try_block,
                    then_block,
                    else_block,
                } = &block[0].node
            {
                arms.push((ident_list(try_block), ident_list(then_block)));
                terminal = else_block.as_deref();
                continue;
            }
            break;
        }
        (arms, terminal.map(ident_list))
    }

    #[test]
    fn parses_try_or_chains_by_desugaring() {
        // ADR-0245(2): a chain with and without the terminal else desugars
        // into right-nested TryThenElse nodes.
        let with_else = ok("try a then b or c then d else e end");
        let (arms, terminal) = chain_shape(&with_else[0]);
        assert_eq!(
            arms,
            vec![
                (vec!["a".into()], vec!["b".into()]),
                (vec!["c".into()], vec!["d".into()]),
            ]
        );
        assert_eq!(terminal, Some(vec!["e".into()]));
        // right-nested node shape: the outer else holds the innermost node
        let Ast::TryThenElse {
            else_block: Some(outer_else),
            ..
        } = &with_else[0].node
        else {
            panic!("expected outer TryThenElse with else")
        };
        assert_eq!(outer_else.len(), 1);
        assert!(matches!(outer_else[0].node, Ast::TryThenElse { .. }));
        let Ast::TryThenElse {
            else_block: inner_else,
            ..
        } = &outer_else[0].node
        else {
            panic!("expected inner TryThenElse")
        };
        assert_eq!(inner_else.as_ref().map(|b| b.len()), Some(1));

        let without_else = ok("try a then b or c then d end");
        let (arms, terminal) = chain_shape(&without_else[0]);
        assert_eq!(arms.len(), 2);
        assert_eq!(terminal, None);

        // flat and nested spellings parse to the same chain shape
        let nested = ok("try a then b else try c then d else e end end");
        assert_eq!(chain_shape(&with_else[0]), chain_shape(&nested[0]));

        // a longer chain, flat and nested, is right-associated
        let flat3 = ok("try a then b or c then d or e then f else g end");
        let nested3 = ok("try a then b else try c then d else try e then f else g end end end");
        assert_eq!(chain_shape(&flat3[0]), chain_shape(&nested3[0]));
        assert_eq!(chain_shape(&flat3[0]).0.len(), 3);

        // or only after a then block: outside a chain, after try/and, after a
        // bare try block, and after else all error
        assert!(!err("a or b").is_empty());
        assert!(!err("or").is_empty());
        assert!(!err("try a and b or c then d end").is_empty());
        assert!(!err("try a or b then c end").is_empty());
        assert!(!err("try a then b else c or d then e end").is_empty());
        assert!(!err("try a then b or c and d then e end").is_empty());

        // stropping reaches the keyword; dotted names are ordinary idents
        let stropped = ok("`or` = 5");
        assert!(matches!(
            &stropped[0].node,
            Ast::BinaryOp { lhs, .. }
                if matches!(&lhs.node, Ast::Ident(s) if s == "or")
        ));
        let dotted = ok("int.or = 5");
        assert!(matches!(
            &dotted[0].node,
            Ast::BinaryOp { lhs, .. }
                if matches!(&lhs.node, Ast::Ident(s) if s == "int.or")
        ));

        // operator lookahead never crosses or: infix expressions stop at the
        // arm keyword and the next arm parses independently
        for src in [
            "try a then b\n+ 1\nor\nc then d = 2 end",
            "try a then b + 1 or c then d = 2 end",
        ] {
            let ast = ok(src);
            let Ast::TryThenElse {
                then_block,
                else_block: Some(outer_else),
                ..
            } = &ast[0].node
            else {
                panic!("expected chain TryThenElse")
            };
            assert_eq!(then_block.len(), 1);
            assert!(matches!(then_block[0].node, Ast::BinaryOp { .. }));
            let Ast::TryThenElse { then_block, .. } = &outer_else[0].node else {
                panic!("expected inner TryThenElse")
            };
            assert_eq!(then_block.len(), 1);
            assert!(matches!(then_block[0].node, Ast::BinaryOp { .. }));
        }
    }

    #[test]
    fn parses_placeholder_and_dedupe_examples() {
        // ADR-0004's examples, now front-end enforced (ADR-0005)
        let ast = ok("{_, _}");
        let Ast::Map(items) = &ast[0].node else {
            panic!("expected Map")
        };
        assert_eq!(items.len(), 2);
        assert!(items
            .iter()
            .all(|i| matches!(&i.node, MapItem::Bare(e) if matches!(e.node, Ast::Ident(ref s) if s == "_"))));
        let ast = ok("{foo() => 1, bar() => 2}");
        let Ast::Map(items) = &ast[0].node else {
            panic!("expected Map")
        };
        assert_eq!(items.len(), 2);
        assert!(
            items
                .iter()
                .all(|i| matches!(&i.node, MapItem::Pair { .. }))
        );
        // unbound variables parse in key position — bindable-key rejection
        // is a dynamic insertion check (ADR-0004), never a parse error
        assert!(matches!(&ok("{x => 1}")[0].node, Ast::Map(_)));
    }

    #[test]
    fn parses_map_comprehension_pair_binding() {
        // `{k => v for ...}` — the binding is the key/value Ast nodes,
        // equivalent to `map.collect(map, [k, v]:: ... end)` (ADR-0005)
        let ast = ok("{k => v for predicate(y), another_predicate(x, y)}");
        let Ast::MapComp { key, value, .. } = &ast[0].node else {
            panic!("expected MapComp, got {:?}", ast[0].node)
        };
        assert!(matches!(key.node, Ast::Ident(ref k) if k == "k"));
        assert!(matches!(value.node, Ast::Ident(ref v) if v == "v"));
        // the single-binding set comprehension is unchanged
        let ast = ok("{x for predicate(x)}");
        let Ast::SetComp { binding, .. } = &ast[0].node else {
            panic!("expected SetComp, got {:?}", ast[0].node)
        };
        assert!(matches!(binding.node, Ast::Ident(ref b) if b == "x"));
        // list comprehensions keep single bindings
        let ast = ok("[x for predicate(x)]");
        let Ast::ListComp { binding, .. } = &ast[0].node else {
            panic!("expected ListComp, got {:?}", ast[0].node)
        };
        assert!(matches!(binding.node, Ast::Ident(ref b) if b == "x"));
    }

    #[test]
    fn parses_splat_prefix_operators() {
        // generic prefix-operator branch: `@` becomes a PrefixOp node.
        // `@@` is no longer a token (ADR-0013): `@@bar(3, 4)` now parses as
        // *nested* PrefixOp "@" nodes — the front end stays permissive.
        let out = fmt("@foo(123)");
        assert!(out.contains("PrefixOp") && out.contains("\"@\""), "{out}");
        assert!(out.contains("foo") && out.contains("Int(123)"), "{out}");
        let nested = fmt("@@bar(3, 4)");
        let single = fmt("@ @bar(3, 4)");
        // nested splat-before: PrefixOp("@") over PrefixOp("@") over the box.
        // Compare Debug output with `span: Span { ... }` fields stripped, so
        // the one-space offset between the two texts doesn't matter.
        let strip_spans = |s: &str| -> String {
            let mut out = String::with_capacity(s.len());
            let mut rest = s;
            while let Some(i) = rest.find("span: Span {") {
                out.push_str(&rest[..i]);
                let after = &rest[i..];
                let close = after.find('}').expect("span debug closes");
                rest = &after[close + 1..];
            }
            out.push_str(rest);
            out
        };
        assert_eq!(
            strip_spans(&nested),
            strip_spans(&single),
            "expected nested collapse: {nested}"
        );
        assert!(nested.matches("PrefixOp").count() == 2, "{nested}");
        // in call-argument position (operator preceded by a separator)
        let out = fmt("foo(1, 2, @bar(3, 4))");
        assert!(out.contains("PrefixOp") && out.contains("\"@\""), "{out}");
    }

    #[test]
    fn parses_infix_operator_in_prefix_position() {
        // The generic prefix branch is permissive by design: an infix-only
        // operator before an operand parses as PrefixOp rather than erroring.
        let fmt = fmt("a + *b");
        assert!(fmt.contains("PrefixOp") && fmt.contains("\"*\""), "{fmt}");
    }

    #[test]
    fn parser_rejects_malformed() {
        // unbalanced parens / brackets
        assert!(!err("foo(db.doc(\"hi\")").is_empty());
        assert!(!err("foo(db.doc(\"hi\")))").is_empty());
        // unterminated string (lexer error)
        let e = err("foo(db.doc(\"abc)");
        assert!(e[0].message.contains("unterminated"));
        // unknown escape
        assert!(
            err("foo(db.doc(\"a \\qb\"))")[0]
                .message
                .contains("unknown string escape")
        );
        // chained comparison
        assert!(
            err("a = b = c")
                .iter()
                .any(|e| e.message.contains("chained"))
        );
        // missing end
        assert!(
            err("[x]:: g(x)")
                .iter()
                .any(|e| e.message.contains("'end'"))
        );
        assert!(!err("foo(").is_empty());
        // truncated input is rejected, not silently accepted
        assert!(
            err("a =")
                .iter()
                .any(|e| e.message.contains("expected an expression"))
        );
        assert!(
            err("a +")
                .iter()
                .any(|e| e.message.contains("expected an expression"))
        );
        // out-of-range numeric literal
        assert!(
            err("99999999999999999999999")
                .iter()
                .any(|e| e.message.contains("out of range"))
        );
        // error spans are within source bounds and point at the problem
        let e = err("a = b = c");
        assert!(
            e.iter()
                .all(|e| e.span.start < e.span.end && e.span.end <= "a = b = c".len())
        );
        // multiple errors collected via separator recovery
        assert!(!err("foo(), bar(").is_empty());
        // ADR-0005: `=>` is map-pair syntax — outside braces it reaches the
        // expression parser and is rejected
        assert!(
            err("a => b")
                .iter()
                .any(|e| e.message.contains("unexpected token"))
        );
        // nested pairs in value position are rejected, not silently associated
        assert!(
            err("{a => b => c}")
                .iter()
                .any(|e| e.message.contains("cannot nest"))
        );
        // ADR-0015: the pair-binding identifier restriction is lifted —
        // `{foo(x) => y for predicate(x)}` and `{x => foo(y) for predicate(y)}` now
        // parse (positive cases in `parses_language_doc_examples`)
        // pairs are structurally impossible outside braces — list and box
        // argument positions reject the fat arrow too
        assert!(
            err("[a => b]")
                .iter()
                .any(|e| e.message.contains("unexpected token"))
        );
        assert!(
            err("f(a => b)")
                .iter()
                .any(|e| e.message.contains("unexpected token"))
        );
    }
}

#[cfg(test)]
mod operator_item_tests {
    use super::*;

    fn fmt(src: &str) -> String {
        parse_top(src)
            .unwrap_or_else(|e| panic!("unexpected parse errors: {e:?}"))
            .iter()
            .map(|a| a.node.kind())
            .collect::<Vec<_>>()
            .join("; ")
    }

    fn count(src: &str) -> usize {
        parse_top(src)
            .unwrap_or_else(|e| panic!("unexpected parse errors: {e:?}"))
            .len()
    }

    fn ok(src: &str) -> Vec<Spanned<Ast>> {
        parse_top(src).unwrap_or_else(|e| panic!("unexpected parse errors: {e:?}"))
    }

    fn err(src: &str) -> Vec<ParseError> {
        match parse_top(src) {
            Ok(ast) => panic!("expected parse errors, got {ast:?}"),
            Err(e) => e,
        }
    }

    /// ADR-0024: every operator symbol heads an entry-shaped item
    /// (glossary entries are such items).
    #[test]
    fn operator_heads_parse_as_items() {
        for (src, head) in [
            ("=(db.doc(\"u\"))", "="),
            ("!=(db.doc(\"n\"))", "!="),
            ("<(db.doc(\"lt\"))", "<"),
            (">(db.doc(\"gt\"))", ">"),
            ("<=(db.doc(\"le\"))", "<="),
            (">=(db.doc(\"ge\"))", ">="),
            ("+(db.doc(\"add\"))", "+"),
            ("-(db.doc(\"sub\"))", "-"),
            ("*(db.doc(\"mul\"))", "*"),
            ("/(db.doc(\"div\"))", "/"),
        ] {
            let ast = parse_top(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
            assert_eq!(ast.len(), 1, "{src}");
            match &ast[0].node {
                Ast::Box { head: h, .. } => assert_eq!(h, head, "{src}"),
                other => panic!("{src}: expected Box, got {other:?}"),
            }
        }
    }

    /// The carve-out is uniform: a complete expression ends before an
    /// operator-headed item, across separators (the infix ladders used to
    /// swallow the item's head as infix continuation).
    #[test]
    fn complete_expression_ends_before_operator_head() {
        // two predicate items: `x = 1` then the box `+(sum, 2, 3)`
        assert_eq!(count("x = 1\n+(sum, 2, 3)"), 2);
        assert_eq!(count("foo(a)\n=(b, c)"), 2);
        assert_eq!(count("foo(a), +(b, c)"), 2);
        // ADR-0154: the comma-less single-expression paren after a complete
        // expression is a grouped operand on the SAME line — `x = 1\n-(x)`
        // keeps its newline, so the operator heads the next item (the
        // argument-list shape decides the same way: both are `BinaryOp; Box`)
        assert_eq!(fmt("x = 1\n-(x)"), "BinaryOp; Box");
        assert_eq!(fmt("x = 1\n-(x, y)"), "BinaryOp; Box");
        // without a paren, infix continuation across the newline wins —
        // `foo() - x` as one expression, consistent with `a +\nb`
        let out = fmt("foo()\n-x");
        assert_eq!(out, "BinaryOp");
        // a fresh unary prefix expression still parses
        let out = fmt("-x");
        assert_eq!(out, "PrefixOp");
        // infix across a newline WITHOUT a following paren is still infix
        let out = fmt("a +\nb");
        assert!(out.contains("BinaryOp") && !out.contains(";"), "{out}");
        // infix `=` across the newline is one comparison; the chained form
        // `a =\nb = c` is the documented parse error (pinned in mod tests)
        let out = fmt("a =\nb");
        assert_eq!(out, "BinaryOp");
    }

    /// ADR-0154: the grouped paren and the paren-shape carve-out. After a
    /// complete expression the paren's shape decides — an argument list (a
    /// top-level comma, an empty body, a non-expression, an unclosed paren)
    /// ends the item; a single closing expression is a grouped operand and
    /// infix continues. Item-start and operand-start heads are unchanged.
    #[test]
    fn grouped_paren_and_the_shape_decided_carve_out() {
        // the report's case: one predicate, infix over a grouped operand
        assert_eq!(fmt("a + (b * c)"), "BinaryOp");
        assert_eq!(count("a + (b * c)"), 1);
        // grouping nests; `=` never becomes a box head mid-expression
        assert_eq!(fmt("x = (1 + 2) * 3"), "BinaryOp");
        assert_eq!(count("x = (1 + 2) * 3"), 1);
        // a parenthesized comparison is a grouped operand, not a box head
        assert_eq!(fmt("a == (b == c)"), "BinaryOp");
        // argument slots group too — `(b)` is the value `b`, not a call a(b)
        let ast = ok("foo(a, (b))");
        let Ast::Box { items, .. } = &ast[0].node else {
            panic!("expected Box, got {:?}", ast[0].node)
        };
        assert_eq!(items.len(), 2);
        // multiline and soft-wrapped infix over parens stay one predicate
        // — the operator on the expression's line, the shape check decides
        assert_eq!(fmt("x = 1 +\n(b * c)"), "BinaryOp");
        assert_eq!(fmt("a + (b\n+ c)"), "BinaryOp");
        // an operator starting the NEXT line is the item signal — the
        // box-head form, parens' contents aside (the soft-wrapped spelling
        // wraps the operator onto the previous line instead)
        assert_eq!(fmt("x = a\n+ (b * c)"), "BinaryOp; Box");
        // the operator-entry sequence stays entries (the infra() shape —
        // the shape-only probe fused these into one comparison)
        assert_eq!(count("<(db.doc(\"lt\"))\n>=(db.doc(\"ge\"))"), 2);
        // same-line juxtaposition defers to the paren's shape: single
        // expression → infix; argument list → the next item, as before
        assert_eq!(fmt("x = 1 -(x)"), "BinaryOp");
        assert_eq!(fmt("x = 1 +(sum, 2, 3)"), "BinaryOp; Box");
        // the argument-list shape still ends the item (ADR-0024 preserved)
        assert_eq!(count("x = 1\n+(sum, 2, 3)"), 2);
        assert_eq!(count("foo(a)\n=(b, c)"), 2);
        assert_eq!(count("foo(a), +(b, c)"), 2);
        // the empty slot list is the operator-as-value item, not a grouping
        assert_eq!(fmt("x = 1\n+()"), "BinaryOp; Box");
        // operand-start operator parens keep the box reading (round-trip:
        // the printer's only spelling for a single-slot operator box). The
        // box nests under the comparison — `=` is not itself paren-followed.
        let ast = ok("x = -(y)");
        let Ast::BinaryOp { rhs, .. } = &ast[0].node else {
            panic!("expected BinaryOp, got {:?}", ast[0].node)
        };
        assert_eq!(rhs.node.kind(), "Box");
        assert_eq!(fmt("x = +(1, 2)"), "BinaryOp");
        assert_eq!(fmt("foo(y, -(x))"), "Box");
        // `(a, b)` is an error (no tuples); `()` too (no unit value) — where
        // the paren reaches the grouped arm; after an operator the shape
        // check classifies the same spellings an argument list instead
        assert!(!err("foo((a, b))")[0].incomplete);
        assert!(!err("foo(())")[0].incomplete);
        // unclosed grouping classifies incomplete (ADR-0063 decision 4)
        assert!(err("x = (1 + 2")[0].incomplete);
    }
}

#[cfg(test)]
mod classification_tests {
    use super::*;

    fn err(src: &str) -> Vec<ParseError> {
        match parse_top(src) {
            Ok(ast) => panic!("expected parse errors, got {ast:?}"),
            Err(e) => e,
        }
    }

    /// ADR-0063 decision 4: the incomplete-vs-invalid classification. The
    /// matrix is the retired continuation heuristic's four cases (unbalanced
    /// brackets, unterminated strings, `::`/`try` awaiting `end`) plus the
    /// invalid forms no continuation can fix — `string.parse` surfaces the
    /// flag, and the REPL's enter decision consumes it (incomplete → keep
    /// editing; invalid → submit so the transcript records the error).
    #[test]
    fn incomplete_vs_invalid_classification() {
        let incomplete = |src: &str| {
            let e = &err(src)[0];
            assert!(e.incomplete, "{src:?} should classify incomplete: {e:?}");
        };
        let invalid = |src: &str| {
            let e = &err(src)[0];
            assert!(!e.incomplete, "{src:?} should classify invalid: {e:?}");
        };
        // Unbalanced brackets — exhaustion inside each opener.
        incomplete("foo(");
        incomplete("foo(1,");
        incomplete("[1, 2");
        incomplete("{a => 1");
        incomplete("x = (1 + 2");
        // Unterminated string — the lexer's exhaustion case.
        incomplete("s = \"hi");
        incomplete("`end");
        // `::` and `try` awaiting their `end`.
        incomplete("p:: foo(x)");
        incomplete("p::");
        incomplete("try foo(x)");
        incomplete("try foo(x) then");
        // A lone-block try is a construct-shape error — mid-token, invalid
        // (the retired heuristic called it complete; the real parse knows
        // better — one of the classification's gains).
        invalid("try foo(x) end");
        // Everything after `incomplete` here is invalid: no continuation can
        // fix the prefix.
        invalid("foo(1))");
        invalid("foo)");
        // A terminated string with a broken escape is invalid; the same
        // escape cut off by EOF is exhaustion — the quote never closed.
        invalid("s = \"hi\\u{}\"");
        incomplete("s = \"hi\\u{41");
        invalid("p:: foo(x) end end");
        invalid(")");
        // And the forms that parse at all carry no error to classify.
        assert!(parse_top("foo(1)").is_ok());
        assert!(parse_top("s = \"hi\"").is_ok());
        assert!(parse_top("p:: foo(x) end").is_ok());
        assert!(parse_top("try foo(x) and ok() end").is_ok());
    }
}

#[cfg(test)]
mod probe_tmp2 {
    use super::*;
    #[test]
    fn probe() {
        for src in ["foo(a, (b))", "foo((b))"] {
            match parse_top(src) {
                Ok(ast) => println!("{src:?} =>\n{ast:#?}"),
                Err(e) => println!("{src:?} => ERR {e:?}"),
            }
        }
    }
}

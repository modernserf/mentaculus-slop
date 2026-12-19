//! The `.mnt` source formatter (ADR-0235).
//!
//! Consumes the concrete-syntax AST plus the lexer's structured separator
//! trivia (ADR-0235 decision 1) and emits canonical layout: forward comment
//! attachment with the same-line trailing exception, the insertion-plus-cap
//! blank-line policy, and the column-100 flat-first walk with newline as the
//! separator in broken groups. Every source code token is preserved verbatim
//! (spelling, grouping parentheses, and order); only separators, whitespace,
//! and comment indentation change. The correctness contract is decision 8:
//! `parse(format(src))` equals `parse(src)` as values, and formatting is
//! idempotent.

use crate::ast::{Ast, MapItem, Spanned};
use crate::lexer::{Comment, Span, Tok, TokType, Trivia, lex};
use crate::parser::parse_top;
use std::collections::HashMap;
use std::fmt;

/// The source line width model (ADR-0235 decision 5): columns, not pixels.
pub const WIDTH: usize = 100;
/// The corpus indentation unit — 4-space attr indent, one-level body indents.
pub const INDENT: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatError {
    pub message: String,
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for FormatError {}

/// Format a whole `.mnt` source string. Fails on lex/parse errors (the
/// formatter is defined only over valid source).
pub fn format_source(src: &str) -> Result<String, FormatError> {
    let toks = lex(src).map_err(|e| FormatError {
        message: format!("lex error at byte {}: {}", e.span.start, e.message),
    })?;
    let ast = parse_top(src).map_err(|errs| FormatError {
        message: errs
            .first()
            .map(|e| format!("parse error at byte {}: {}", e.span.start, e.message))
            .unwrap_or_else(|| "parse error".into()),
    })?;
    let mut f = Formatter::new(src, toks)?;
    f.format_top(&ast);
    Ok(f.finish())
}

#[derive(Debug, Clone)]
struct LComment {
    text: String,
    blank_before: bool,
}

#[derive(Debug, Default)]
struct Printer {
    lines: Vec<String>,
    cur: String,
    cur_indent: usize,
    line_open: bool,
    pending_blank: bool,
    line_comment: bool,
}

impl Printer {
    fn col(&self) -> usize {
        if !self.line_open {
            return 0;
        }
        let last = self.cur.rsplit('\n').next().unwrap_or("");
        self.cur_indent + last.chars().count()
    }

    fn ensure_blank(&mut self) {
        self.pending_blank = true;
    }

    fn materialize_blank(&mut self) {
        if self.pending_blank {
            if !self.lines.is_empty() && !self.lines.last().unwrap().is_empty() {
                self.lines.push(String::new());
            }
            self.pending_blank = false;
        }
    }

    /// Finish the current line and start a fresh one at `indent`. A pending
    /// blank line is materialized between the finished line and the new one
    /// (at most one blank line anywhere: the cap).
    fn break_to(&mut self, indent: usize) {
        self.line_comment = false;
        if self.line_open {
            if self.cur.is_empty() {
                self.cur_indent = indent;
                self.materialize_blank();
                return;
            }
            let text = format!("{}{}", " ".repeat(self.cur_indent), self.cur);
            self.lines.push(text);
            self.cur.clear();
            self.line_open = false;
        }
        self.cur_indent = indent;
        self.line_open = true;
        self.materialize_blank();
    }

    fn write_text(&mut self, s: &str, indent: usize) {
        if self.line_comment {
            self.line_comment = false;
            self.break_to(indent);
        }
        if !self.line_open {
            self.break_to(indent);
        }
        if self.cur.is_empty() && self.pending_blank {
            self.materialize_blank();
        }
        self.cur.push_str(s);
    }

    fn append(&mut self, s: &str) {
        if !self.line_open {
            self.break_to(self.cur_indent);
        }
        self.cur.push_str(s);
    }

    fn finish(mut self) -> String {
        self.line_comment = false;
        if self.line_open && !self.cur.is_empty() {
            let text = format!("{}{}", " ".repeat(self.cur_indent), self.cur);
            self.lines.push(text);
        }
        while self.lines.last().is_some_and(|l| l.is_empty()) {
            self.lines.pop();
        }
        if self.lines.is_empty() {
            String::new()
        } else {
            let mut out = self.lines.join("\n");
            out.push('\n');
            out
        }
    }
}

struct Formatter<'a> {
    src: &'a str,
    tokens: Vec<Tok>,
    /// Own-line comments (including the file-top band) attached forward to
    /// each token, with per-comment blank-line flags.
    leading: Vec<Vec<LComment>>,
    /// A blank line sits between the last leading comment and its token.
    leading_after_blank: Vec<bool>,
    /// Same-line comment anchored after each token (verbatim).
    trailing: Vec<Option<String>>,
    /// A blank line sits between the previous content (token or trailing
    /// comment) and the first content of the gap before this token.
    gap_blank_before: Vec<bool>,
    prefix_leading: Vec<usize>,
    prefix_trailing: Vec<usize>,
    prefix_blank: Vec<usize>,
    /// Matching closer token index for each opening delimiter token.
    matching: Vec<Option<usize>>,
    eof_comments: Vec<LComment>,
    printer: Printer,
    flat_cache: HashMap<usize, String>,
    emitted_leading: Vec<bool>,
}

fn count_newlines(s: &str) -> usize {
    s.bytes().filter(|&b| b == b'\n').count()
}

impl<'a> Formatter<'a> {
    fn new(src: &'a str, toks: Vec<Tok>) -> Result<Self, FormatError> {
        let n_toks = toks.len();
        let mut tokens: Vec<Tok> = Vec::new();
        let mut gaps: Vec<Trivia> = Vec::new();
        let mut pending = Trivia::default();
        for t in toks {
            if t.ty == TokType::Separator {
                pending.comments.extend(t.trivia.comments);
                pending.newlines += t.trivia.newlines;
                pending.commas += t.trivia.commas;
            } else {
                gaps.push(std::mem::take(&mut pending));
                tokens.push(t);
            }
        }
        gaps.push(pending);
        let n = tokens.len();
        if gaps.len() != n + 1 {
            return Err(FormatError {
                message: "internal: gap count mismatch".into(),
            });
        }

        let mut leading: Vec<Vec<LComment>> = vec![Vec::new(); n];
        let mut leading_after_blank = vec![false; n];
        let mut trailing: Vec<Option<String>> = vec![None; n];
        let mut gap_blank_before = vec![false; n];
        let mut eof_comments: Vec<LComment> = Vec::new();

        for gi in 0..=n {
            let trivia = &gaps[gi];
            let comments: &[Comment] = &trivia.comments;
            let prev_token = if gi > 0 { Some(gi - 1) } else { None };
            let next_token = if gi < n { Some(gi) } else { None };

            let mut prev_end = prev_token.map(|pi| tokens[pi].span.end).unwrap_or(0);
            let mut ci = 0usize;

            // Same-line trailing comment: a comment beginning on the same
            // line as the preceding token anchors backward to it.
            if let Some(pi) = prev_token {
                if !comments.is_empty() {
                    let c0 = &comments[0];
                    let between = &src[tokens[pi].span.end..c0.span.start];
                    if count_newlines(between) == 0 {
                        trailing[pi] = Some(c0.text.clone());
                        prev_end = c0.span.end;
                        ci = 1;
                    }
                }
            }

            let mut prev_was_comment = ci > 0; // trailing comment consumed
            let mut first_leading = true;
            let mut attached: Vec<LComment> = Vec::new();
            for c in &comments[ci..] {
                let seg = &src[prev_end..c.span.start];
                let nl = count_newlines(seg);
                let blank = nl >= 2 && !(gi == 0 && first_leading);
                first_leading = false;
                attached.push(LComment {
                    text: c.text.clone(),
                    blank_before: blank,
                });
                prev_end = c.span.end;
                prev_was_comment = true;
            }

            let next_start = next_token
                .map(|ti| tokens[ti].span.start)
                .unwrap_or(src.len());
            let seg = &src[prev_end..next_start];
            let nl = count_newlines(seg);
            // Two LFs between content lines mean one blank line. Ignore a
            // leading blank band at the very top of the file.
            let top_blank = gi == 0 && attached.is_empty() && !prev_was_comment;
            let tail_blank = nl >= 2 && !top_blank;

            if let Some(ti) = next_token {
                if !attached.is_empty() {
                    gap_blank_before[ti] = attached[0].blank_before;
                    if tail_blank {
                        leading_after_blank[ti] = true;
                    }
                    leading[ti] = attached;
                } else {
                    gap_blank_before[ti] = tail_blank;
                }
            } else {
                // EOF comments (or trailing comments after the last token).
                if !attached.is_empty() {
                    eof_comments = attached;
                    if tail_blank {
                        // blank after EOF comments is dropped at EOF
                    }
                }
            }
        }

        // Prefix sums for O(1) flat-eligibility checks over token ranges.
        let mut prefix_leading = vec![0usize; n + 1];
        let mut prefix_trailing = vec![0usize; n + 1];
        let mut prefix_blank = vec![0usize; n + 1];
        for i in 0..n {
            prefix_leading[i + 1] = prefix_leading[i] + usize::from(!leading[i].is_empty());
            prefix_trailing[i + 1] = prefix_trailing[i] + usize::from(trailing[i].is_some());
            let any_blank = gap_blank_before[i]
                || leading_after_blank[i]
                || leading[i].iter().any(|c| c.blank_before);
            prefix_blank[i + 1] = prefix_blank[i] + usize::from(any_blank);
        }

        // Matching closer indices for delimiters.
        let mut matching = vec![None; n];
        let mut stack: Vec<(usize, TokType)> = Vec::new();
        for (i, t) in tokens.iter().enumerate() {
            match t.ty {
                TokType::OpenParen | TokType::OpenBracket | TokType::OpenBrace => {
                    stack.push((i, t.ty));
                }
                TokType::CloseParen | TokType::CloseBracket | TokType::CloseBrace => {
                    if let Some((oi, ot)) = stack.pop() {
                        let ok = matches!(
                            (ot, t.ty),
                            (TokType::OpenParen, TokType::CloseParen)
                                | (TokType::OpenBracket, TokType::CloseBracket)
                                | (TokType::OpenBrace, TokType::CloseBrace)
                        );
                        if !ok {
                            return Err(FormatError {
                                message: "lex error at byte 0: mismatched delimiters".into(),
                            });
                        }
                        matching[oi] = Some(i);
                    } else {
                        return Err(FormatError {
                            message: "lex error at byte 0: unmatched closer".into(),
                        });
                    }
                }
                _ => {}
            }
        }
        if !stack.is_empty() {
            return Err(FormatError {
                message: "lex error at byte 377: unmatched opener".into(),
            });
        }
        let _ = n_toks;

        Ok(Self {
            src,
            tokens,
            leading,
            leading_after_blank,
            trailing,
            gap_blank_before,
            prefix_leading,
            prefix_trailing,
            prefix_blank,
            matching,
            eof_comments,
            printer: Printer::default(),
            flat_cache: HashMap::new(),
            emitted_leading: vec![false; n],
        })
    }

    fn finish(self) -> String {
        self.printer.finish()
    }

    fn tok_raw(&self, idx: usize) -> &'a str {
        let sp = self.tokens[idx].span;
        &self.src[sp.start..sp.end]
    }

    fn range(&self, span: Span) -> (usize, usize) {
        let lo = self.tokens.partition_point(|t| t.span.start < span.start);
        let hi = self.tokens.partition_point(|t| t.span.end <= span.end);
        (lo, hi)
    }

    fn strip_parens(&self, mut lo: usize, mut hi: usize) -> (usize, usize, usize) {
        let mut w = 0usize;
        while lo < hi
            && self.tokens[lo].ty == TokType::OpenParen
            && self.matching[lo] == Some(hi - 1)
        {
            lo += 1;
            hi -= 1;
            w += 1;
        }
        (lo, hi, w)
    }

    fn can_flat_range(&self, lo: usize, hi: usize) -> bool {
        if lo >= hi || hi > self.tokens.len() {
            return false;
        }
        // A trailing comment is allowed only on the range's last token: the
        // flat writer appends it on the item's line after the flat text.
        if self.prefix_trailing[hi - 1] != self.prefix_trailing[lo] {
            return false;
        }
        if self.prefix_leading[hi] != self.prefix_leading[lo + 1] {
            return false;
        }
        if self.prefix_blank[hi] != self.prefix_blank[lo + 1] {
            return false;
        }
        true
    }

    fn emit_leading(&mut self, idx: usize, indent: usize) {
        if idx >= self.emitted_leading.len() || self.emitted_leading[idx] {
            return;
        }
        self.emitted_leading[idx] = true;
        if self.leading[idx].is_empty() {
            return;
        }
        let comments = self.leading[idx].clone();
        for c in comments {
            if c.blank_before {
                self.printer.ensure_blank();
            }
            self.printer.break_to(indent);
            self.printer.write_text(&c.text, indent);
        }
        if self.leading_after_blank[idx] {
            self.printer.ensure_blank();
        }
        self.printer.break_to(indent);
    }

    fn write_token(&mut self, idx: usize, indent: usize) {
        self.emit_leading(idx, indent);
        let raw = self.tok_raw(idx).to_string();
        self.printer.write_text(&raw, indent);
        if let Some(c) = self.trailing[idx].clone() {
            self.printer.write_text(" ", indent);
            self.printer.write_text(&c, indent);
            self.printer.line_comment = true;
        }
    }

    fn write_flat(&mut self, s: &str, indent: usize) {
        self.printer.write_text(s, indent);
    }

    /// Write a flat rendering of token range `[lo, hi)` in one line and
    /// append any trailing comment anchored to its last token.
    fn write_flat_range(&mut self, s: &str, lo: usize, hi: usize, indent: usize) {
        self.printer.write_text(s, indent);
        if hi > lo {
            if let Some(c) = self.trailing[hi - 1].clone() {
                self.printer.write_text(" ", indent);
                self.printer.write_text(&c, indent);
                self.printer.line_comment = true;
            }
        }
    }

    fn flat_of(&mut self, node: &Spanned<Ast>) -> String {
        let key = node as *const Spanned<Ast> as usize;
        if let Some(s) = self.flat_cache.get(&key) {
            return s.clone();
        }
        let (orig_lo, orig_hi) = self.range(node.span);
        let (lo, hi, w) = self.strip_parens(orig_lo, orig_hi);
        let core = self.flat_core(&node.node, lo, hi);
        let s = if w == 0 {
            core
        } else {
            format!("{}{}{}", "(".repeat(w), core, ")".repeat(w))
        };
        self.flat_cache.insert(key, s.clone());
        s
    }

    fn flat_map_item(&mut self, item: &Spanned<MapItem>) -> String {
        match &item.node {
            MapItem::Bare(k) => self.flat_of(k),
            MapItem::Pair { key, value } => {
                format!("{} => {}", self.flat_of(key), self.flat_of(value))
            }
        }
    }

    fn flat_seq(&mut self, seq: &[Spanned<Ast>]) -> String {
        seq.iter()
            .map(|e| self.flat_of(e))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn flat_clause_tail(&mut self, body: &[Spanned<Ast>]) -> String {
        let b = self.flat_seq(body);
        if b.is_empty() {
            ":: end".to_string()
        } else {
            format!(":: {b} end")
        }
    }

    fn flat_try_body(&mut self, seq: &[Spanned<Ast>]) -> String {
        let b = self.flat_seq(seq);
        if b.is_empty() {
            String::new()
        } else {
            format!(" {b}")
        }
    }

    fn flat_core(&mut self, node: &Ast, lo: usize, hi: usize) -> String {
        match node {
            Ast::Int(_) | Ast::Float(_) | Ast::Str(_) | Ast::Bytes(_) | Ast::Ident(_) => {
                let mut s = String::new();
                for i in lo..hi {
                    s.push_str(self.tok_raw(i));
                }
                s
            }
            Ast::Box { items, .. } => {
                let head = self.tok_raw(lo).to_string();
                let inner: Vec<String> = items.iter().map(|i| self.flat_of(i)).collect();
                format!("{}({})", head, inner.join(", "))
            }
            Ast::BoxClause(_, params, body) => {
                let head = self.tok_raw(lo).to_string();
                let p: Vec<String> = params.iter().map(|i| self.flat_of(i)).collect();
                format!("{}({}){}", head, p.join(", "), self.flat_clause_tail(body))
            }
            Ast::ListClause(params, body) => {
                let p: Vec<String> = params.iter().map(|i| self.flat_of(i)).collect();
                format!("[{}]{}", p.join(", "), self.flat_clause_tail(body))
            }
            Ast::VarClause(_, body) => {
                let head = self.tok_raw(lo).to_string();
                format!("{}{}", head, self.flat_clause_tail(body))
            }
            Ast::List(items) => {
                let inner: Vec<String> = items.iter().map(|i| self.flat_of(i)).collect();
                format!("[{}]", inner.join(", "))
            }
            Ast::Map(items) => {
                let inner: Vec<String> = items.iter().map(|i| self.flat_map_item(i)).collect();
                format!("{{{}}}", inner.join(", "))
            }
            Ast::ListComp {
                binding,
                predicates,
            } => {
                let p: Vec<String> = predicates.iter().map(|i| self.flat_of(i)).collect();
                format!("[{} for {}]", self.flat_of(binding), p.join(", "))
            }
            Ast::SetComp {
                binding,
                predicates,
            } => {
                let p: Vec<String> = predicates.iter().map(|i| self.flat_of(i)).collect();
                format!("{{{} for {}}}", self.flat_of(binding), p.join(", "))
            }
            Ast::MapComp {
                key,
                value,
                predicates,
            } => {
                let p: Vec<String> = predicates.iter().map(|i| self.flat_of(i)).collect();
                format!(
                    "{{{} => {} for {}}}",
                    self.flat_of(key),
                    self.flat_of(value),
                    p.join(", ")
                )
            }
            Ast::BinaryOp { op, lhs, rhs } => {
                format!("{} {} {}", self.flat_of(lhs), op, self.flat_of(rhs))
            }
            Ast::PrefixOp { op, operand } => {
                format!("{}{}", op, self.flat_of(operand))
            }
            Ast::TryAnd { blocks } => {
                let mut s = String::from("try");
                for (i, b) in blocks.iter().enumerate() {
                    s.push_str(&self.flat_try_body(b));
                    if i + 1 < blocks.len() {
                        s.push_str(" and");
                    }
                }
                s.push_str(" end");
                s
            }
            Ast::TryThenElse {
                try_block,
                then_block,
                else_block,
            } => {
                let (arms, final_else) =
                    flatten_try_chain(try_block, then_block, else_block.as_deref());
                let mut s = String::from("try");
                for (i, (tb, nb)) in arms.iter().enumerate() {
                    if i > 0 {
                        s.push_str(" or");
                    }
                    s.push_str(&self.flat_try_body(tb));
                    s.push_str(" then");
                    s.push_str(&self.flat_try_body(nb));
                }
                if let Some(eb) = final_else {
                    s.push_str(" else");
                    s.push_str(&self.flat_try_body(eb));
                }
                s.push_str(" end");
                s
            }
        }
    }

    fn format_top(&mut self, items: &[Spanned<Ast>]) {
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                self.printer.ensure_blank();
            }
            self.printer.break_to(0);
            if is_entry_box(item) {
                self.format_entry_box(item, 0);
            } else {
                self.format_node(item, 0, false);
            }
        }
        if !self.eof_comments.is_empty() {
            let comments = self.eof_comments.clone();
            if !items.is_empty() {
                self.printer.break_to(0);
            }
            for (ci, c) in comments.iter().enumerate() {
                if c.blank_before || (ci == 0 && !items.is_empty() && false) {
                    self.printer.ensure_blank();
                }
                self.printer.break_to(0);
                self.printer.write_text(&c.text, 0);
            }
        }
    }

    fn format_entry_box(&mut self, node: &Spanned<Ast>, indent: usize) {
        let Ast::Box { items, .. } = &node.node else {
            self.format_node(node, indent, false);
            return;
        };
        if items.is_empty() {
            self.format_node(node, indent, false);
            return;
        }
        let (orig_lo, orig_hi) = self.range(node.span);
        self.emit_leading(orig_lo, indent);
        let (lo, hi, w) = self.strip_parens(orig_lo, orig_hi);
        // Preserve any grouping parens around an entry (unusual but legal).
        for i in orig_lo..lo {
            self.write_token(i, indent);
        }
        let _ = hi;
        let open = lo + 1;
        let close = self.matching[open].unwrap();
        self.write_token(lo, indent);
        self.write_token(open, indent);
        let item_indent = indent + INDENT;
        for (i, item) in items.iter().enumerate() {
            let first = self.range(item.span).0;
            let clause = is_clause_attr(item);
            let forced_blank = i > 0 && clause;
            let preserved = i > 0 && !clause && self.gap_blank_before[first];
            if forced_blank || preserved {
                self.printer.ensure_blank();
            }
            if i > 0 && self.needs_boundary_comma(first) {
                self.printer.append(",");
            }
            self.printer.break_to(item_indent);
            self.format_node(item, item_indent, clause);
        }
        self.printer.break_to(indent);
        self.write_token(close, indent);
        for i in (close + 1)..orig_hi {
            self.write_token(i, indent);
        }
        if w > 0 {
            // wrappers already emitted in ranges above
            let _ = (lo, hi);
        }
    }

    /// True when an item whose first code token is `first` must be preceded
    /// by a comma (rather than a bare newline) to keep it a separate item:
    /// the parser's infix ladders cross newlines, so a new item beginning
    /// with an infix operator that is not the box-head `op(` form would
    /// otherwise continue the previous expression. (Value-equality safety
    /// valve over ADR-0235 decision 7's newline-separator rule.)
    fn needs_boundary_comma(&self, first: usize) -> bool {
        if first >= self.tokens.len() {
            return false;
        }
        let t = &self.tokens[first];
        if t.ty != TokType::Operator {
            return false;
        }
        if !matches!(
            t.text.as_str(),
            "+" | "-" | "*" | "/" | "=" | "==" | "!=" | "<" | ">" | "<=" | ">="
        ) {
            return false;
        }
        // `op(` after a newline is the box-head carve-out (ADR-0154): safe.
        if self
            .tokens
            .get(first + 1)
            .is_some_and(|n| n.ty == TokType::OpenParen)
        {
            return false;
        }
        true
    }

    fn format_node(&mut self, node: &Spanned<Ast>, indent: usize, force_break: bool) {
        let (orig_lo, orig_hi) = self.range(node.span);
        self.emit_leading(orig_lo, indent);
        let flat = self.flat_of(node);
        let col = self.printer.col();
        let fits = col + flat.chars().count() <= WIDTH;
        if !force_break && self.can_flat_range(orig_lo, orig_hi) && fits {
            self.write_flat_range(&flat, orig_lo, orig_hi, indent);
            return;
        }
        let (lo, hi, w) = self.strip_parens(orig_lo, orig_hi);
        for i in orig_lo..lo {
            self.write_token(i, indent);
        }
        self.format_core_broken(node, lo, hi, indent);
        for i in (hi)..orig_hi {
            self.write_token(i, indent);
        }
        let _ = w;
    }

    fn format_core_broken(&mut self, node: &Spanned<Ast>, lo: usize, hi: usize, indent: usize) {
        match &node.node {
            Ast::Int(_) | Ast::Float(_) | Ast::Str(_) | Ast::Bytes(_) | Ast::Ident(_) => {
                for i in lo..hi {
                    self.write_token(i, indent);
                }
            }
            Ast::Box { items, .. } => {
                let open = lo + 1;
                let close = hi - 1;
                debug_assert_eq!(self.matching[open], Some(close));
                let sole_hug = self.box_hugs_child(items, indent);
                let multi_hug = !sole_hug && self.box_hugs_all_composites(items, open, close);
                self.write_token(lo, indent);
                self.write_token(open, indent);
                if sole_hug {
                    self.format_node(&items[0], indent, false);
                    self.write_token(close, indent);
                } else if multi_hug {
                    for (i, item) in items.iter().enumerate() {
                        if i > 0 {
                            self.printer.write_text(", ", indent);
                        }
                        self.format_node(item, indent, false);
                    }
                    self.write_token(close, indent);
                } else {
                    self.format_broken_items(items, open + 1, close, indent);
                    self.printer.break_to(indent);
                    self.write_token(close, indent);
                }
            }
            Ast::List(items) => {
                let open = lo;
                let close = hi - 1;
                self.write_token(open, indent);
                self.format_broken_items(items, open + 1, close, indent);
                self.printer.break_to(indent);
                self.write_token(close, indent);
            }
            Ast::Map(items) => {
                let open = lo;
                let close = hi - 1;
                self.write_token(open, indent);
                let item_indent = indent + INDENT;
                for (i, item) in items.iter().enumerate() {
                    let first = self.range(item.span).0;
                    if i > 0 && self.needs_boundary_comma(first) {
                        self.printer.append(",");
                    }
                    self.printer.break_to(item_indent);
                    self.format_map_item(item, item_indent);
                }
                self.printer.break_to(indent);
                self.write_token(close, indent);
            }
            Ast::BoxClause(_, params, body) => {
                let head = lo;
                let open = lo + 1;
                let close = self.matching[open].unwrap();
                let colon = close + 1;
                self.format_call_header(head, open, close, params, indent);
                self.write_token(colon, indent);
                self.format_clause_body(body, hi - 1, indent);
            }
            Ast::ListClause(params, body) => {
                let open = lo;
                let close = self.matching[open].unwrap();
                let colon = close + 1;
                let header_flat = {
                    let p: Vec<String> = params.iter().map(|i| self.flat_of(i)).collect();
                    format!("[{}]", p.join(", "))
                };
                let col = self.printer.col();
                if self.can_flat_range(open, close + 1)
                    && col + header_flat.chars().count() <= WIDTH
                {
                    self.write_flat_range(&header_flat, open, close + 1, indent);
                } else {
                    self.write_token(open, indent);
                    self.format_broken_items(params, open + 1, close, indent);
                    self.printer.break_to(indent);
                    self.write_token(close, indent);
                }
                self.write_token(colon, indent);
                self.format_clause_body(body, hi - 1, indent);
            }
            Ast::VarClause(_, body) => {
                self.write_token(lo, indent);
                let colon = lo + 1;
                self.write_token(colon, indent);
                self.format_clause_body(body, hi - 1, indent);
            }
            Ast::ListComp {
                binding,
                predicates,
            } => {
                let open = lo;
                let close = hi - 1;
                self.write_token(open, indent);
                let bind_indent = indent + INDENT;
                self.printer.break_to(bind_indent);
                self.format_node(binding, bind_indent, false);
                let br = self.range(binding.span);
                let for_idx = (br.1..close)
                    .find(|&i| self.tokens[i].ty == TokType::For)
                    .unwrap_or(br.1);
                self.printer.break_to(bind_indent);
                self.write_token(for_idx, bind_indent);
                let pred_indent = indent + 2 * INDENT;
                for (i, p) in predicates.iter().enumerate() {
                    if i > 0 {
                        let first = self.range(p.span).0;
                        if self.needs_boundary_comma(first) {
                            self.printer.append(",");
                        }
                    }
                    self.printer.break_to(pred_indent);
                    self.format_node(p, pred_indent, false);
                }
                self.printer.break_to(indent);
                self.write_token(close, indent);
            }
            Ast::SetComp {
                binding,
                predicates,
            } => {
                let open = lo;
                let close = hi - 1;
                self.write_token(open, indent);
                let bind_indent = indent + INDENT;
                self.printer.break_to(bind_indent);
                self.format_node(binding, bind_indent, false);
                let br = self.range(binding.span);
                let for_idx = (br.1..close)
                    .find(|&i| self.tokens[i].ty == TokType::For)
                    .unwrap_or(br.1);
                self.printer.break_to(bind_indent);
                self.write_token(for_idx, bind_indent);
                let pred_indent = indent + 2 * INDENT;
                for (i, p) in predicates.iter().enumerate() {
                    if i > 0 {
                        let first = self.range(p.span).0;
                        if self.needs_boundary_comma(first) {
                            self.printer.append(",");
                        }
                    }
                    self.printer.break_to(pred_indent);
                    self.format_node(p, pred_indent, false);
                }
                self.printer.break_to(indent);
                self.write_token(close, indent);
            }
            Ast::MapComp {
                key,
                value,
                predicates,
            } => {
                let open = lo;
                let close = hi - 1;
                self.write_token(open, indent);
                let bind_indent = indent + INDENT;
                self.printer.break_to(bind_indent);
                self.format_node(key, bind_indent, false);
                let kr = self.range(key.span);
                let vr = self.range(value.span);
                let arrow = (kr.1..vr.0)
                    .find(|&i| self.tokens[i].ty == TokType::FatArrow)
                    .unwrap_or(kr.1);
                self.printer.write_text(" ", bind_indent);
                self.write_token(arrow, bind_indent);
                self.printer.write_text(" ", bind_indent);
                self.format_node(value, bind_indent, false);
                let for_idx = (vr.1..close)
                    .find(|&i| self.tokens[i].ty == TokType::For)
                    .unwrap_or(vr.1);
                self.printer.break_to(bind_indent);
                self.write_token(for_idx, bind_indent);
                let pred_indent = indent + 2 * INDENT;
                for (i, p) in predicates.iter().enumerate() {
                    if i > 0 {
                        let first = self.range(p.span).0;
                        if self.needs_boundary_comma(first) {
                            self.printer.append(",");
                        }
                    }
                    self.printer.break_to(pred_indent);
                    self.format_node(p, pred_indent, false);
                }
                self.printer.break_to(indent);
                self.write_token(close, indent);
            }
            Ast::BinaryOp { .. } => self.format_binary_broken(node, indent),
            Ast::PrefixOp { operand, .. } => {
                self.write_token(lo, indent);
                self.format_node(operand, indent, false);
            }
            Ast::TryAnd { blocks } => {
                self.format_try_broken(lo, hi, blocks, None, indent);
            }
            Ast::TryThenElse {
                try_block,
                then_block,
                else_block,
            } => {
                let (arms, final_else) =
                    flatten_try_chain(try_block, then_block, else_block.as_deref());
                self.format_try_chain_broken(lo, hi, &arms, final_else, indent);
            }
        }
    }

    /// The all-composite hug (ADR-0241): a breaking call whose arguments are
    /// all delimited composites hugs every boundary. Each child's opener
    /// follows the preceding delimiter on the same line, each child's closer
    /// shares the line with the following comma or the call's closer, and
    /// each child lays itself out by its own rules (flat-first). An atom, a
    /// clause/try literal, or an attached comment disables the hug.
    fn box_hugs_all_composites(&self, items: &[Spanned<Ast>], open: usize, close: usize) -> bool {
        if items.len() < 2 {
            return false;
        }
        if !items
            .iter()
            .all(|item| matches!(&item.node, Ast::Box { .. } | Ast::List(_) | Ast::Map(_)))
        {
            return false;
        }
        // A comment attached to any argument (or to the call's delimiters)
        // disables the hug so its attachment line stays clear.
        if self.trailing[open].is_some() || !self.leading[close].is_empty() {
            return false;
        }
        for item in items {
            let (lo, hi) = self.range(item.span);
            if lo >= hi {
                return false;
            }
            if !self.leading[lo].is_empty() || self.trailing[hi - 1].is_some() {
                return false;
            }
        }
        true
    }

    /// The sole-argument hug (ADR-0235 decision 5, ADR-0236 decision 4): a
    /// broken call whose sole argument is a delimited composite that itself
    /// must break keeps the child's opener on the call's line and closes both
    /// delimiters together — `db.doc([` ... `])`, the corpus's own shape. A
    /// child that would render flat on its own line is laid out normally
    /// instead.
    fn box_hugs_child(&mut self, items: &[Spanned<Ast>], indent: usize) -> bool {
        if items.len() != 1 {
            return false;
        }
        let child = &items[0];
        if !matches!(&child.node, Ast::Box { .. } | Ast::List(_) | Ast::Map(_)) {
            return false;
        }
        let (lo, hi) = self.range(child.span);
        if lo < self.leading.len() && !self.leading[lo].is_empty() {
            return false;
        }
        let flat = self.flat_of(child);
        let fits_own_line =
            self.can_flat_range(lo, hi) && indent + INDENT + flat.chars().count() <= WIDTH;
        !fits_own_line
    }

    fn format_broken_items(
        &mut self,
        items: &[Spanned<Ast>],
        _inner_lo: usize,
        _close: usize,
        indent: usize,
    ) {
        let item_indent = indent + INDENT;
        for (i, item) in items.iter().enumerate() {
            let first = self.range(item.span).0;
            if i > 0 && self.needs_boundary_comma(first) {
                self.printer.append(",");
            }
            self.printer.break_to(item_indent);
            self.format_node(item, item_indent, false);
        }
    }

    fn format_map_item(&mut self, item: &Spanned<MapItem>, indent: usize) {
        match &item.node {
            MapItem::Bare(k) => self.format_node(k, indent, false),
            MapItem::Pair { key, value } => {
                let (lo, hi) = self.range(item.span);
                self.emit_leading(lo, indent);
                let flat = self.flat_map_item(item);
                let col = self.printer.col();
                if self.can_flat_range(lo, hi) && col + flat.chars().count() <= WIDTH {
                    self.write_flat(&flat, indent);
                    return;
                }
                let kr = self.range(key.span);
                let vr = self.range(value.span);
                self.format_node(key, indent, false);
                let arrow = (kr.1..vr.0)
                    .find(|&i| self.tokens[i].ty == TokType::FatArrow)
                    .unwrap_or(kr.1);
                self.printer.write_text(" ", indent);
                self.write_token(arrow, indent);
                self.printer.write_text(" ", indent);
                self.format_node(value, indent, false);
            }
        }
    }

    fn format_call_header(
        &mut self,
        head: usize,
        open: usize,
        close: usize,
        params: &[Spanned<Ast>],
        indent: usize,
    ) {
        let flat = {
            let raw = self.tok_raw(head).to_string();
            let p: Vec<String> = params.iter().map(|i| self.flat_of(i)).collect();
            format!("{}({})", raw, p.join(", "))
        };
        let col = self.printer.col();
        if self.can_flat_range(head, close + 1) && col + flat.chars().count() <= WIDTH {
            self.write_flat_range(&flat, head, close + 1, indent);
            return;
        }
        self.write_token(head, indent);
        self.write_token(open, indent);
        self.format_broken_items(params, open + 1, close, indent);
        self.printer.break_to(indent);
        self.write_token(close, indent);
    }

    fn format_clause_body(&mut self, body: &[Spanned<Ast>], end_idx: usize, indent: usize) {
        let body_indent = indent + INDENT;
        for (i, stmt) in body.iter().enumerate() {
            let first = self.range(stmt.span).0;
            if i > 0 && self.needs_boundary_comma(first) {
                self.printer.append(",");
            }
            self.printer.break_to(body_indent);
            if self.gap_blank_before.get(first).copied().unwrap_or(false) {
                // Preserve author blank lines inside clause bodies (capped).
                self.printer.ensure_blank();
                self.printer.break_to(body_indent);
            }
            self.format_node(stmt, body_indent, false);
        }
        self.printer.break_to(indent);
        if self.gap_blank_before.get(end_idx).copied().unwrap_or(false) {
            self.printer.ensure_blank();
            self.printer.break_to(indent);
        }
        self.write_token(end_idx, indent);
    }

    fn format_stray_block(&mut self, body: &[Spanned<Ast>], body_indent: usize, indent: usize) {
        let _ = indent;
        for (i, stmt) in body.iter().enumerate() {
            let first = self.range(stmt.span).0;
            if i > 0 && self.needs_boundary_comma(first) {
                self.printer.append(",");
            }
            self.printer.break_to(body_indent);
            if self.gap_blank_before.get(first).copied().unwrap_or(false) {
                self.printer.ensure_blank();
                self.printer.break_to(body_indent);
            }
            self.format_node(stmt, body_indent, false);
        }
    }

    fn token_in_spans(&self, idx: usize, spans: &[(usize, usize)]) -> bool {
        spans.iter().any(|&(lo, hi)| idx >= lo && idx < hi)
    }

    fn find_keyword(
        &self,
        idx: usize,
        ty: TokType,
        lo: usize,
        hi: usize,
        child_spans: &[(usize, usize)],
    ) -> Option<usize> {
        for i in idx..hi {
            if self.tokens[i].ty == ty && i >= lo && !self.token_in_spans(i, child_spans) {
                return Some(i);
            }
        }
        None
    }

    fn block_bounds(&self, block: &[Spanned<Ast>]) -> Option<(usize, usize)> {
        let first = block.first()?;
        let last = block.last()?;
        Some((self.range(first.span).0, self.range(last.span).1))
    }

    fn emit_skipped_leading(&mut self, skipped: &[usize], indent: usize) {
        for &idx in skipped {
            self.emit_leading(idx, indent);
        }
    }

    fn write_skipped_trailing(&mut self, skipped: &[usize], indent: usize, follow_indent: usize) {
        for &idx in skipped {
            if let Some(c) = self.trailing[idx].clone() {
                if !self.printer.line_comment && self.printer.line_open {
                    self.printer.write_text(" ", indent);
                    self.printer.write_text(&c, indent);
                } else {
                    self.printer.break_to(follow_indent);
                    self.printer.write_text(&c, follow_indent);
                }
                self.printer.line_comment = true;
            }
        }
    }

    /// Emit a canonical chain keyword that has no source token (the `or` that
    /// replaces a nested `else try` boundary, or a keyword whose source
    /// spelling was dropped), re-homing the comments attached to the dropped
    /// tokens around it (ADR-0235 attachment, ADR-0245 canonicalization).
    fn write_synthesized_keyword(&mut self, text: &str, skipped: &[usize], indent: usize) {
        self.emit_skipped_leading(skipped, indent);
        self.printer.break_to(indent);
        self.printer.write_text(text, indent);
        // Any trailing comment beyond the first lands on the next body line
        // (one level deeper), matching where a re-attached forward comment
        // prints on the next format pass.
        self.write_skipped_trailing(skipped, indent, indent + INDENT);
    }

    /// Write an original keyword token while re-homing comments attached to
    /// dropped sibling tokens that surrounded it.
    fn write_keyword_with_skipped(
        &mut self,
        idx: usize,
        skipped_before: &[usize],
        skipped_after: &[usize],
        indent: usize,
    ) {
        self.emit_skipped_leading(skipped_before, indent);
        self.write_token(idx, indent);
        self.write_skipped_trailing(skipped_before, indent, indent + INDENT);
        self.emit_skipped_leading(skipped_after, indent);
        self.write_skipped_trailing(skipped_after, indent, indent + INDENT);
    }

    /// Render a canonical try/then/or/else chain, flattened from any nested
    /// single-`TryThenElse` else branches (ADR-0245(4)), keyword-anchored at
    /// `indent` with bodies one level deeper.
    fn format_try_chain_broken(
        &mut self,
        lo: usize,
        hi: usize,
        arms: &[(&[Spanned<Ast>], &[Spanned<Ast>])],
        final_else: Option<&[Spanned<Ast>]>,
        indent: usize,
    ) {
        let body_indent = indent + INDENT;
        self.printer.break_to(indent);
        self.write_token(lo, indent);
        for (i, (try_block, then_block)) in arms.iter().enumerate() {
            self.format_stray_block(try_block, body_indent, indent);
            let try_end = self
                .block_bounds(try_block)
                .map(|(_, e)| e)
                .unwrap_or(lo + 1);
            let then_start = self
                .block_bounds(then_block)
                .map(|(s, _)| s)
                .unwrap_or(hi - 1);
            let gap: Vec<usize> = (try_end..then_start).collect();
            let then_idx = gap
                .iter()
                .copied()
                .find(|&j| self.tokens[j].ty == TokType::Then);
            self.printer.break_to(indent);
            if let Some(ti) = then_idx {
                let before: Vec<usize> = gap.iter().copied().filter(|&j| j < ti).collect();
                let after: Vec<usize> = gap.iter().copied().filter(|&j| j > ti).collect();
                self.write_keyword_with_skipped(ti, &before, &after, indent);
            } else {
                self.write_synthesized_keyword("then", &gap, indent);
            }
            self.format_stray_block(then_block, body_indent, indent);
            let then_end = self
                .block_bounds(then_block)
                .map(|(_, e)| e)
                .unwrap_or(then_start);
            if let Some((next_try, _)) = arms.get(i + 1) {
                let next_start = self
                    .block_bounds(next_try)
                    .map(|(s, _)| s)
                    .unwrap_or(hi - 1);
                let gap: Vec<usize> = (then_end..next_start).collect();
                self.printer.break_to(indent);
                if let Some(oi) = gap
                    .iter()
                    .copied()
                    .find(|&j| self.tokens[j].ty == TokType::Or)
                {
                    let before: Vec<usize> = gap.iter().copied().filter(|&j| j < oi).collect();
                    let after: Vec<usize> = gap.iter().copied().filter(|&j| j > oi).collect();
                    self.write_keyword_with_skipped(oi, &before, &after, indent);
                } else {
                    self.write_synthesized_keyword("or", &gap, indent);
                }
            } else if let Some(eb) = final_else {
                let else_start = self.block_bounds(eb).map(|(s, _)| s).unwrap_or(hi - 1);
                let gap: Vec<usize> = (then_end..else_start).collect();
                self.printer.break_to(indent);
                if let Some(ei) = gap
                    .iter()
                    .copied()
                    .find(|&j| self.tokens[j].ty == TokType::Else)
                {
                    let before: Vec<usize> = gap.iter().copied().filter(|&j| j < ei).collect();
                    let after: Vec<usize> = gap.iter().copied().filter(|&j| j > ei).collect();
                    self.write_keyword_with_skipped(ei, &before, &after, indent);
                } else {
                    self.write_synthesized_keyword("else", &gap, indent);
                }
                self.format_stray_block(eb, body_indent, indent);
                let eb_end = self.block_bounds(eb).map(|(_, e)| e).unwrap_or(else_start);
                let skipped: Vec<usize> = (eb_end..hi - 1).collect();
                self.printer.break_to(indent);
                self.write_keyword_with_skipped(hi - 1, &skipped, &[], indent);
            } else {
                let skipped: Vec<usize> = (then_end..hi - 1).collect();
                self.printer.break_to(indent);
                self.write_keyword_with_skipped(hi - 1, &skipped, &[], indent);
            }
        }
    }

    fn format_try_broken(
        &mut self,
        lo: usize,
        hi: usize,
        try_blocks: &[Vec<Spanned<Ast>>],
        then_else: Option<(&[Spanned<Ast>], Option<&[Spanned<Ast>]>)>,
        indent: usize,
    ) {
        let body_indent = indent + INDENT;
        self.write_token(lo, indent);

        if let Some((then_block, else_block)) = then_else {
            let try_block = &try_blocks[0];
            let mut child_spans: Vec<(usize, usize)> = Vec::new();
            for s in try_block.iter().chain(then_block.iter()) {
                child_spans.push(self.range(s.span));
            }
            if let Some(eb) = else_block {
                for s in eb.iter() {
                    child_spans.push(self.range(s.span));
                }
            }
            let then_idx = self
                .find_keyword(lo + 1, TokType::Then, lo, hi, &child_spans)
                .unwrap_or(hi - 1);
            self.format_stray_block(try_block, body_indent, indent);
            self.printer.break_to(indent);
            self.write_token(then_idx, indent);
            self.format_stray_block(then_block, body_indent, indent);
            if let Some(eb) = else_block {
                let else_idx = self
                    .find_keyword(then_idx + 1, TokType::Else, lo, hi, &child_spans)
                    .unwrap_or(hi - 1);
                self.printer.break_to(indent);
                self.write_token(else_idx, indent);
                self.format_stray_block(eb, body_indent, indent);
            }
            self.printer.break_to(indent);
            self.write_token(hi - 1, indent);
        } else {
            // TryAnd: two blocks separated by `and`.
            let first = &try_blocks[0];
            let second = &try_blocks[1];
            let mut child_spans: Vec<(usize, usize)> = Vec::new();
            for s in first.iter().chain(second.iter()) {
                child_spans.push(self.range(s.span));
            }
            let and_idx = self
                .find_keyword(lo + 1, TokType::And, lo, hi, &child_spans)
                .unwrap_or(hi - 1);
            self.format_stray_block(first, body_indent, indent);
            self.printer.break_to(indent);
            self.write_token(and_idx, indent);
            self.format_stray_block(second, body_indent, indent);
            self.printer.break_to(indent);
            self.write_token(hi - 1, indent);
        }
    }

    /// Flatten a left-associative same-precedence binary chain into operands
    /// with the operator token preceding each subsequent operand.
    fn collect_chain<'n>(
        &self,
        node: &'n Spanned<Ast>,
        out: &mut Vec<(&'n Spanned<Ast>, Option<usize>)>,
    ) {
        if let Ast::BinaryOp { op, lhs, rhs } = &node.node {
            let prec = op_precedence(op);
            let lhs_flat = self
                .strip_parens(self.range(lhs.span).0, self.range(lhs.span).1)
                .2
                == 0;
            if lhs_flat
                && matches!(&lhs.node, Ast::BinaryOp { op: lop, .. } if op_precedence(lop) == prec)
            {
                self.collect_chain(lhs, out);
            } else {
                out.push((lhs, None));
            }
            let lh = self.range(lhs.span).1;
            let rlo = self.range(rhs.span).0;
            let op_idx = (lh..rlo)
                .find(|&i| self.tokens[i].ty == TokType::Operator)
                .unwrap_or(lh);
            out.push((rhs, Some(op_idx)));
        } else {
            out.push((node, None));
        }
    }

    fn format_binary_broken(&mut self, node: &Spanned<Ast>, indent: usize) {
        let mut chain: Vec<(&Spanned<Ast>, Option<usize>)> = Vec::new();
        self.collect_chain(node, &mut chain);
        if chain.is_empty() {
            return;
        }
        if chain.len() == 1 {
            self.format_node(chain[0].0, indent, false);
            return;
        }
        // A single-operator binary whose right-hand side is a breakable
        // composite hugs the prefix: `x = foo(` / `x == foo(` keeps the
        // head and operator on the line and lets the composite break
        // internally (the corpus idiom). Longer chains, and atom operands,
        // take the leading-operator break below.
        if chain.len() == 2 {
            if let Ast::BinaryOp { op, lhs, rhs } = &node.node {
                if is_breakable_composite(rhs) {
                    self.format_node(lhs, indent, false);
                    let op_idx = chain[1].1;
                    if let Some(oi) = op_idx {
                        self.printer.write_text(" ", indent);
                        self.write_token(oi, indent);
                        self.printer.write_text(" ", indent);
                    } else {
                        self.printer.write_text(&format!(" {op} "), indent);
                    }
                    self.format_node(rhs, indent, false);
                    return;
                }
            }
        }
        self.format_node(chain[0].0, indent, false);
        for (operand, op_idx) in chain.into_iter().skip(1) {
            self.printer.break_to(indent);
            if let Some(oi) = op_idx {
                self.write_token(oi, indent);
                self.printer.write_text(" ", indent);
            }
            self.format_node(operand, indent, false);
        }
    }
}

/// Linearize a try/then chain: every else block that is exactly one
/// `TryThenElse` flattens into an `or` arm, recursively (ADR-0245(4)). Returns
/// the arms in order plus the remaining terminal else block (if any).
fn flatten_try_chain<'n>(
    try_block: &'n [Spanned<Ast>],
    then_block: &'n [Spanned<Ast>],
    else_block: Option<&'n [Spanned<Ast>]>,
) -> (
    Vec<(&'n [Spanned<Ast>], &'n [Spanned<Ast>])>,
    Option<&'n [Spanned<Ast>]>,
) {
    let mut arms = vec![(try_block, then_block)];
    let mut terminal = else_block;
    while let Some(block) = terminal {
        if block.len() != 1 {
            break;
        }
        if let Ast::TryThenElse {
            try_block: tb,
            then_block: nb,
            else_block: eb,
        } = &block[0].node
        {
            arms.push((tb.as_slice(), nb.as_slice()));
            terminal = eb.as_deref();
        } else {
            break;
        }
    }
    (arms, terminal)
}

fn op_precedence(op: &str) -> u8 {
    match op {
        "*" | "/" => 3,
        "+" | "-" => 2,
        "=" | "==" | "!=" | "<" | ">" | "<=" | ">=" => 1,
        _ => 0,
    }
}

fn is_entry_box(node: &Spanned<Ast>) -> bool {
    matches!(&node.node, Ast::Box { items, .. } if !items.is_empty())
}

fn is_breakable_composite(node: &Spanned<Ast>) -> bool {
    matches!(
        &node.node,
        Ast::Box { .. }
            | Ast::List(_)
            | Ast::Map(_)
            | Ast::BoxClause(..)
            | Ast::ListClause(..)
            | Ast::VarClause(..)
            | Ast::ListComp { .. }
            | Ast::SetComp { .. }
            | Ast::MapComp { .. }
            | Ast::BinaryOp { .. }
            | Ast::TryAnd { .. }
            | Ast::TryThenElse { .. }
    )
}

fn is_clause_attr(node: &Spanned<Ast>) -> bool {
    matches!(
        &node.node,
        Ast::BoxClause(..) | Ast::ListClause(..) | Ast::VarClause(..)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_top;

    fn ast_key(node: &Ast) -> String {
        match node {
            Ast::Int(i) => format!("I({i})"),
            Ast::Float(f) => format!("F({:016x})", f.to_bits()),
            Ast::Str(s) => format!("S({s:?})"),
            Ast::Bytes(b) => format!("B({b:?})"),
            Ast::Ident(s) => format!("N({s:?})"),
            Ast::List(items) => format!(
                "L[{}]",
                items
                    .iter()
                    .map(|i| ast_key(&i.node))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            Ast::Map(items) => format!(
                "M[{}]",
                items
                    .iter()
                    .map(|i| match &i.node {
                        MapItem::Bare(k) => format!("b:{}", ast_key(&k.node)),
                        MapItem::Pair { key, value } => {
                            format!("p:{}:{}", ast_key(&key.node), ast_key(&value.node))
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            Ast::Box { head, items } => format!(
                "X({head:?},{})",
                items
                    .iter()
                    .map(|i| ast_key(&i.node))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            Ast::ListClause(params, body) => format!(
                "LC({},{})",
                params
                    .iter()
                    .map(|i| ast_key(&i.node))
                    .collect::<Vec<_>>()
                    .join(","),
                body.iter()
                    .map(|i| ast_key(&i.node))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            Ast::BoxClause(head, params, body) => format!(
                "BC({head:?},{},{})",
                params
                    .iter()
                    .map(|i| ast_key(&i.node))
                    .collect::<Vec<_>>()
                    .join(","),
                body.iter()
                    .map(|i| ast_key(&i.node))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            Ast::VarClause(head, body) => format!(
                "VC({head:?},{})",
                body.iter()
                    .map(|i| ast_key(&i.node))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            Ast::BinaryOp { op, lhs, rhs } => {
                format!("BO({op},{},{})", ast_key(&lhs.node), ast_key(&rhs.node))
            }
            Ast::PrefixOp { op, operand } => {
                format!("PO({op},{})", ast_key(&operand.node))
            }
            Ast::ListComp {
                binding,
                predicates,
            } => format!(
                "LCP({},{})",
                ast_key(&binding.node),
                predicates
                    .iter()
                    .map(|i| ast_key(&i.node))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            Ast::SetComp {
                binding,
                predicates,
            } => format!(
                "SCP({},{})",
                ast_key(&binding.node),
                predicates
                    .iter()
                    .map(|i| ast_key(&i.node))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            Ast::MapComp {
                key,
                value,
                predicates,
            } => format!(
                "MCP({},{},{})",
                ast_key(&key.node),
                ast_key(&value.node),
                predicates
                    .iter()
                    .map(|i| ast_key(&i.node))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            Ast::TryAnd { blocks } => format!(
                "TA({})",
                blocks
                    .iter()
                    .map(|b| b
                        .iter()
                        .map(|i| ast_key(&i.node))
                        .collect::<Vec<_>>()
                        .join(","))
                    .collect::<Vec<_>>()
                    .join(";")
            ),
            Ast::TryThenElse {
                try_block,
                then_block,
                else_block,
            } => format!(
                "TT({},{},{})",
                try_block
                    .iter()
                    .map(|i| ast_key(&i.node))
                    .collect::<Vec<_>>()
                    .join(","),
                then_block
                    .iter()
                    .map(|i| ast_key(&i.node))
                    .collect::<Vec<_>>()
                    .join(","),
                else_block
                    .as_ref()
                    .map(|b| b
                        .iter()
                        .map(|i| ast_key(&i.node))
                        .collect::<Vec<_>>()
                        .join(","))
                    .unwrap_or_default()
            ),
        }
    }

    fn top_key(src: &str) -> String {
        let items = parse_top(src).unwrap_or_else(|e| panic!("parse failed: {e:?}"));
        items
            .iter()
            .map(|i| ast_key(&i.node))
            .collect::<Vec<_>>()
            .join("|")
    }

    fn code_tokens(src: &str) -> Vec<String> {
        lex(src)
            .unwrap()
            .into_iter()
            .filter(|t| t.ty != TokType::Separator)
            .map(|t| src[t.span.start..t.span.end].to_string())
            .collect()
    }

    fn check_source(name: &str, src: &str) {
        let formatted = format_source(src).unwrap_or_else(|e| panic!("{name}: format failed: {e}"));
        assert_eq!(
            code_tokens(src),
            code_tokens(&formatted),
            "{name}: code tokens changed"
        );
        assert_eq!(
            top_key(src),
            top_key(&formatted),
            "{name}: parse value changed\n--- formatted ---\n{formatted}"
        );
        assert_eq!(
            format_source(&formatted).unwrap_or_else(|e| panic!("{name}: reformat failed: {e}")),
            formatted,
            "{name}: formatting is not idempotent"
        );
    }

    fn corpus() -> Vec<(String, String)> {
        let root = env!("CARGO_MANIFEST_DIR");
        let mut out = Vec::new();
        for file in ["core.mnt", "db.mnt", "media.mnt", "repl.mnt", "ui.mnt"] {
            let p = format!("{root}/mnt/stdlib/{file}");
            out.push((p.clone(), std::fs::read_to_string(&p).unwrap()));
        }
        for rel in [
            "mnt/demo.mnt",
            "src/test_fixtures.mnt",
            "src/formatter_fixtures.mnt",
        ] {
            let p = format!("{root}/{rel}");
            out.push((p.clone(), std::fs::read_to_string(&p).unwrap()));
        }
        out
    }

    #[test]
    fn formats_small_cases_idempotently() {
        for src in [
            "foo(a, b)",
            "foo(a, b, // trail\n c)",
            "// header\nfoo(a)\n",
            "foo(\n// before close\n)\n",
            "a = foo(bar, baz)\n",
            "a + b + c = d\n",
        ] {
            check_source("small", src);
        }
    }

    #[test]
    fn synthetic_fixture_layout_rules() {
        let root = env!("CARGO_MANIFEST_DIR");
        let src = std::fs::read_to_string(format!("{root}/src/formatter_fixtures.mnt"))
            .expect("fixture source readable");
        check_source("formatter_fixtures.mnt", &src);
        let out = format_source(&src).expect("fixture formats");

        // Blank-line cap: never two consecutive blank lines.
        assert!(!out.contains("\n\n\n"), "blank lines not capped:\n{out}");
        // Exactly one LF at EOF.
        assert!(out.ends_with('\n') && !out.ends_with("\n\n"));
        // Forward attachment with re-indented first line and verbatim
        // continuation, plus file-top header/Refs bands.
        assert!(out.contains("// Refs: adr/0235-source-formatter.md (ADR-0235)\n//   continuation comments stay verbatim\nentry.head(\n"));
        // Same-line trailing comment stays on the token's line.
        assert!(out.contains(
            "db.id(\"00000000-0000-0000-0000-000000000001\") // trailing comment on an attr\n"
        ));
        assert!(out.contains("two // trailing inside a call\n"));
        // Dangling comment before a closer prints just above it at its indent.
        assert!(
            out.contains("            // dangling comment before the list closer\n            ]\n")
        );
        assert!(
            out.contains("    // before end comment attaches to the enclosing block\n    end\n")
        );
        // The hug: db.doc([ ... ]) keeps both openers/closers together.
        assert!(out.contains("    db.doc([\n        text.para([\n"));
        // ADR-0241: a breaking all-composite call hugs every boundary and
        // carries the shared-line comma: mixed flat/broken children.
        assert!(out.contains("        layout = ui.section({\n"));
        assert!(out.contains("        }, [cancel_sec, create_sec])\n"));
        assert!(out.contains("        }, [one_two_three_four_five_six_seven_eight_nine_ten"));
        // Nested constructor trees compose recursively under the hug.
        assert!(out.contains(
            "        }, [\n            ui.rect({ui.rect.position() => point(0.0, 0.0), ui.rect.size() => size(80.0, 40.0)}, [\n                label\n            ])\n        ])\n"
        ));
        // Fallback: an atom among the arguments stays one-per-line.
        assert!(out.contains(
            "        atom_fallback = ui.section(\n            {ui.section.position() => point(0.0, 0.0), ui.section.size() => size(240.0, 120.0)}\n            cancel_sec\n        )\n"
        ));
        // Fallback: a clause literal is never hugged.
        assert!(out.contains(
            "        clause_fallback = ui.section(\n            [props_one, props_two, props_three]:: body_call_one, body_call_two end\n"
        ));
        // Fallback: an attached comment disables the hug call-wide.
        assert!(
            out.contains("        comment_fallback = ui.section(\n            // props comment\n")
        );
        assert!(out.contains(
            "            {ui.section.position() => point(0.0, 0.0), ui.section.size() => size(240.0, 120.0)}\n            [kids]\n        )\n"
        ));
        // Broken groups are comma-free: db.doc string run, map pairs, list items.
        assert!(out.contains(
            "            \"A db.doc run whose strings ride one per line after formatting, without boundary commas\"\n            \".\"\n"
        ));
        assert!(out.contains(
            "                key_one => value_one\n                key_two => value_two\n"
        ));
        assert!(out.contains("        list = [\n            item_one\n            item_two\n"));
        // Leading-operator breaks for an over-wide infix chain.
        assert!(out.contains("            alpha\n            + beta\n            + gamma\n"));
        // Overflow classes stay atomic (lines exceed the column limit).
        assert!(out.lines().any(
            |l| l.len() > WIDTH && l.trim_start().starts_with("\"a string literal long enough")
        ));
        assert!(
            out.lines()
                .any(|l| l.len() > WIDTH && l.trim_start().starts_with("$000102"))
        );
        assert!(
            out.lines()
                .any(|l| l.len() > WIDTH && l.trim_start().starts_with("`a-stropped-name"))
        );
        // A broken item starting with an infix operator keeps the hard
        // separator comma (value-equality safety valve).
        assert!(out.contains("            fifth_long_element_name,\n            -1\n"));
        // Entry head is the operator token itself.
        assert!(out.contains("+(\n    sum\n    a\n    b\n)\n"));
        // ADR-0245: canonical flat chains, keyword-anchored broken chains
        // with comments around arm boundaries, else-less chains, and the
        // nested-non-single else staying nested.
        assert!(out.contains("        try a then b or c then d else e end\n"));
        assert!(out.contains("        try a then b or c then d end\n"));
        assert!(out.contains("            // comment before or\n"));
        assert!(out.contains("        or // trailing comment on or\n"));
        assert!(out.contains("        // comment before else\n        else\n"));
        assert!(out.contains("            extra_item_one()\n            try still_nested(one) then still_nested_two(two) end\n"));
        assert!(out.contains("            first_long_predicate_name_that_forces_the_try_and_block_to_break(one)\n        and\n"));
        // Trailing EOF comment is preserved.
        assert!(out.trim_end().ends_with("// trailing EOF comment"));
    }

    #[test]
    fn try_or_chain_canonicalizes_nested_and_preserves_comments() {
        // ADR-0245(4): a single-TryThenElse else branch flattens recursively
        // into `or` arms; the nested spelling is legal but non-canonical.
        let flat = |src: &str| format_source(src).unwrap_or_else(|e| panic!("{src}: {e}"));
        assert_eq!(
            flat("try a then b or c then d else e end"),
            "try a then b or c then d else e end\n"
        );
        assert_eq!(
            flat("try a then b else try c then d else e end end"),
            "try a then b or c then d else e end\n"
        );
        assert_eq!(
            flat("try a then b or c then d or e then f end"),
            "try a then b or c then d or e then f end\n"
        );
        assert_eq!(
            flat("try a then b else try c then d or e then f end end"),
            "try a then b or c then d or e then f end\n"
        );
        // Value equality (parse_top key) and idempotence for the nested
        // canonicalization; token equality is intentionally not preserved
        // when the canonical spelling drops nested `else`/`try`/`end`.
        let nested = "try a then b else try c then d else e end end";
        let formatted = flat(nested);
        assert_eq!(top_key(nested), top_key(&formatted), "nested value changed");
        assert_eq!(flat(&formatted), formatted, "not idempotent");

        // Comments around arm boundaries survive canonicalization.
        let commented = "try a then b else // outer sideways\n // before inner try\n try c then d else e end end";
        let once = flat(commented);
        assert_eq!(
            flat(&once),
            once,
            "comment canonicalization not idempotent:\n{once}"
        );
        assert!(once.contains("// outer sideways"));
        assert!(once.contains("// before inner try"));

        // An else with extra items plus a try stays nested (not flattened).
        let mixed = flat("try a then b else extra() try c then d end end");
        assert!(mixed.contains("else"));
        assert!(mixed.contains("extra()"));
        assert!(mixed.contains("try c then d end"));
        assert_eq!(
            top_key("try a then b else extra() try c then d end end"),
            top_key(&mixed)
        );
        assert_eq!(flat(&mixed), mixed);
    }

    #[test]
    fn gate_over_corpus_value_equality_and_idempotence() {
        for (name, src) in corpus() {
            check_source(&name, &src);
        }
    }

    #[test]
    fn rejects_invalid_source() {
        assert!(format_source("foo(").is_err());
        assert!(format_source("1.").is_err());
    }
}

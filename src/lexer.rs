//! Tokenizer for the Mentaculus concrete syntax (sketch — language.md, open question #2).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

/// One line comment in a separator gap: its byte span (the `//` through the
/// byte before the line terminator) and verbatim text. ADR-0235 decision 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub span: Span,
    pub text: String,
}

/// Structured trivia for a separator run (ADR-0235 decision 1): the lexer's
/// separator-collapse loop records the gap's comments, newline count, and
/// comma count instead of discarding them. The parser still sees exactly one
/// `Separator` token per gap; only the formatter consumes this record.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Trivia {
    pub comments: Vec<Comment>,
    pub newlines: usize,
    pub commas: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokType {
    Int,
    Float,
    Str,
    /// `$`-prefixed hex bytes literal (ADR-0027); the raw slice is kept —
    /// case-folding and the pair decode happen at the parser.
    Bytes,
    Ident,
    Operator,
    /// `=>` — map-pair syntax (ADR-0005); not an operator, no prefix form.
    FatArrow,
    ColonColon,
    OpenParen,
    CloseParen,
    OpenBracket,
    CloseBracket,
    OpenBrace,
    CloseBrace,
    Separator,
    End,
    For,
    /// `try` — opens a control-construct block (ADR-0030(5)).
    Try,
    /// `then` — try/then/else mid-keyword.
    Then,
    /// `else` — try/then/else mid-keyword.
    Else,
    /// `and` — try/and conjunction mid-keyword.
    And,
    /// `or` — try/then chain arm mid-keyword (ADR-0245).
    Or,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tok {
    pub ty: TokType,
    /// Raw source slice for the token (Str content is *not* escape-decoded).
    pub text: String,
    pub span: Span,
    /// Structured separator trivia; non-empty only on `Separator` tokens.
    pub trivia: Trivia,
}

#[derive(Debug, Clone)]
pub struct LexError {
    pub span: Span,
    pub message: String,
    /// ADR-0063 decision 4: the failure is exhaustion — the input ran out
    /// where more could have continued it (an unterminated string or
    /// stropped ident at end of input), so a longer input could still parse.
    /// Everything else is invalid: no continuation can fix the prefix. The
    /// parser carries the same flag through `parse_top`'s error conversion;
    /// `string.parse` surfaces it as the incomplete-vs-invalid classification
    /// the REPL's enter decision consumes.
    pub incomplete: bool,
}

fn is_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}

fn is_ident_char(c: u8) -> bool {
    // snake_case + dotted namespaces only: `-` is an operator character,
    // never part of an identifier.
    c.is_ascii_alphanumeric() || c == b'.' || c == b'_'
}

fn is_separator_byte(c: u8) -> bool {
    c == b',' || c.is_ascii_whitespace()
}

/// The hard-keyword set (ADR-0030(5), amended to seven by ADR-0245): `end`,
/// `for`, `try`, `then`, `else`, `and`, `or`. No new hard keyword without a
/// notation ADR. A name in this set is unwritable as a bare identifier —
/// stropping (`` `try` ``) reaches it.
pub const KEYWORDS: [&str; 7] = ["end", "for", "try", "then", "else", "and", "or"];

/// True if `name` can be written as a bare identifier: full ident charset,
/// not a hard keyword, not a reserved numeric literal (`inf`/`nan` are
/// `Float` tokens, so a bare `inf` is not an ident). The printer's
/// stropping rule is the negation (ADR-0030(7)).
pub fn bare_ident_eligible(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || !is_ident_start(bytes[0]) || !bytes.iter().all(|&c| is_ident_char(c)) {
        return false;
    }
    !KEYWORDS.contains(&name) && name != "inf" && name != "nan"
}

/// Lex `src` into a token stream. Runs of whitespace/commas/comments collapse
/// into one `Separator` whose `trivia` records the gap structure (ADR-0235);
/// `//` line comments are skipped as parser input but retained as trivia.
pub fn lex(src: &str) -> Result<Vec<Tok>, LexError> {
    let s = src.as_bytes();
    let mut toks = Vec::new();
    let mut i = 0;
    let mut err: Option<LexError> = None;

    while i < s.len() {
        let c = s[i];
        if is_separator_byte(c) || (c == b'/' && i + 1 < s.len() && s[i + 1] == b'/') {
            // collapse the whole separator run (whitespace, commas, comments)
            // while recording its structure (comments, newline/comma counts)
            let start = i;
            let mut trivia = Trivia::default();
            while i < s.len() {
                if is_separator_byte(s[i]) {
                    if s[i] == b'\n' {
                        trivia.newlines += 1;
                    } else if s[i] == b',' {
                        trivia.commas += 1;
                    }
                    i += 1;
                } else if s[i] == b'/' && i + 1 < s.len() && s[i + 1] == b'/' {
                    let cstart = i;
                    while i < s.len() && s[i] != b'\n' {
                        i += 1;
                    }
                    trivia.comments.push(Comment {
                        span: Span {
                            start: cstart,
                            end: i,
                        },
                        text: src[cstart..i].to_string(),
                    });
                } else {
                    break;
                }
            }
            toks.push(Tok {
                ty: TokType::Separator,
                text: src[start..i].to_string(),
                span: Span { start, end: i },
                trivia,
            });
            continue;
        }
        if c == b'/' {
            // a lone `/` is the division operator
            toks.push(Tok {
                ty: TokType::Operator,
                text: "/".into(),
                span: Span {
                    start: i,
                    end: i + 1,
                },
                trivia: Trivia::default(),
            });
            i += 1;
            continue;
        }
        if c == b'`' {
            // ADR-0030(7): stropping — a backtick-quoted identifier, wide
            // grammar: a non-empty run of any characters except backtick and
            // newline between two backticks. The stropped text IS the name
            // (no escape syntax inside); it reaches names the bare charset
            // cannot write (keywords, `foo-bar`, operator symbols) and is
            // the printer's canonical form for non-bare-eligible names.
            let start = i;
            i += 1;
            let name_start = i;
            while i < s.len() && s[i] != b'`' && s[i] != b'\n' {
                i += 1;
            }
            if i >= s.len() {
                return Err(LexError {
                    span: Span { start, end: i },
                    message: "unterminated stropped identifier (no closing backtick)".into(),
                    incomplete: true,
                });
            }
            if s[i] != b'`' {
                return Err(LexError {
                    span: Span { start, end: i },
                    message:
                        "unterminated stropped identifier (newline before the closing backtick)"
                            .into(),
                    incomplete: false,
                });
            }
            if i == name_start {
                return Err(LexError {
                    span: Span { start, end: i + 1 },
                    message: "empty stropped identifier".into(),
                    incomplete: false,
                });
            }
            toks.push(Tok {
                ty: TokType::Ident,
                text: src[name_start..i].to_string(),
                span: Span { start, end: i + 1 },
                trivia: Trivia::default(),
            });
            i += 1;
            continue;
        }
        if is_ident_start(c) {
            let start = i;
            while i < s.len() && is_ident_char(s[i]) {
                i += 1;
            }
            let text = &src[start..i];
            let ty = match text {
                "end" => TokType::End,
                "for" => TokType::For,
                // ADR-0030(5): the control-construct block keywords —
                // `try` opens a block; `and`/`then`/`else` are its
                // mid-keywords, and `or` (ADR-0245) chains try/then arms.
                // Stropping reaches these names as ordinary idents.
                "try" => TokType::Try,
                "then" => TokType::Then,
                "else" => TokType::Else,
                "and" => TokType::And,
                "or" => TokType::Or,
                // ADR-0026(2): reserved numeric literals — TokType::Float so
                // unary minus folds (`-inf` is a literal, the `-2` fold) and
                // the parser's float path takes them (Rust's f64 parse
                // accepts both spellings). Longer ident-char runs stay
                // ordinary idents (`nan.foo` is a namespace, `infinity` a
                // variable).
                "inf" | "nan" => TokType::Float,
                _ => TokType::Ident,
            };
            toks.push(Tok {
                ty,
                text: text.to_string(),
                span: Span { start, end: i },
                trivia: Trivia::default(),
            });
            continue;
        }
        if c.is_ascii_digit() {
            // ADR-0030(3): `_` is a visual separator between two digits, in
            // ints and floats alike (`1_000`, `1_000.000_1`) — the bytes
            // literal's rule (ADR-0027) applied to numerics. A `_` with a
            // non-digit on either side (leading, trailing, adjacent to the
            // decimal point, doubled) is a lex error. Floats keep their
            // pre-existing shape: digits on both sides of the dot.
            let start = i;
            let mut err: Option<(usize, &'static str)> = None;
            let mut seen_dot = false;
            while i < s.len() {
                let ch = s[i];
                if ch.is_ascii_digit() {
                    i += 1;
                    continue;
                }
                if ch == b'_' {
                    let prev_digit = i > start && s[i - 1].is_ascii_digit();
                    let next_digit = s.get(i + 1).map(|c| c.is_ascii_digit()).unwrap_or(false);
                    if !(prev_digit && next_digit) {
                        err = Some((i, "`_` separator must be between two digits"));
                        break;
                    }
                    i += 1;
                    continue;
                }
                if ch == b'.' && !seen_dot {
                    let prev_digit = i > start && s[i - 1].is_ascii_digit();
                    let next_digit = s.get(i + 1).map(|c| c.is_ascii_digit()).unwrap_or(false);
                    if !(prev_digit && next_digit) {
                        err = Some((i, "malformed float literal"));
                        break;
                    }
                    seen_dot = true;
                    i += 1;
                    continue;
                }
                break;
            }
            if let Some((pos, message)) = err {
                return Err(LexError {
                    span: Span {
                        start: pos,
                        end: pos + 1,
                    },
                    message: message.into(),
                    incomplete: false,
                });
            }
            let text = &src[start..i];
            let is_float = text.contains('.');
            toks.push(Tok {
                ty: if is_float {
                    TokType::Float
                } else {
                    TokType::Int
                },
                text: text.to_string(),
                span: Span { start, end: i },
                trivia: Trivia::default(),
            });
            continue;
        }
        if c == b'$' {
            // ADR-0027: the `$`-prefixed hex bytes literal. `$` followed by a
            // hex digit begins the digit run; `_` is a visual separator,
            // accepted only between two hex digits. `$` followed by any other
            // non-ident character is the empty bytes literal (zero digits is
            // a valid even count — round-trip closure: the printer renders an
            // empty bytes value and the parser must take it back); an ident
            // character there (`$xyz`, `$_`) is an error, not a literal.
            let start = i;
            i += 1;
            if i < s.len() && s[i].is_ascii_hexdigit() {
                let mut digits = 1usize;
                let mut prev_hex = true;
                i += 1; // consume the first digit the condition just checked
                while i < s.len() {
                    let b = s[i];
                    if b.is_ascii_hexdigit() {
                        digits += 1;
                        prev_hex = true;
                        i += 1;
                    } else if b == b'_' {
                        if !prev_hex || !s.get(i + 1).is_some_and(|b| b.is_ascii_hexdigit()) {
                            return Err(LexError {
                                span: Span { start, end: i + 1 },
                                message: "misplaced `_` in bytes literal".into(),
                                incomplete: false,
                            });
                        }
                        prev_hex = false;
                        i += 1;
                    } else {
                        break;
                    }
                }
                // The run must stop at a non-ident character (else `$a9g4`
                // would silently lex as `$a9` plus the ident `g4`) and hold
                // an even number of hex digits (`$100` has no canonical
                // split; `$0100` says what it means).
                if (i < s.len() && is_ident_char(s[i])) || digits % 2 != 0 {
                    return Err(LexError {
                        span: Span { start, end: i },
                        message: "malformed bytes literal".into(),
                        incomplete: false,
                    });
                }
            } else if i < s.len() && is_ident_char(s[i]) {
                return Err(LexError {
                    span: Span { start, end: i + 1 },
                    message: "expected hex digit after `$`".into(),
                    incomplete: false,
                });
            }
            toks.push(Tok {
                ty: TokType::Bytes,
                text: src[start..i].to_string(),
                span: Span { start, end: i },
                trivia: Trivia::default(),
            });
            continue;
        }
        if c == b'"' {
            let start = i;
            i += 1;
            while i < s.len() && s[i] != b'"' {
                if s[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            if i >= s.len() {
                return Err(LexError {
                    span: Span {
                        start,
                        end: s.len(),
                    },
                    message: "unterminated string literal".into(),
                    incomplete: true,
                });
            }
            i += 1;
            toks.push(Tok {
                ty: TokType::Str,
                text: src[start..i].to_string(),
                span: Span { start, end: i },
                trivia: Trivia::default(),
            });
            continue;
        }
        let scan = &s[i..];
        let (ty, len) = match scan {
            [b':', b':', ..] => (TokType::ColonColon, 2),
            // `==` joins the two-char operators (ADR-0026(7)); maximal munch
            // puts the pair ahead of the single-char `=` arm below (and
            // shares only its first char with `=>`, whose arm is ordered
            // before the singles too).
            [b'<', b'=', ..] | [b'>', b'=', ..] | [b'!', b'=', ..] | [b'=', b'=', ..] => {
                (TokType::Operator, 2)
            }
            // `=>` must be tried before the single-char `=` operator
            // (maximal munch; shares no prefix with `>=`).
            [b'=', b'>', ..] => (TokType::FatArrow, 2),
            [b'(', ..] => (TokType::OpenParen, 1),
            [b')', ..] => (TokType::CloseParen, 1),
            [b'[', ..] => (TokType::OpenBracket, 1),
            [b']', ..] => (TokType::CloseBracket, 1),
            [b'{', ..] => (TokType::OpenBrace, 1),
            [b'}', ..] => (TokType::CloseBrace, 1),
            [b'=', ..]
            | [b'<', ..]
            | [b'>', ..]
            | [b'*', ..]
            | [b'+', ..]
            | [b'-', ..]
            | [b'@', ..] => (TokType::Operator, 1),
            _ => {
                let ch = src[i..].chars().next().unwrap();
                if err.is_none() {
                    err = Some(LexError {
                        span: Span {
                            start: i,
                            end: i + ch.len_utf8(),
                        },
                        message: format!("unexpected character {ch:?}"),
                        incomplete: false,
                    });
                }
                i += ch.len_utf8();
                continue;
            }
        };
        toks.push(Tok {
            ty,
            text: src[i..i + len].to_string(),
            span: Span {
                start: i,
                end: i + len,
            },
            trivia: Trivia::default(),
        });
        i += len;
    }

    match err {
        Some(e) => Err(e),
        None => Ok(toks),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn types(src: &str) -> Vec<TokType> {
        lex(src).unwrap().into_iter().map(|t| t.ty).collect()
    }

    fn texts(src: &str) -> Vec<String> {
        lex(src)
            .unwrap()
            .into_iter()
            .filter(|t| t.ty != TokType::Separator)
            .map(|t| t.text)
            .collect()
    }

    #[test]
    fn lexes_literals_and_dotted_idents() {
        assert_eq!(
            types("foo.bar(123, \"hi\", 1.5, _)"),
            vec![
                TokType::Ident,
                TokType::OpenParen,
                TokType::Int,
                TokType::Separator,
                TokType::Str,
                TokType::Separator,
                TokType::Float,
                TokType::Separator,
                TokType::Ident,
                TokType::CloseParen,
            ]
        );
        assert_eq!(texts("baz.quux()"), vec!["baz.quux", "(", ")"]);
    }

    #[test]
    fn lexes_operators_maximal_munch() {
        assert_eq!(
            texts("a <= b >= c != d < e > f = g"),
            vec![
                "a", "<=", "b", ">=", "c", "!=", "d", "<", "e", ">", "f", "=", "g"
            ]
        );
        assert_eq!(
            texts("a*b/c - d + e"),
            vec!["a", "*", "b", "/", "c", "-", "d", "+", "e"]
        );
        // `@@` is no longer an operator (ADR-0013 dropped splat-after):
        // `@@f` lexes as two `@` tokens — nested splat, not a distinct token
        assert_eq!(
            types("@@f"),
            vec![TokType::Operator, TokType::Operator, TokType::Ident]
        );
        assert_eq!(texts("@@f"), vec!["@", "@", "f"]);
        assert_eq!(types("@f"), vec![TokType::Operator, TokType::Ident]);
        assert_eq!(texts("@f"), vec!["@", "f"]);
    }

    #[test]
    fn lexes_map_pair_token() {
        // `=>` is one distinct token (ADR-0005), not `=` then `>`
        assert_eq!(
            types("a => b"),
            vec![
                TokType::Ident,
                TokType::Separator,
                TokType::FatArrow,
                TokType::Separator,
                TokType::Ident
            ]
        );
        assert_eq!(texts("a => b"), vec!["a", "=>", "b"]);
    }

    #[test]
    fn still_lexes_ge_as_one_token() {
        // `>=` keeps maximal munch; `=>` and `>=` share no prefix but both
        // must win over their single-char prefixes (`=`, `>`)
        assert_eq!(
            types("x >= y"),
            vec![
                TokType::Ident,
                TokType::Separator,
                TokType::Operator,
                TokType::Separator,
                TokType::Ident
            ]
        );
        assert_eq!(texts("x >= y"), vec!["x", ">=", "y"]);
        assert_eq!(texts("a=>b >= c"), vec!["a", "=>", "b", ">=", "c"]);
        // `==` joins the two-char operators (ADR-0026); it must win over
        // the single-char `=` arm and not collide with `=>`
        assert_eq!(texts("a == b"), vec!["a", "==", "b"]);
        assert_eq!(texts("a=>b == c"), vec!["a", "=>", "b", "==", "c"]);
        assert_eq!(texts("a = b"), vec!["a", "=", "b"]);
    }

    #[test]
    fn inf_and_nan_are_reserved_float_literals() {
        // ADR-0026(2): the spellings are TokType::Float, so unary minus
        // folds them at parse; longer ident runs stay ordinary idents
        assert_eq!(types("inf"), vec![TokType::Float]);
        assert_eq!(types("nan"), vec![TokType::Float]);
        assert_eq!(texts("inf"), vec!["inf"]);
        assert_eq!(texts("nan"), vec!["nan"]);
        assert_eq!(types("-inf"), vec![TokType::Operator, TokType::Float]);
        assert_eq!(types("infinity"), vec![TokType::Ident]);
        assert_eq!(types("nan.foo"), vec![TokType::Ident]);
    }

    #[test]
    fn hyphen_is_an_operator_not_an_ident_char() {
        // identifiers are snake_case; `a-b` is subtraction, not one ident
        assert_eq!(texts("a-b"), vec!["a", "-", "b"]);
        assert_eq!(
            types("a-b"),
            vec![TokType::Ident, TokType::Operator, TokType::Ident]
        );
    }

    #[test]
    fn separator_runs_collapse() {
        assert_eq!(
            types("a,  b\n\nc // comment\n, d"),
            vec![
                TokType::Ident,
                TokType::Separator,
                TokType::Ident,
                TokType::Separator,
                TokType::Ident,
                TokType::Separator,
                TokType::Ident
            ]
        );
        // ADR-0235 decision 1: the collapse loop records the gap's structure
        // as trivia instead of discarding it — the parser-facing token stream
        // is unchanged (still exactly one Separator per gap).
        let toks = lex("a,  b\n\nc // comment\n, d").unwrap();
        let seps: Vec<&Trivia> = toks
            .iter()
            .filter(|t| t.ty == TokType::Separator)
            .map(|t| &t.trivia)
            .collect();
        assert_eq!(seps.len(), 3);
        // comma then spaces: one comma, no newline, no comments
        assert_eq!(seps[0].commas, 1);
        assert_eq!(seps[0].newlines, 0);
        assert!(seps[0].comments.is_empty());
        // two newlines: blank-line counting across a gap
        assert_eq!(seps[1].commas, 0);
        assert_eq!(seps[1].newlines, 2);
        assert!(seps[1].comments.is_empty());
        // space, comment, newline, comma, space
        assert_eq!(seps[2].newlines, 1);
        assert_eq!(seps[2].commas, 1);
        assert_eq!(seps[2].comments.len(), 1);
        assert_eq!(seps[2].comments[0].text, "// comment");
        assert_eq!(seps[2].comments[0].span, Span { start: 9, end: 19 });
    }

    #[test]
    fn trivia_edge_cases() {
        // `//` inside strings and stropped names is content, not a comment
        let toks = lex(r#""a//b" `http://x`"#).unwrap();
        assert!(
            toks.iter()
                .all(|t| t.ty != TokType::Separator || t.trivia.comments.is_empty())
        );
        let comments: Vec<&str> = toks
            .iter()
            .flat_map(|t| t.trivia.comments.iter())
            .map(|c| c.text.as_str())
            .collect();
        assert!(comments.is_empty());
        assert_eq!(toks[0].text, r#""a//b""#);
        assert_eq!(toks[toks.len() - 1].text, "http://x");

        // a comment run at EOF with no trailing newline is still recorded
        let toks = lex("a // tail").unwrap();
        let sep = toks.last().unwrap();
        assert_eq!(sep.ty, TokType::Separator);
        assert_eq!(sep.trivia.comments.len(), 1);
        assert_eq!(sep.trivia.comments[0].text, "// tail");
        assert_eq!(sep.trivia.newlines, 0);
        assert_eq!(sep.trivia.commas, 0);

        // several comments in one run, separated by newlines; commas count
        let toks = lex("a // one\n// two\n,\n// three").unwrap();
        let sep = toks.last().unwrap();
        assert_eq!(sep.trivia.comments.len(), 3);
        assert_eq!(sep.trivia.newlines, 3);
        assert_eq!(sep.trivia.commas, 1);

        // a comment beginning with `//` at file start with no preceding token
        let toks = lex("// only\n").unwrap();
        assert_eq!(toks.len(), 1);
        assert_eq!(toks[0].ty, TokType::Separator);
        assert_eq!(toks[0].trivia.comments[0].text, "// only");
        assert_eq!(toks[0].trivia.newlines, 1);
    }

    #[test]
    fn trivia_does_not_change_non_separator_tokens() {
        let toks = lex("foo(1, 2)//x").unwrap();
        let foo = &toks[0];
        assert_eq!(foo.ty, TokType::Ident);
        assert_eq!(foo.trivia, Trivia::default());
        assert_eq!(toks.last().unwrap().trivia.comments[0].text, "//x");
    }

    #[test]
    fn keywords_and_punctuation() {
        assert_eq!(
            types("end for :: {} []"),
            vec![
                TokType::End,
                TokType::Separator,
                TokType::For,
                TokType::Separator,
                TokType::ColonColon,
                TokType::Separator,
                TokType::OpenBrace,
                TokType::CloseBrace,
                TokType::Separator,
                TokType::OpenBracket,
                TokType::CloseBracket,
            ]
        );
    }

    #[test]
    fn block_keywords_and_stropping() {
        // ADR-0030(5)/(7): the closed keyword set, and stropping reaching
        // every name the bare charset cannot write
        assert_eq!(
            types("try then else and or"),
            vec![
                TokType::Try,
                TokType::Separator,
                TokType::Then,
                TokType::Separator,
                TokType::Else,
                TokType::Separator,
                TokType::And,
                TokType::Separator,
                TokType::Or,
            ]
        );
        // ADR-0245: `or` is a hard keyword, but stropped `or` and dotted
        // names like `int.or` are ordinary identifiers.
        let toks: Vec<Tok> = lex("`or` int.or")
            .unwrap()
            .into_iter()
            .filter(|t| t.ty != TokType::Separator)
            .collect();
        assert_eq!(toks[0].ty, TokType::Ident);
        assert_eq!(toks[0].text, "or");
        assert_eq!(toks[1].ty, TokType::Ident);
        assert_eq!(toks[1].text, "int.or");
        // stropped idents are ordinary Ident tokens with the inner text
        let toks: Vec<Tok> = lex("`end` `try` `foo-bar` `+`")
            .unwrap()
            .into_iter()
            .filter(|t| t.ty != TokType::Separator)
            .collect();
        let names: Vec<&str> = toks.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(names, vec!["end", "try", "foo-bar", "+"]);
        assert!(toks.iter().all(|t| t.ty == TokType::Ident));
        // errors: unterminated, empty
        let e = lex("`oops").unwrap_err();
        assert!(e.message.contains("unterminated"));
        let e = lex("``").unwrap_err();
        assert!(e.message.contains("empty"));
        // a newline is not stroppable content (wide grammar's one limit)
        assert!(
            lex("`a
b`")
            .is_err()
        );
    }

    #[test]
    fn bare_ident_eligibility() {
        // ADR-0030(7): the printer's stropping rule is the negation
        assert!(crate::lexer::bare_ident_eligible("foo.bar"));
        assert!(crate::lexer::bare_ident_eligible("_x9"));
        assert!(!crate::lexer::bare_ident_eligible("end"));
        assert!(!crate::lexer::bare_ident_eligible("try"));
        assert!(!crate::lexer::bare_ident_eligible("or"));
        assert!(!crate::lexer::bare_ident_eligible("inf"));
        assert!(!crate::lexer::bare_ident_eligible("nan"));
        assert!(!crate::lexer::bare_ident_eligible("foo-bar"));
        assert!(!crate::lexer::bare_ident_eligible("1abc"));
        assert!(!crate::lexer::bare_ident_eligible(""));
    }

    #[test]
    fn spans_are_byte_ranges() {
        let toks = lex("ab + 1").unwrap();
        assert_eq!(
            toks[0],
            Tok {
                ty: TokType::Ident,
                text: "ab".into(),
                span: Span { start: 0, end: 2 },
                trivia: Trivia::default(),
            }
        );
        assert_eq!(
            toks[2],
            Tok {
                ty: TokType::Operator,
                text: "+".into(),
                span: Span { start: 3, end: 4 },
                trivia: Trivia::default(),
            }
        );
        assert_eq!(
            toks[4],
            Tok {
                ty: TokType::Int,
                text: "1".into(),
                span: Span { start: 5, end: 6 },
                trivia: Trivia::default(),
            }
        );
    }

    #[test]
    fn rejects_unterminated_string_and_bad_char() {
        let e = lex("foo(\"abc").unwrap_err();
        assert!(e.message.contains("unterminated"));
        assert_eq!(e.span.start, 4);
        assert_eq!(e.span.end, 8);
        // multi-byte characters get a correct message and a full-char span
        let e = lex("foo(é)").unwrap_err();
        assert!(e.message.contains('é'));
        assert_eq!(e.span, Span { start: 4, end: 6 });
    }

    #[test]
    fn malformed_float_span() {
        // ADR-0030(3): the error points at the offending character (the dot
        // or the misplaced `_`), not the whole literal
        let e = lex("12.").unwrap_err();
        assert!(e.message.contains("malformed float"));
        assert_eq!(e.span, Span { start: 2, end: 3 });
        let e = lex("1.x").unwrap_err();
        assert_eq!(e.span, Span { start: 1, end: 2 });
        // `_` between two digits is a valid separator: 1_0 == 10
        assert!(matches!(lex("1_0").unwrap()[0].ty, TokType::Int));
        assert!(matches!(lex("1_000.000_1").unwrap()[0].ty, TokType::Float));
        let e = lex("1_").unwrap_err();
        assert!(e.message.contains("`_` separator"));
        assert_eq!(e.span, Span { start: 1, end: 2 });
        let e = lex("1_.5").unwrap_err();
        assert!(e.message.contains("`_` separator"));
        let e = lex("1__0").unwrap_err();
        assert!(e.message.contains("`_` separator"));
        // a digit after the dot is a valid float, not an ident
        assert!(lex("1.5").is_ok());
    }

    #[test]
    fn lexes_bytes_literals() {
        // ADR-0027: `$` hex, case-insensitive, `_` separators; the raw
        // slice rides the token (decoded at the parser)
        assert_eq!(types("$A9F4_F00F"), vec![TokType::Bytes]);
        assert_eq!(types("$6869"), vec![TokType::Bytes]);
        assert_eq!(types("$00"), vec![TokType::Bytes]);
        assert_eq!(texts("$A9F4_F00F"), vec!["$A9F4_F00F"]);
        // zero digits is the empty bytes literal — round-trip closure
        assert_eq!(types("$"), vec![TokType::Bytes]);
        assert_eq!(texts("$"), vec!["$"]);
        // bare `$` in punctuation context is the empty literal, not an
        // error (`foo($)` is one empty-bytes argument)
        assert_eq!(
            types("foo($)"),
            vec![
                TokType::Ident,
                TokType::OpenParen,
                TokType::Bytes,
                TokType::CloseParen
            ]
        );
        assert_eq!(
            types("[$, $ff]"),
            vec![
                TokType::OpenBracket,
                TokType::Bytes,
                TokType::Separator,
                TokType::Bytes,
                TokType::CloseBracket
            ]
        );
    }

    #[test]
    fn rejects_malformed_bytes_literals() {
        // odd digit count: no canonical split — write $0100
        let e = lex("$100").unwrap_err();
        assert!(e.message.contains("malformed bytes"));
        // `$a9g4` must not silently lex as `$a9` plus the ident `g4`
        let e = lex("$a9g4").unwrap_err();
        assert!(e.message.contains("malformed bytes"));
        assert_eq!(e.span, Span { start: 0, end: 3 });
        // three hex digits stopping cleanly: same message
        assert!(lex("$abc").is_err());
        // `_` only between two hex digits: trailing, leading, doubled,
        // and separator-adjacent
        assert!(lex("$a9_f4_").unwrap_err().message.contains("misplaced"));
        assert!(
            lex("$_a9f4")
                .unwrap_err()
                .message
                .contains("expected hex digit")
        );
        assert!(lex("$a9__f4").unwrap_err().message.contains("misplaced"));
        assert!(lex("$a9_ f4").unwrap_err().message.contains("misplaced"));
        // `$` followed by an ident character is not the empty literal
        assert!(
            lex("$xyz")
                .unwrap_err()
                .message
                .contains("expected hex digit")
        );
    }
}

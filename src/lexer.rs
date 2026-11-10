//! Tokenizer for the Mentaculus concrete syntax (sketch — language.md, open question #2).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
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
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tok {
    pub ty: TokType,
    /// Raw source slice for the token (Str content is *not* escape-decoded).
    pub text: String,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct LexError {
    pub span: Span,
    pub message: String,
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

/// Lex `src` into a token stream. Runs of whitespace/commas/comments collapse
/// into one `Separator`; `//` line comments are skipped entirely.
pub fn lex(src: &str) -> Result<Vec<Tok>, LexError> {
    let s = src.as_bytes();
    let mut toks = Vec::new();
    let mut i = 0;
    let mut err: Option<LexError> = None;

    while i < s.len() {
        let c = s[i];
        if is_separator_byte(c) || (c == b'/' && i + 1 < s.len() && s[i + 1] == b'/') {
            // collapse the whole separator run (whitespace, commas, comments)
            let start = i;
            while i < s.len() {
                if is_separator_byte(s[i]) {
                    i += 1;
                } else if s[i] == b'/' && i + 1 < s.len() && s[i + 1] == b'/' {
                    while i < s.len() && s[i] != b'\n' {
                        i += 1;
                    }
                } else {
                    break;
                }
            }
            toks.push(Tok {
                ty: TokType::Separator,
                text: src[start..i].to_string(),
                span: Span { start, end: i },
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
            });
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            while i < s.len() && s[i].is_ascii_digit() {
                i += 1;
            }
            let mut is_float = false;
            if i + 1 < s.len() && s[i] == b'.' && s[i + 1].is_ascii_digit() {
                is_float = true;
                i += 1;
                while i < s.len() && s[i].is_ascii_digit() {
                    i += 1;
                }
            } else if i < s.len()
                && s[i] == b'.'
                && !s.get(i + 1).map(|c| c.is_ascii_digit()).unwrap_or(false)
            {
                return Err(LexError {
                    span: Span { start, end: i + 1 },
                    message: "malformed float literal".into(),
                });
            }
            toks.push(Tok {
                ty: if is_float {
                    TokType::Float
                } else {
                    TokType::Int
                },
                text: src[start..i].to_string(),
                span: Span { start, end: i },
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
                    });
                }
            } else if i < s.len() && is_ident_char(s[i]) {
                return Err(LexError {
                    span: Span { start, end: i + 1 },
                    message: "expected hex digit after `$`".into(),
                });
            }
            toks.push(Tok {
                ty: TokType::Bytes,
                text: src[start..i].to_string(),
                span: Span { start, end: i },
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
                });
            }
            i += 1;
            toks.push(Tok {
                ty: TokType::Str,
                text: src[start..i].to_string(),
                span: Span { start, end: i },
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
    fn spans_are_byte_ranges() {
        let toks = lex("ab + 1").unwrap();
        assert_eq!(
            toks[0],
            Tok {
                ty: TokType::Ident,
                text: "ab".into(),
                span: Span { start: 0, end: 2 }
            }
        );
        assert_eq!(
            toks[2],
            Tok {
                ty: TokType::Operator,
                text: "+".into(),
                span: Span { start: 3, end: 4 }
            }
        );
        assert_eq!(
            toks[4],
            Tok {
                ty: TokType::Int,
                text: "1".into(),
                span: Span { start: 5, end: 6 }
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
        let e = lex("12.").unwrap_err();
        assert!(e.message.contains("malformed float"));
        assert_eq!(e.span, Span { start: 0, end: 3 });
        let e = lex("1.x").unwrap_err();
        assert_eq!(e.span, Span { start: 0, end: 2 });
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

//! The unified diagnostic model (ADR-0238): one spanned finding currency for
//! the validator (errors), the lint (warnings), lowering's side-channel, and
//! the language server. The formatter deliberately stays out of this model
//! (`format --check` is a layout-diff report, not a rule violation).

use crate::lexer::Span;
use std::fmt;

/// The severity of a diagnostic: validator and parse findings are errors
/// (load-blocking), lint findings are warnings (deniable at the gate).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
}

impl Severity {
    /// The lowercase label used in rendered diagnostics.
    pub fn label(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }

    /// The LSP `DiagnosticSeverity` numeric value (1 = Error, 2 = Warning).
    pub fn lsp_code(self) -> u32 {
        match self {
            Severity::Error => 1,
            Severity::Warning => 2,
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// One spanned diagnostic: the rule/code that fired, its severity, and the
/// human-readable message. `span` is a byte range into the source text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub span: Span,
    pub rule: String,
    pub severity: Severity,
    pub message: String,
}

impl Diagnostic {
    pub fn new(
        span: Span,
        rule: impl Into<String>,
        severity: Severity,
        message: impl Into<String>,
    ) -> Self {
        Self {
            span,
            rule: rule.into(),
            severity,
            message: message.into(),
        }
    }

    pub fn error(span: Span, rule: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(span, rule, Severity::Error, message)
    }

    pub fn warning(span: Span, rule: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(span, rule, Severity::Warning, message)
    }
}

/// 1-based `(line, column)` for a byte offset in `src` (columns count chars,
/// not bytes). Offsets past EOF clamp to the text end.
pub fn line_col(src: &str, offset: usize) -> (usize, usize) {
    let offset = offset.min(src.len());
    let mut line = 1usize;
    let mut line_start = 0usize;
    for (i, b) in src.bytes().enumerate() {
        if i >= offset {
            break;
        }
        if b == b'\n' {
            line += 1;
            line_start = i + 1;
        }
    }
    let col = src[line_start..offset].chars().count() + 1;
    (line, col)
}

/// Render a diagnostic in the CLI's `path:line:col` form.
pub fn render(diag: &Diagnostic, path: &str, src: &str) -> String {
    let (line, col) = line_col(src, diag.span.start);
    format!(
        "{path}:{line}:{col}: {}[{}]: {}",
        diag.severity, diag.rule, diag.message
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_col_is_one_based_and_char_aware() {
        let src = "ab\n𝕏é\nz";
        assert_eq!(line_col(src, 0), (1, 1));
        assert_eq!(line_col(src, 3), (2, 1));
        assert_eq!(line_col(src, 7), (2, 2)); // after 𝕏 (4 bytes), column 2
        assert_eq!(line_col(src, src.len()), (3, 2));
    }

    #[test]
    fn severity_lsp_codes() {
        assert_eq!(Severity::Error.lsp_code(), 1);
        assert_eq!(Severity::Warning.lsp_code(), 2);
        assert_eq!(Severity::Error.to_string(), "error");
        assert_eq!(Severity::Warning.to_string(), "warning");
    }
}

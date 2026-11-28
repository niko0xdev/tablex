//! Lightweight SQL colouring for read-only code blocks (plan steps, the Review change dialog,
//! and structure DDL). The SQL editor itself uses Tree-sitter through `gpui-component`; this
//! lexer only needs to agree with it on the Astryx Neutral syntax palette.

use std::ops::Range;

use gpui_kit::{HighlightStyle, Hsla, StyledText};

use crate::tokens::AstryxTokens;

/// Lexical class of a SQL token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SqlTokenKind {
    Keyword,
    Function,
    String,
    Number,
    Comment,
    Punctuation,
    Identifier,
    Whitespace,
}

const KEYWORDS: &[&str] = &[
    "ADD",
    "ALL",
    "ALTER",
    "AND",
    "ANY",
    "AS",
    "ASC",
    "BEGIN",
    "BETWEEN",
    "BY",
    "CASCADE",
    "CASE",
    "CAST",
    "COLUMN",
    "COMMIT",
    "CONSTRAINT",
    "CREATE",
    "CROSS",
    "DELETE",
    "DESC",
    "DISTINCT",
    "DROP",
    "ELSE",
    "END",
    "EXISTS",
    "EXPLAIN",
    "FALSE",
    "FILTER",
    "FOR",
    "FOREIGN",
    "FROM",
    "FULL",
    "GRANT",
    "GROUP",
    "HAVING",
    "IF",
    "ILIKE",
    "IN",
    "INDEX",
    "INNER",
    "INSERT",
    "INTERVAL",
    "INTO",
    "IS",
    "JOIN",
    "KEY",
    "LEFT",
    "LIKE",
    "LIMIT",
    "MERGE",
    "NOT",
    "NULL",
    "OFFSET",
    "ON",
    "OR",
    "ORDER",
    "OUTER",
    "OVER",
    "PARTITION",
    "PRIMARY",
    "REFERENCES",
    "RETURNING",
    "REVOKE",
    "RIGHT",
    "ROLLBACK",
    "SELECT",
    "SET",
    "TABLE",
    "THEN",
    "TRUE",
    "TRUNCATE",
    "UNION",
    "UNIQUE",
    "UPDATE",
    "USING",
    "VALUES",
    "VIEW",
    "WHEN",
    "WHERE",
    "WINDOW",
    "WITH",
];

fn is_keyword(word: &str) -> bool {
    KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(word))
}

/// Splits `src` into classified byte ranges that cover the whole string.
pub fn sql_tokens(src: &str) -> Vec<(Range<usize>, SqlTokenKind)> {
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        let c = bytes[i];
        let kind = if c == b'-' && bytes.get(i + 1) == Some(&b'-') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            SqlTokenKind::Comment
        } else if c == b'\'' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\'' {
                    if bytes.get(i + 1) == Some(&b'\'') {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            SqlTokenKind::String
        } else if c.is_ascii_digit() {
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            SqlTokenKind::Number
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &src[start..i];
            let rest = src[i..].trim_start_matches([' ', '\t']);
            if is_keyword(word) {
                SqlTokenKind::Keyword
            } else if rest.starts_with('(') {
                SqlTokenKind::Function
            } else {
                SqlTokenKind::Identifier
            }
        } else if c.is_ascii_whitespace() {
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            SqlTokenKind::Whitespace
        } else {
            // One character (which may be multi-byte) of punctuation or an operator.
            i += src[i..].chars().next().map_or(1, char::len_utf8);
            SqlTokenKind::Punctuation
        };
        out.push((start..i, kind));
    }
    out
}

/// Colour for a token class, or `None` for the default text colour.
pub fn sql_token_colour(tokens: &AstryxTokens, kind: SqlTokenKind) -> Option<Hsla> {
    match kind {
        SqlTokenKind::Keyword => Some(tokens.syntax_keyword),
        SqlTokenKind::Function => Some(tokens.syntax_function),
        SqlTokenKind::String => Some(tokens.syntax_string),
        SqlTokenKind::Number => Some(tokens.syntax_number),
        SqlTokenKind::Comment => Some(tokens.syntax_comment),
        SqlTokenKind::Punctuation => Some(tokens.text_secondary),
        SqlTokenKind::Identifier | SqlTokenKind::Whitespace => None,
    }
}

/// Highlight runs for `gpui::StyledText::with_highlights`.
pub fn sql_highlights(tokens: &AstryxTokens, src: &str) -> Vec<(Range<usize>, HighlightStyle)> {
    sql_tokens(src)
        .into_iter()
        .filter_map(|(range, kind)| {
            sql_token_colour(tokens, kind).map(|color| {
                (
                    range,
                    HighlightStyle {
                        color: Some(color),
                        ..Default::default()
                    },
                )
            })
        })
        .collect()
}

/// A coloured SQL text element (callers set the mono font, size, and base colour).
pub fn sql_text(tokens: &AstryxTokens, src: impl Into<String>) -> StyledText {
    let src: String = src.into();
    let runs = sql_highlights(tokens, &src);
    StyledText::new(src).with_highlights(runs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<(&str, SqlTokenKind)> {
        sql_tokens(src)
            .into_iter()
            .filter(|(_, k)| *k != SqlTokenKind::Whitespace)
            .map(|(r, k)| (&src[r], k))
            .collect()
    }

    #[test]
    fn classifies_keywords_functions_strings_and_numbers() {
        use SqlTokenKind::*;
        assert_eq!(
            kinds("SELECT sum(o.total) FROM orders WHERE s = 'it''s' AND n > 30"),
            vec![
                ("SELECT", Keyword),
                ("sum", Function),
                ("(", Punctuation),
                ("o", Identifier),
                (".", Punctuation),
                ("total", Identifier),
                (")", Punctuation),
                ("FROM", Keyword),
                ("orders", Identifier),
                ("WHERE", Keyword),
                ("s", Identifier),
                ("=", Punctuation),
                ("'it''s'", String),
                ("AND", Keyword),
                ("n", Identifier),
                (">", Punctuation),
                ("30", Number),
            ]
        );
    }

    #[test]
    fn comments_run_to_the_end_of_the_line_and_keywords_ignore_case() {
        use SqlTokenKind::*;
        assert_eq!(
            kinds("-- Revenue – by region\nselect 1"),
            vec![
                ("-- Revenue – by region", Comment),
                ("select", Keyword),
                ("1", Number)
            ]
        );
    }

    #[test]
    fn tokens_cover_the_whole_input_on_char_boundaries() {
        let src = "SELECT '£' || name, now() – interval '30 days' FROM t;";
        let toks = sql_tokens(src);
        assert_eq!(toks.first().map(|t| t.0.start), Some(0));
        assert_eq!(toks.last().map(|t| t.0.end), Some(src.len()));
        for w in toks.windows(2) {
            assert_eq!(w[0].0.end, w[1].0.start);
        }
        for (r, _) in &toks {
            assert!(src.is_char_boundary(r.start) && src.is_char_boundary(r.end));
        }
    }

    #[test]
    fn identifiers_are_left_in_the_default_colour() {
        let t = AstryxTokens::light();
        let runs = sql_highlights(&t, "SELECT region");
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].0, 0..6);
        assert_eq!(runs[0].1.color, Some(t.syntax_keyword));
    }
}

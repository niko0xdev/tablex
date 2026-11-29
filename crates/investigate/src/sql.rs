//! Type families and dialect-aware equality conditions for planned reads.
//!
//! Values are always bound as parameters. On PostgreSQL the parameter is sent as text and
//! cast on the parameter side to the column's own type (`"id" = $1::text::bigint`,
//! `"code" = $1::text::bpchar`), so the column stays bare and its index stays usable. MySQL
//! and SQLite compare a bound integer or text against the column with their own conversion
//! rules; a SQLite column without a declared type has no conversion, so an integer-looking
//! value is compared in both its integer and its text form.

use ds_db_core::{placeholder, quote_ident};
use ds_domain::{AppError, AppResult, EngineKind, ErrorCategory, TypedValue};

/// The broad type of a column, from its catalogue type name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TypeFamily {
    Integer,
    Uuid,
    /// Variable-length text (`text`, `varchar`, `character varying`, …).
    Text,
    /// Blank-padded `character(n)` / `char(n)`: PostgreSQL's `bpchar`, which an index on the
    /// column only serves when the other side is `bpchar` too.
    FixedChar,
    Other,
}

impl TypeFamily {
    /// Text of either kind.
    pub(crate) fn is_text(self) -> bool {
        matches!(self, Self::Text | Self::FixedChar)
    }
}

const INTEGER_TYPES: &[&str] = &[
    "smallint",
    "integer",
    "int",
    "bigint",
    "int2",
    "int4",
    "int8",
    "serial",
    "smallserial",
    "bigserial",
    "serial2",
    "serial4",
    "serial8",
    "tinyint",
    "mediumint",
];

const TEXT_TYPES: &[&str] = &[
    "text",
    "varchar",
    "char",
    "character",
    "bpchar",
    "citext",
    "nvarchar",
    "nchar",
    "varying",
    "tinytext",
    "mediumtext",
    "longtext",
    "name",
    "clob",
    "string",
];

/// Blank-padded types; `character varying` is checked for separately.
const FIXED_CHAR_TYPES: &[&str] = &["character", "char", "bpchar", "nchar"];

/// `bigint unsigned`, `int(11)`, `INTEGER`, `character varying(255)`, and `uuid` all map to
/// their family; anything else (numeric, dates, JSON, binary) is `Other`.
pub(crate) fn family(data_type: &str) -> TypeFamily {
    let lower = data_type.to_ascii_lowercase();
    let first = lower
        .split(|c: char| c == '(' || c.is_whitespace())
        .find(|w| !w.is_empty())
        .unwrap_or("");
    if FIXED_CHAR_TYPES.contains(&first) && !lower.contains("varying") {
        TypeFamily::FixedChar
    } else if INTEGER_TYPES.contains(&first) {
        TypeFamily::Integer
    } else if first == "uuid" {
        TypeFamily::Uuid
    } else if TEXT_TYPES.contains(&first) {
        TypeFamily::Text
    } else {
        TypeFamily::Other
    }
}

/// The text a key value is matched by, or `None` when the value cannot identify a row
/// (NULL, binary, JSON, arrays, floats, booleans).
pub(crate) fn key_text(value: &TypedValue) -> Option<String> {
    match value {
        TypedValue::Int(_)
        | TypedValue::UInt(_)
        | TypedValue::Decimal(_)
        | TypedValue::Text(_)
        | TypedValue::Uuid(_)
        | TypedValue::Date(_)
        | TypedValue::Time(_)
        | TypedValue::Timestamp(_) => Some(value.display_full()),
        _ => None,
    }
}

/// Bound parameters and, for each, the column it is compared with (so a display of the
/// SQL can redact values bound for secret-like columns).
#[derive(Debug, Default)]
pub(crate) struct Binds {
    pub params: Vec<TypedValue>,
    pub columns: Vec<String>,
}

impl Binds {
    /// Binds `value` for `column` and returns its placeholder.
    fn push(&mut self, engine: EngineKind, column: &str, value: TypedValue) -> String {
        self.params.push(value);
        self.columns.push(column.to_string());
        placeholder(engine, self.params.len())
    }
}

/// Appends `column = <parameter>` for `value`, binding it into `binds`.
///
/// `Err` when `value` cannot be compared with a column of this family (for example text
/// against an integer column), or when the column type has no index-friendly comparison on
/// PostgreSQL and `allow_cast_column` is false.
pub(crate) fn equals(
    engine: EngineKind,
    column: &str,
    family: TypeFamily,
    value: &str,
    allow_cast_column: bool,
    binds: &mut Binds,
) -> AppResult<String> {
    let qcol = quote_ident(engine, column)?;
    let int = value.parse::<i64>().ok();
    if family == TypeFamily::Integer && int.is_none() {
        let Ok(unsigned) = value.parse::<u64>() else {
            return Err(AppError::new(
                ErrorCategory::Unsupported,
                format!("'{value}' is not a whole number"),
            ));
        };
        // Only MySQL and MariaDB have unsigned 64-bit columns (`bigint unsigned`).
        if matches!(engine, EngineKind::Mysql | EngineKind::MariaDb) {
            let ph = binds.push(engine, column, TypedValue::UInt(unsigned));
            return Ok(format!("{qcol} = {ph}"));
        }
        return Err(AppError::new(
            ErrorCategory::Unsupported,
            format!("'{value}' is larger than a 64-bit signed integer column can hold"),
        ));
    }
    let text = || TypedValue::Text(value.to_string());
    let cond = match engine {
        EngineKind::Postgres => {
            let cast = match family {
                TypeFamily::Integer => "::text::bigint",
                TypeFamily::Uuid => "::text::uuid",
                TypeFamily::Text => "::text",
                TypeFamily::FixedChar => "::text::bpchar",
                TypeFamily::Other if allow_cast_column => {
                    let ph = binds.push(engine, column, text());
                    return Ok(format!("{qcol}::text = {ph}::text"));
                }
                TypeFamily::Other => {
                    return Err(AppError::new(
                        ErrorCategory::Unsupported,
                        "This column type cannot be matched through an index",
                    ));
                }
            };
            let ph = binds.push(engine, column, text());
            format!("{qcol} = {ph}{cast}")
        }
        EngineKind::Mysql | EngineKind::MariaDb | EngineKind::Sqlite => match (family, int) {
            (TypeFamily::Integer, Some(i)) => {
                let ph = binds.push(engine, column, TypedValue::Int(i));
                format!("{qcol} = {ph}")
            }
            // No declared type means no conversion on SQLite: 7 and '7' are different
            // values, and either may be stored. `IN` keeps the predicate index-friendly.
            (TypeFamily::Other, Some(i)) if engine == EngineKind::Sqlite => {
                let as_int = binds.push(engine, column, TypedValue::Int(i));
                let as_text = binds.push(engine, column, text());
                format!("{qcol} IN ({as_int}, {as_text})")
            }
            _ => {
                let ph = binds.push(engine, column, text());
                format!("{qcol} = {ph}")
            }
        },
    };
    Ok(cond)
}

/// A short SQL-literal preview of a bound parameter for display (never executed).
pub(crate) fn literal_preview(value: &TypedValue) -> String {
    match value {
        TypedValue::Null => "NULL".to_string(),
        TypedValue::Int(i) => i.to_string(),
        TypedValue::UInt(u) => u.to_string(),
        other => format!("'{}'", other.display_truncated(120).replace('\'', "''")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families_from_catalogue_names() {
        assert_eq!(family("bigint"), TypeFamily::Integer);
        assert_eq!(family("int(11)"), TypeFamily::Integer);
        assert_eq!(family("bigint unsigned"), TypeFamily::Integer);
        assert_eq!(family("INTEGER"), TypeFamily::Integer);
        assert_eq!(family("character varying(255)"), TypeFamily::Text);
        assert_eq!(family("varchar(36)"), TypeFamily::Text);
        assert_eq!(family("uuid"), TypeFamily::Uuid);
        assert_eq!(family("character"), TypeFamily::FixedChar);
        assert_eq!(family("character(12)"), TypeFamily::FixedChar);
        assert_eq!(family("bpchar"), TypeFamily::FixedChar);
        assert_eq!(family("char(36)"), TypeFamily::FixedChar);
        assert_eq!(family("character varying"), TypeFamily::Text);
        assert_eq!(family(""), TypeFamily::Other);
        assert_eq!(family("interval"), TypeFamily::Other);
        assert_eq!(family("point"), TypeFamily::Other);
        assert_eq!(family("numeric(10,2)"), TypeFamily::Other);
    }

    #[test]
    fn postgres_casts_the_parameter_not_the_column() {
        let mut params = Binds::default();
        let c = equals(
            EngineKind::Postgres,
            "id",
            TypeFamily::Integer,
            "42",
            false,
            &mut params,
        )
        .unwrap();
        assert_eq!(c, "\"id\" = $1::text::bigint");
        assert_eq!(params.params, vec![TypedValue::Text("42".to_string())]);
        let c = equals(
            EngineKind::Postgres,
            "ref",
            TypeFamily::Uuid,
            "x",
            false,
            &mut params,
        )
        .unwrap();
        assert_eq!(c, "\"ref\" = $2::text::uuid");
    }

    #[test]
    fn mysql_and_sqlite_bind_integers_as_integers() {
        let mut params = Binds::default();
        let c = equals(
            EngineKind::Mysql,
            "id",
            TypeFamily::Integer,
            "7",
            false,
            &mut params,
        )
        .unwrap();
        assert_eq!(c, "`id` = ?");
        assert_eq!(params.params, vec![TypedValue::Int(7)]);
    }

    #[test]
    fn text_never_matches_an_integer_column() {
        let mut params = Binds::default();
        assert!(
            equals(
                EngineKind::Sqlite,
                "id",
                TypeFamily::Integer,
                "abc",
                true,
                &mut params
            )
            .is_err()
        );
        assert!(params.params.is_empty());
    }

    #[test]
    fn other_types_need_a_cast_column_on_postgres() {
        let mut params = Binds::default();
        assert!(
            equals(
                EngineKind::Postgres,
                "amount",
                TypeFamily::Other,
                "1.5",
                false,
                &mut params
            )
            .is_err()
        );
        assert_eq!(
            equals(
                EngineKind::Postgres,
                "amount",
                TypeFamily::Other,
                "1.5",
                true,
                &mut params
            )
            .unwrap(),
            "\"amount\"::text = $1::text"
        );
    }

    #[test]
    fn fixed_char_keys_stay_sargable_on_postgres() {
        let mut binds = Binds::default();
        let c = equals(
            EngineKind::Postgres,
            "code",
            family("character"),
            "AB12",
            false,
            &mut binds,
        )
        .unwrap();
        // The parameter, never the column, is cast: the bpchar index serves `bpchar = bpchar`.
        assert_eq!(c, "\"code\" = $1::text::bpchar");
        assert_eq!(binds.params, vec![TypedValue::Text("AB12".to_string())]);
        assert_eq!(binds.columns, vec!["code".to_string()]);
    }

    #[test]
    fn untyped_sqlite_columns_compare_both_forms_of_an_integer() {
        let mut binds = Binds::default();
        let c = equals(
            EngineKind::Sqlite,
            "customer_id",
            family(""),
            "7",
            false,
            &mut binds,
        )
        .unwrap();
        assert_eq!(c, "\"customer_id\" IN (?, ?)");
        assert_eq!(
            binds.params,
            vec![TypedValue::Int(7), TypedValue::Text("7".to_string())]
        );
        let mut binds = Binds::default();
        let c = equals(
            EngineKind::Sqlite,
            "ref",
            family(""),
            "A-7",
            false,
            &mut binds,
        )
        .unwrap();
        assert_eq!(c, "\"ref\" = ?");
        assert_eq!(binds.params, vec![TypedValue::Text("A-7".to_string())]);
    }

    #[test]
    fn unsigned_bigints_above_i64_bind_on_mysql_with_honest_reasons_elsewhere() {
        let big = "18446744073709551615";
        let mut binds = Binds::default();
        let c = equals(
            EngineKind::Mysql,
            "id",
            family("bigint unsigned"),
            big,
            false,
            &mut binds,
        )
        .unwrap();
        assert_eq!(c, "`id` = ?");
        assert_eq!(binds.params, vec![TypedValue::UInt(u64::MAX)]);
        let err = equals(
            EngineKind::Postgres,
            "id",
            TypeFamily::Integer,
            big,
            false,
            &mut Binds::default(),
        )
        .unwrap_err();
        assert!(err.message.contains("larger than"), "{}", err.message);
        let err = equals(
            EngineKind::Mysql,
            "id",
            TypeFamily::Integer,
            "12x",
            false,
            &mut Binds::default(),
        )
        .unwrap_err();
        assert!(err.message.contains("not a whole number"));
    }

    #[test]
    fn key_text_refuses_values_that_cannot_identify_a_row() {
        assert_eq!(key_text(&TypedValue::Int(3)).as_deref(), Some("3"));
        assert_eq!(key_text(&TypedValue::Null), None);
        assert_eq!(key_text(&TypedValue::Bytes(vec![1])), None);
        assert_eq!(key_text(&TypedValue::Float(1.0)), None);
    }
}

//! Type families and dialect-aware equality conditions for planned reads.
//!
//! Values are always bound as parameters. On PostgreSQL the parameter is sent as text and
//! cast on the parameter side (`"id" = $1::text::bigint`), so the column stays bare and its
//! index stays usable whatever the exact integer width. MySQL and SQLite compare a bound
//! integer or text against the column with their own conversion rules.

use ds_db_core::{placeholder, quote_ident};
use ds_domain::{AppError, AppResult, EngineKind, ErrorCategory, TypedValue};

/// The broad type of a column, from its catalogue type name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TypeFamily {
    Integer,
    Uuid,
    Text,
    Other,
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

/// `bigint unsigned`, `int(11)`, `INTEGER`, `character varying(255)`, and `uuid` all map to
/// their family; anything else (numeric, dates, JSON, binary) is `Other`.
pub(crate) fn family(data_type: &str) -> TypeFamily {
    let lower = data_type.to_ascii_lowercase();
    let first = lower
        .split(|c: char| c == '(' || c.is_whitespace())
        .find(|w| !w.is_empty())
        .unwrap_or("");
    if INTEGER_TYPES.contains(&first) {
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

/// Appends `column = <parameter>` for `value`, binding it into `params`.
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
    params: &mut Vec<TypedValue>,
) -> AppResult<String> {
    let qcol = quote_ident(engine, column)?;
    if family == TypeFamily::Integer && value.parse::<i64>().is_err() {
        return Err(AppError::new(
            ErrorCategory::Unsupported,
            format!("'{value}' is not a whole number"),
        ));
    }
    let ph = placeholder(engine, params.len() + 1);
    let cond = match engine {
        EngineKind::Postgres => match family {
            TypeFamily::Integer => format!("{qcol} = {ph}::text::bigint"),
            TypeFamily::Uuid => format!("{qcol} = {ph}::text::uuid"),
            TypeFamily::Text => format!("{qcol} = {ph}::text"),
            TypeFamily::Other if allow_cast_column => format!("{qcol}::text = {ph}::text"),
            TypeFamily::Other => {
                return Err(AppError::new(
                    ErrorCategory::Unsupported,
                    "This column type cannot be matched through an index",
                ));
            }
        },
        EngineKind::Mysql | EngineKind::MariaDb | EngineKind::Sqlite => format!("{qcol} = {ph}"),
    };
    let bound = match (engine, family) {
        (EngineKind::Postgres, _) => TypedValue::Text(value.to_string()),
        (_, TypeFamily::Integer) => TypedValue::Int(value.parse().unwrap_or_default()),
        _ => TypedValue::Text(value.to_string()),
    };
    params.push(bound);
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
        assert_eq!(family("interval"), TypeFamily::Other);
        assert_eq!(family("point"), TypeFamily::Other);
        assert_eq!(family("numeric(10,2)"), TypeFamily::Other);
    }

    #[test]
    fn postgres_casts_the_parameter_not_the_column() {
        let mut params = Vec::new();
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
        assert_eq!(params, vec![TypedValue::Text("42".to_string())]);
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
        let mut params = Vec::new();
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
        assert_eq!(params, vec![TypedValue::Int(7)]);
    }

    #[test]
    fn text_never_matches_an_integer_column() {
        let mut params = Vec::new();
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
        assert!(params.is_empty());
    }

    #[test]
    fn other_types_need_a_cast_column_on_postgres() {
        let mut params = Vec::new();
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
    fn key_text_refuses_values_that_cannot_identify_a_row() {
        assert_eq!(key_text(&TypedValue::Int(3)).as_deref(), Some("3"));
        assert_eq!(key_text(&TypedValue::Null), None);
        assert_eq!(key_text(&TypedValue::Bytes(vec![1])), None);
        assert_eq!(key_text(&TypedValue::Float(1.0)), None);
    }
}

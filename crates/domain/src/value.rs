use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Lossless typed representation of database values.
///
/// Explicitly distinguishes `Null`, `Default`, empty `Text("")`, and `Int(0)`.
/// Arbitrary-precision decimals never pass through `f64`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum TypedValue {
    Null,
    Default,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Decimal(Decimal),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
    Date(String),
    Time(String),
    Timestamp(String),
    Uuid(Uuid),
    Json(serde_json::Value),
    Array(Vec<TypedValue>),
    Opaque { type_name: String, display: String },
}

impl TypedValue {
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    pub fn is_default(&self) -> bool {
        matches!(self, Self::Default)
    }

    pub fn is_editable(&self) -> bool {
        !matches!(self, Self::Opaque { .. })
    }

    pub fn type_label(&self) -> &str {
        match self {
            Self::Null => "NULL",
            Self::Default => "DEFAULT",
            Self::Bool(_) => "boolean",
            Self::Int(_) => "integer",
            Self::UInt(_) => "uinteger",
            Self::Decimal(_) => "decimal",
            Self::Float(_) => "float",
            Self::Text(_) => "text",
            Self::Bytes(_) => "bytes",
            Self::Date(_) => "date",
            Self::Time(_) => "time",
            Self::Timestamp(_) => "timestamp",
            Self::Uuid(_) => "uuid",
            Self::Json(_) => "json",
            Self::Array(_) => "array",
            Self::Opaque { type_name, .. } => type_name.as_str(),
        }
    }

    /// Formats a display string truncated only for grid rendering; never mutates the underlying value.
    pub fn display_truncated(&self, max_chars: usize) -> String {
        let raw = self.display_full();
        if raw.chars().count() <= max_chars {
            raw
        } else {
            let truncated: String = raw.chars().take(max_chars.saturating_sub(1)).collect();
            format!("{truncated}…")
        }
    }

    /// Full human-readable display string (for inspector or explicit export).
    pub fn display_full(&self) -> String {
        match self {
            Self::Null => "NULL".to_string(),
            Self::Default => "DEFAULT".to_string(),
            Self::Bool(b) => b.to_string(),
            Self::Int(i) => i.to_string(),
            Self::UInt(u) => u.to_string(),
            Self::Decimal(d) => d.to_string(),
            Self::Float(f) => {
                if f.is_nan() {
                    "NaN".to_string()
                } else if f.is_infinite() {
                    if f.is_sign_positive() {
                        "Infinity".to_string()
                    } else {
                        "-Infinity".to_string()
                    }
                } else {
                    f.to_string()
                }
            }
            Self::Text(s) => s.clone(),
            Self::Bytes(b) => format!("<{} bytes>", b.len()),
            Self::Date(s) | Self::Time(s) | Self::Timestamp(s) => s.clone(),
            Self::Uuid(u) => u.to_string(),
            Self::Json(v) => v.to_string(),
            Self::Array(items) => {
                let parts: Vec<String> = items.iter().map(|i| i.display_full()).collect();
                format!("[{}]", parts.join(", "))
            }
            Self::Opaque { display, .. } => display.clone(),
        }
    }

    /// Approximate byte size for memory budget accounting in result streaming.
    pub fn approx_bytes(&self) -> usize {
        match self {
            Self::Null
            | Self::Default
            | Self::Bool(_)
            | Self::Int(_)
            | Self::UInt(_)
            | Self::Float(_) => 16,
            Self::Decimal(_) | Self::Uuid(_) => 24,
            Self::Text(s) | Self::Date(s) | Self::Time(s) | Self::Timestamp(s) => 24 + s.len(),
            Self::Bytes(b) => 24 + b.len(),
            Self::Json(v) => 32 + v.to_string().len(),
            Self::Array(items) => 24 + items.iter().map(Self::approx_bytes).sum::<usize>(),
            Self::Opaque { type_name, display } => 48 + type_name.len() + display.len(),
        }
    }
}

/// Wrapper for secret strings that zeroizes memory on drop and never leaks in Debug/Display.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(zeroize::Zeroizing<String>);

impl SecretString {
    pub fn new(value: impl Into<String>) -> Self {
        Self(zeroize::Zeroizing::new(value.into()))
    }

    pub fn expose(&self) -> &str {
        self.0.as_str()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for SecretString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl std::fmt::Display for SecretString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[REDACTED]")
    }
}

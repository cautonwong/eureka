use std::fmt;

/// A single deterministic schema parsing, validation, or codegen error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaError {
    pub source: String,
    pub rule_id: &'static str,
    pub message: String,
}

impl SchemaError {
    pub fn new(
        source: impl Into<String>,
        rule_id: &'static str,
        message: impl Into<String>,
    ) -> Self {
        Self {
            source: source.into(),
            rule_id,
            message: message.into(),
        }
    }
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}: {}", self.rule_id, self.source, self.message)
    }
}

impl std::error::Error for SchemaError {}

/// Aggregated validation diagnostics so callers see all violations in one pass.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SchemaDiagnostics {
    pub errors: Vec<SchemaError>,
}

impl SchemaDiagnostics {
    pub fn push(
        &mut self,
        source: impl Into<String>,
        rule_id: &'static str,
        message: impl Into<String>,
    ) {
        self.errors.push(SchemaError::new(source, rule_id, message));
    }

    pub fn extend(&mut self, other: Self) {
        self.errors.extend(other.errors);
    }

    pub fn is_empty(&self) -> bool {
        self.errors.is_empty()
    }

    pub fn len(&self) -> usize {
        self.errors.len()
    }
}

impl fmt::Display for SchemaDiagnostics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, err) in self.errors.iter().enumerate() {
            if i > 0 {
                writeln!(f)?;
            }
            write!(f, "{err}")?;
        }
        Ok(())
    }
}

use clap::{builder::TypedValueParser, Arg, Command};
use serde_json::json;
use std::ffi::OsStr;
use std::fmt;

/// Type of analysis that can be executed.
#[derive(Debug, Clone)]
pub enum AnalysisType {
    Language(String),
    Decision,
    Full,
}

#[derive(Debug, Clone)]
pub struct AnalysisParser;

impl clap::builder::TypedValueParser for AnalysisParser {
    type Value = AnalysisType;

    fn parse_ref(
        &self,
        _cmd: &Command,
        _arg: Option<&Arg>,
        value: &OsStr,
    ) -> Result<Self::Value, clap::Error> {
        let s = value.to_string_lossy();

        let mut parts = s.split(&[' ', '='][..]);
        let kind = parts.next().unwrap_or_default().to_lowercase();
        let arg = parts.next().map(|s| s.to_string());

        match (kind.as_str(), arg) {
            ("language", Some(lang)) => Ok(AnalysisType::Language(lang)),
            ("decision", _) => Ok(AnalysisType::Decision),
            ("full", _) => Ok(AnalysisType::Full),
            _ => Err(clap::Error::raw(
                clap::error::ErrorKind::InvalidValue,
                format!("Invalid analysis format: {}", s),
            )),
        }
    }
}

impl AnalysisType {
    pub fn must_clause(&self) -> serde_json::Value {
        match self {
            AnalysisType::Language(lang) => json!([
                { "exists": { "field": "content_language" } },
                { "term": { "content_language": lang } }
            ]),
            AnalysisType::Decision => json!([{ "exists": { "field": "automated_decision" } }]),
            AnalysisType::Full => json!([
                { "exists": { "field": "content_language" } },
                { "exists": { "field": "automated_decision" } }
            ]),
        }
    }

    pub fn build_combined_clause(analyses: &[AnalysisType]) -> serde_json::Value {
        let mut clauses = Vec::new();
        for a in analyses {
            clauses.push(a.must_clause());
        }
        let flattened: Vec<_> = clauses.into_iter().flat_map(|v| v.as_array().unwrap().clone()).collect();
        json!(flattened)
    }
}

impl fmt::Display for AnalysisType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AnalysisType::Language(lang) => write!(f, "language={}", lang),
            AnalysisType::Decision => write!(f, "decision"),
            AnalysisType::Full => write!(f, "full"),
        }
    }
}

//! Рекомендации по производительности не меняют вердикт корректности модуля.
mod bsl;
mod query;

use crate::expression::{pos_at, Confidence};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub kind: &'static str,
    pub standard: u16,
    pub line: u32,
    pub col: u32,
    pub confidence: Confidence,
    pub message: String,
    pub suggestion: &'static str,
}

pub(crate) struct Review<'a> {
    source: &'a str,
    findings: Vec<Finding>,
    // Начало запроса в исходном модуле → колонки результата со ссылочным типом.
    projections: BTreeMap<usize, HashSet<String>>,
    // Источник данных возвращает копию схемы, иногда через MCP. Получаем её
    // максимум один раз на таблицу для всех новых проверок модуля.
    field_types: HashMap<(String, String), HashMap<String, String>>,
}

impl<'a> Review<'a> {
    pub fn new(source: &'a str) -> Self {
        Self {
            source,
            findings: Vec::new(),
            projections: BTreeMap::new(),
            field_types: HashMap::new(),
        }
    }

    fn report(
        &mut self,
        byte: usize,
        kind: &'static str,
        standard: u16,
        message: impl Into<String>,
        suggestion: &'static str,
    ) {
        let (line, col) = pos_at(self.source, byte);
        self.findings.push(Finding {
            kind,
            standard,
            line,
            col,
            confidence: Confidence::Low,
            message: message.into(),
            suggestion,
        });
    }

    pub fn finish(mut self) -> Vec<Finding> {
        self.findings.sort_by_key(|f| (f.line, f.col, f.kind));
        self.findings.dedup_by_key(|f| (f.line, f.col, f.kind));
        self.findings
    }
}

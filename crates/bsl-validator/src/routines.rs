//! Module-level statements and callbacks with a statically known receiver.
use crate::expression::{pos_at, Confidence, ExprError, ExprErrorKind};
use bsl_parse::AstFacts;
use std::collections::HashMap;
use tree_sitter::Node;

pub(crate) fn check_routines(
    src: &str,
    root: Node<'_>,
    facts: &AstFacts,
    check_handlers: bool,
    errors: &mut Vec<ExprError>,
) {
    let mut declarations = HashMap::new();
    let mut body_started = false;
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        match node.kind() {
            "source_file" | "preprocessor" => {
                let mut cursor = node.walk();
                let start = pending.len();
                pending.extend(node.named_children(&mut cursor));
                pending[start..].reverse();
            }
            "procedure_definition" | "function_definition" => {
                let Some(name) = node.child_by_field_name("name") else {
                    continue;
                };
                if body_started {
                    report(
                        src,
                        name.start_byte(),
                        ExprErrorKind::DeclarationAfterStatement,
                        "Определения процедур и функций должны размещаться перед операторами тела модуля.".into(),
                        errors,
                    );
                }
                if let Ok(text) = name.utf8_text(src.as_bytes()) {
                    // A callback can also be an exported function. A second
                    // definition in another compilation branch may be exported.
                    let exported = node.child_by_field_name("export").is_some();
                    *declarations.entry(text.to_lowercase()).or_insert(false) |= exported;
                }
            }
            "var_statement" | "var_definition" => {}
            // A conditional statement may disappear in the target context.
            kind if kind.ends_with("_statement")
                && !facts
                    .preproc_regions
                    .iter()
                    .any(|&(a, b)| (a..b).contains(&node.start_byte())) =>
            {
                body_started = true;
            }
            _ => {}
        }
    }
    if !check_handlers {
        return;
    }
    for new in &facts.news {
        let Some((start, end)) = new.first_string else {
            continue;
        };
        if !matches!(
            new.type_name.to_lowercase().as_str(),
            "описаниеоповещения" | "notifydescription"
        ) {
            continue;
        }
        let Some(call) = root.descendant_for_byte_range(new.byte, end) else {
            continue;
        };
        let Some(args) = call.child_by_field_name("arguments") else {
            continue;
        };
        let mut cursor = args.walk();
        let mut values = args.named_children(&mut cursor).filter(|n| !n.is_extra());
        let Some(first) = values.next() else { continue };
        let Some(receiver) = values.next() else {
            continue;
        };
        if first.byte_range() != (start..end)
            || !matches!(
                receiver
                    .utf8_text(src.as_bytes())
                    .unwrap_or_default()
                    .to_lowercase()
                    .as_str(),
                "этотобъект" | "этаформа" | "thisobject" | "thisform"
            )
        {
            continue;
        }
        let Some(name) = src
            .get(start..end)
            .and_then(|s| s.strip_prefix('"'))
            .and_then(|s| s.strip_suffix('"'))
        else {
            continue;
        };
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let key = name.to_lowercase();
        let (kind, message) = match declarations.get(&key) {
            Some(true) => continue,
            Some(false) => (
                ExprErrorKind::NonExportedNotificationHandler,
                format!("Обработчик оповещения '{name}' должен быть экспортным. Добавьте Экспорт."),
            ),
            None if facts.declarations.contains(&key) || root.has_error() => continue,
            _ => (
                ExprErrorKind::UnknownNotificationHandler,
                format!("В модуле нет обработчика оповещения '{name}'."),
            ),
        };
        report(src, start + 1, kind, message, errors);
    }
}

fn report(
    src: &str,
    byte: usize,
    kind: ExprErrorKind,
    message: String,
    errors: &mut Vec<ExprError>,
) {
    let (line, col) = pos_at(src, byte);
    errors.push(ExprError::new_with_confidence(
        line,
        col,
        kind,
        message,
        Confidence::High,
        None,
        Vec::new(),
    ));
}

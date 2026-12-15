use super::Review;
use crate::query_rules::{for_each_query, schema_of};
use crate::symbols::SymbolSource;
use bsl_parse::QueryText;
use sdbl_parse::{is_register, is_virtual_table, MetaTable, Package, Query, Table};
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq)]
enum FieldType {
    Reference,
    /// Метаданные подтверждают единственный тип ссылки прикладного поля.
    Specific,
    Composite,
    Unknown,
}

fn is_ref(s: &str) -> bool {
    s.split('.').next().is_some_and(|kind| {
        (kind.ends_with("ссылка") || kind.ends_with("ref"))
            && !matches!(kind, "перечислениессылка" | "enumref")
    })
}

impl Review<'_> {
    fn field_type(
        &mut self,
        meta: &MetaTable,
        field: &str,
        symbols: Option<&dyn SymbolSource>,
    ) -> FieldType {
        let name = field.to_lowercase();
        let register = is_register(&meta.kind);
        if register && matches!(name.as_str(), "регистратор" | "recorder") {
            // Число регистраторов зависит от конфигурации.
            return FieldType::Composite;
        }
        if !register && matches!(name.as_str(), "ссылка" | "ref" | "родитель" | "parent")
        {
            return FieldType::Reference;
        }
        if meta.sub_table.is_some() && !register {
            return FieldType::Unknown;
        }
        let types = self
            .field_types
            .entry((meta.kind.to_lowercase(), meta.name.to_lowercase()))
            .or_insert_with(|| {
                schema_of(symbols, meta)
                    .map(|s| s.field_types)
                    .unwrap_or_default()
            });
        let Some(ty) = types.get(&name) else {
            return FieldType::Unknown;
        };
        if ty.split('|').map(str::trim).any(is_ref) {
            if ty.contains('|')
                || matches!(
                    ty.as_str(),
                    "любаяссылка" | "anyref" | "документссылка" | "справочникссылка"
                )
            {
                return FieldType::Composite;
            }
            return FieldType::Specific;
        }
        FieldType::Unknown
    }
}

fn resolve<'a>(query: &'a Query, path: &[String]) -> Option<(&'a MetaTable, usize)> {
    let head = path.first()?.to_lowercase();
    let mut sources = query.all_sources();
    let first = sources.next()?;
    let single = sources.next().is_none();
    for source in query.all_sources() {
        let Table::Meta(meta) = &source.table else {
            continue;
        };
        let alias = source.alias.as_ref().map_or(&meta.name, |a| &a.name);
        if path.len() > 1 && alias.to_lowercase() == head {
            return Some((meta, 1));
        }
    }
    if single {
        if let Table::Meta(meta) = &first.table {
            return Some((meta, 0));
        }
    }
    None
}

impl Review<'_> {
    pub(crate) fn check_package(
        &mut self,
        text: &QueryText,
        package: &Package,
        symbols: Option<&dyn SymbolSource>,
    ) {
        for_each_query(package, &mut |query| self.check_query(text, query, symbols));
        // Только результат последней выборки, без неоднозначных типов UNION.
        let Some(query) = package.queries.last() else {
            return;
        };
        if query.into.is_some() || package.queries.iter().any(|q| q.has_union_continuation) {
            return;
        }
        let mut refs = HashSet::new();
        for (path, alias) in &query.projections {
            if let Some((meta, i)) = resolve(query, path) {
                if path.len() == i + 1
                    && self.field_type(meta, &path[i], symbols) != FieldType::Unknown
                {
                    refs.insert(alias.to_lowercase());
                }
            }
        }
        if !refs.is_empty() {
            self.projections.insert(text.byte, refs);
        }
    }

    fn check_query(&mut self, text: &QueryText, query: &Query, symbols: Option<&dyn SymbolSource>) {
        let pos = |offset| text.map_offset(offset);
        if let Some(offset) = query.select.as_ref().and_then(|s| s.wildcard_offset) {
            self.report(
                pos(offset),
                "select_all_fields",
                729,
                "Запрошены все поля источника.",
                "Проверьте потребителей результата и перечислите необходимые поля.",
            );
        }
        for join in &query.joins {
            if let Table::Meta(meta) = &join.source.table {
                if is_register(&meta.kind)
                    && meta.sub_table.as_deref().is_some_and(is_virtual_table)
                {
                    self.report(pos(meta.offset),"join_with_virtual_table",655,
                        "Присоединена виртуальная таблица регистра.",
                        "Сравните план с вариантом отбора по ключам и материализации во временной таблице.");
                }
            }
            if let Some(offset) = join.on.as_ref().and_then(|on| on.subquery_offset) {
                self.report(pos(offset),"subquery_in_join_condition",656,
                    "Подзапрос в условии соединения ПО.",
                    "Подготовьте ключи заранее, сохранив кратность строк и семантику внешнего соединения.");
            }
        }
        let predicates = query
            .filter
            .iter()
            .chain(query.joins.iter().filter_map(|j| j.on.as_ref()));
        for predicate in predicates {
            if let Some(offset) = predicate.transformed_field {
                self.report(
                    pos(offset),
                    "computed_filter_field",
                    658,
                    "В сравнении преобразуется поле таблицы. Это может мешать поиску по индексу.",
                    "Сравните исходное поле с вычисленной границей или диапазоном. Проверьте план.",
                );
            }
        }
        let fields = query
            .select
            .iter()
            .chain(&query.filter)
            .chain(query.joins.iter().filter_map(|j| j.on.as_ref()))
            .flat_map(|c| &c.fields)
            .chain(&query.extra_fields);
        for field in fields {
            if field.path.len() < 2 {
                continue;
            }
            let Some((meta, i)) = resolve(query, &field.path) else {
                continue;
            };
            let path = &field.path[i..];
            if path.len() < 2 {
                continue;
            }
            let ty = self.field_type(meta, &path[0], symbols);
            if ty == FieldType::Unknown {
                continue;
            }
            if path.len() == 2 && matches!(path[1].to_lowercase().as_str(), "ссылка" | "ref")
            {
                self.report(pos(field.offset),"redundant_ref",654,
                    format!("Лишнее разыменование {}.",field.path.join(".")),
                    "Проверьте возможность сравнивать само ссылочное поле с учётом NULL и прав доступа.");
            } else if ty == FieldType::Composite {
                self.report(
                    pos(field.offset),
                    "composite_ref_dereference",
                    654,
                    format!(
                        "Для {} возможны соединения с несколькими таблицами.",
                        field.path.join(".")
                    ),
                    "Проверьте состав типов. Если требуется только один тип, рассмотрите ВЫРАЗИТЬ.",
                );
            } else if ty == FieldType::Specific {
                self.report(
                    pos(field.offset),
                    "single_ref_dereference",
                    654,
                    format!(
                        "Поле {} читается через ссылку одного типа. Возможно неявное соединение.",
                        field.path.join(".")
                    ),
                    "Проверьте, нельзя ли взять поле из уже присоединённой таблицы. Сравните планы.",
                );
            }
        }
    }
}

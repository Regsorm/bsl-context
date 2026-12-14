//! Рекурсивный спуск по подмножеству языка запросов.
//!
//! Главное свойство: **непонятое молчит**. Парсер не является проверкой
//! синтаксиса — полной грамматики у него нет, и запрос, который он не осилил,
//! обязан приводить к `Err`, а не к наполовину разобранному дереву. Правило,
//! построенное на половине дерева, выдаёт находки на ровном месте.

use crate::ast::*;
use crate::lexer::{tokenize, Kind, Kw, Token};

/// Причина отказа с координатой в тексте запроса.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ParseError {
    pub message: String,
    pub offset: usize,
}

type Result<T> = std::result::Result<T, ParseError>;

/// Предел вложенности подзапросов. Реальные запросы не уходят глубже
/// нескольких уровней; ограничение защищает от переполнения стека на
/// испорченном тексте.
const MAX_DEPTH: usize = 32;

/// Виды метаданных, которые могут стоять источником запроса. Список стабилен и
/// мал — тянуть его из конфигурации незачем.
const META_KINDS: &[(&str, &str)] = &[
    ("СПРАВОЧНИК", "CATALOG"),
    ("ДОКУМЕНТ", "DOCUMENT"),
    ("ЖУРНАЛДОКУМЕНТОВ", "DOCUMENTJOURNAL"),
    ("КОНСТАНТА", "CONSTANT"),
    ("ПЕРЕЧИСЛЕНИЕ", "ENUM"),
    ("ПЛАНВИДОВХАРАКТЕРИСТИК", "CHARTOFCHARACTERISTICTYPES"),
    ("ПЛАНСЧЕТОВ", "CHARTOFACCOUNTS"),
    ("ПЛАНВИДОВРАСЧЕТА", "CHARTOFCALCULATIONTYPES"),
    ("РЕГИСТРСВЕДЕНИЙ", "INFORMATIONREGISTER"),
    ("РЕГИСТРНАКОПЛЕНИЯ", "ACCUMULATIONREGISTER"),
    ("РЕГИСТРБУХГАЛТЕРИИ", "ACCOUNTINGREGISTER"),
    ("РЕГИСТРРАСЧЕТА", "CALCULATIONREGISTER"),
    ("БИЗНЕСПРОЦЕСС", "BUSINESSPROCESS"),
    ("ЗАДАЧА", "TASK"),
    ("ПЛАНОБМЕНА", "EXCHANGEPLAN"),
    ("ПОСЛЕДОВАТЕЛЬНОСТЬ", "SEQUENCE"),
    ("КРИТЕРИЙОТБОРА", "FILTERCRITERION"),
    ("ВНЕШНИЙИСТОЧНИКДАННЫХ", "EXTERNALDATASOURCE"),
];

fn is_meta_kind(word: &str) -> bool {
    let up = word.to_uppercase();
    META_KINDS.iter().any(|(ru, en)| *ru == up || *en == up)
}

/// Ключевые слова, начинающие секцию запроса. На них останавливается глотание
/// выражений: иначе список полей выборки съел бы весь запрос.
const SECTION_KEYWORDS: &[Kw] = &[
    Kw::Select,
    Kw::Into,
    Kw::From,
    Kw::Where,
    Kw::GroupBy,
    Kw::Having,
    Kw::OrderBy,
    Kw::Totals,
    Kw::IndexBy,
    Kw::Union,
    Kw::Join,
    Kw::Left,
    Kw::Right,
    Kw::Full,
    Kw::Inner,
    Kw::ForUpdate,
    Kw::AutoOrder,
];
// `Kw::On` в списке сознательно отсутствует: в секции `ИТОГИ … ПО …` он не
// начинает новую секцию, и остановка на нём обрывала бы разбор всего пакета.

/// Ключевые слова, которые не могут оказаться именем: они задают структуру
/// запроса, и принять их за алиас значит потерять секцию.
const STRUCTURAL: &[Kw] = &[
    Kw::Select,
    Kw::From,
    Kw::Into,
    Kw::Where,
    Kw::GroupBy,
    Kw::Having,
    Kw::OrderBy,
    Kw::Totals,
    Kw::IndexBy,
    Kw::Union,
    Kw::Join,
    Kw::Left,
    Kw::Right,
    Kw::Full,
    Kw::Inner,
    Kw::Outer,
    Kw::On,
    Kw::As,
];

/// Может ли лексема стоять именем.
///
/// Однобуквенные алиасы `В`, `И`, `НЕ` совпадают с ключевыми словами
/// (`IN`, `AND`, `NOT`), и без этой поблажки `СОЕДИНЕНИЕ ВТ КАК В ПО В.Поле = …`
/// обрывает разбор всего пакета.
fn is_name_like(token: &Token) -> bool {
    match token.kind {
        Kind::Ident => true,
        Kind::Keyword(kw) => !STRUCTURAL.contains(&kw),
        _ => false,
    }
}

pub struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
}

/// Разобрать текст запроса.
///
/// `Err` означает «я это не понял» и обязан приводить к молчанию правил, а не к
/// диагностике: непонятый запрос — вина парсера, а не автора кода.
pub fn parse(src: &str) -> Result<Package> {
    let tokens = tokenize(src).map_err(|e| ParseError {
        message: e.message,
        offset: e.offset,
    })?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        depth: 0,
    };
    parser.parse_package()
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn offset(&self) -> usize {
        self.peek().map(|t| t.offset).unwrap_or_else(|| {
            // Конец текста: смещение за последней лексемой, а не 0 — иначе
            // ошибка на EOF указывала бы на начало запроса.
            self.tokens
                .last()
                .map(|t| t.offset + t.text.len())
                .unwrap_or(0)
        })
    }

    fn bump(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.pos).cloned();
        if token.is_some() {
            self.pos += 1;
        }
        token
    }

    fn eat_kw(&mut self, kw: Kw) -> bool {
        if self.peek().is_some_and(|t| t.is(kw)) {
            self.pos += 1;
            return true;
        }
        false
    }

    fn eat_punct(&mut self, c: char) -> bool {
        if self.peek().is_some_and(|t| t.is_punct(c)) {
            self.pos += 1;
            return true;
        }
        false
    }

    fn at_kw(&self, kw: Kw) -> bool {
        self.peek().is_some_and(|t| t.is(kw))
    }

    fn err<T>(&self, message: &str) -> Result<T> {
        Err(ParseError {
            message: message.to_string(),
            offset: self.offset(),
        })
    }

    fn parse_package(&mut self) -> Result<Package> {
        let mut queries = Vec::new();

        while self.peek().is_some() {
            // Пустые операторы между запросами пакета.
            if self.eat_punct(';') {
                continue;
            }
            queries.push(self.parse_query()?);
        }

        if queries.is_empty() {
            return self.err("пакет не содержит запросов");
        }
        attach_union_indexes(&mut queries);
        Ok(Package { queries })
    }

    fn parse_query(&mut self) -> Result<Query> {
        let offset = self.offset();

        // `УНИЧТОЖИТЬ ВТ` — отдельный вид оператора пакета.
        if self.eat_kw(Kw::Drop) {
            let name = self.parse_name()?;
            return Ok(Query {
                offset,
                drop_table: Some(name),
                ..Default::default()
            });
        }

        if !self.eat_kw(Kw::Select) {
            return self.err("ожидалось ВЫБРАТЬ");
        }

        let mut query = Query {
            offset,
            ..Default::default()
        };

        self.eat_kw(Kw::Allowed);
        self.eat_kw(Kw::Distinct);
        if self.eat_kw(Kw::Top) {
            // Число после ПЕРВЫЕ обязательно: `ВЫБРАТЬ ПЕРВЫЕ ИЗ Т` — битый
            // запрос, и принять `ИЗ` за число значит молча потерять источник.
            if self.peek().is_some_and(|t| t.kind == Kind::Number) {
                self.bump();
            } else {
                return self.err("после ПЕРВЫЕ ожидалось число");
            }
        }

        // Список полей выборки глотается, но имена полей сохраняются: по ним
        // правила понимают, какие поля источника запросу нужны. Пустой список
        // (`ВЫБРАТЬ` и сразу секция) — не запрос.
        let start = self.pos;
        let select = self.parse_condition()?;
        query.projections = projections(&self.tokens[start..self.pos]);
        if select.is_empty {
            return self.err("пустой список выборки");
        }
        query.select = Some(select);

        if self.eat_kw(Kw::Into) {
            query.into = Some(self.parse_name()?);
        }

        if self.eat_kw(Kw::From) {
            query.sources.push(self.parse_source()?);
            while self.eat_punct(',') {
                query.sources.push(self.parse_source()?);
            }
            self.parse_joins(&mut query)?;
        }

        if self.eat_kw(Kw::Where) {
            let filter = self.parse_condition()?;
            if filter.is_empty {
                return self.err("пустое условие ГДЕ");
            }
            query.filter = Some(filter);
        }

        // Секции, которые правилам безразличны, — но их поля сохраняем:
        // проверке «физическая таблица регистра» важно, не используются ли
        // там поля, существующие только в таблице движений.
        loop {
            if self.eat_kw(Kw::GroupBy)
                || self.eat_kw(Kw::Having)
                || self.eat_kw(Kw::OrderBy)
                || self.eat_kw(Kw::Totals)
                || self.eat_kw(Kw::ForUpdate)
                || self.eat_kw(Kw::AutoOrder)
            {
                let section = self.parse_condition()?;
                query.extra_fields.extend(section.fields);
                continue;
            }
            break;
        }

        if self.eat_kw(Kw::IndexBy) {
            // `ИНДЕКСИРОВАТЬ ПО НАБОРАМ ((А, Б), (Б))` — составной индекс.
            // Правилам важно, что индекс задан; поля берём все, какие названы.
            let by_sets = self
                .peek()
                .is_some_and(|t| matches!(t.text.to_uppercase().as_str(), "НАБОРАМ" | "SETS"));
            if by_sets {
                self.pos += 1;
                for param in self.parse_call_params()? {
                    for field in param.fields {
                        query.index_fields.push(Named {
                            name: field.path.join("."),
                            offset: field.offset,
                        });
                    }
                }
            } else {
                query.index_fields.push(self.parse_path_name()?);
                while self.eat_punct(',') {
                    query.index_fields.push(self.parse_path_name()?);
                }
            }
        }

        // `ОБЪЕДИНИТЬ` соединяет выборки; каждая разбирается как отдельный
        // запрос пакета — правила смотрят на источники, а не на объединение.
        if self.eat_kw(Kw::Union) {
            self.eat_kw(Kw::All);
            // `ОБЪЕДИНИТЬ` без следующей выборки — оборванный запрос; саму
            // следующую выборку разбирает внешний контекст (пакет/подзапрос).
            if !self.at_kw(Kw::Select) {
                return self.err("после ОБЪЕДИНИТЬ ожидалось ВЫБРАТЬ");
            }
            query.has_union_continuation = true;
        }

        Ok(query)
    }

    fn parse_joins(&mut self, query: &mut Query) -> Result<()> {
        loop {
            let offset = self.offset();
            let kind = if self.at_kw(Kw::Left) {
                self.pos += 1;
                JoinKind::Left
            } else if self.at_kw(Kw::Right) {
                self.pos += 1;
                JoinKind::Right
            } else if self.at_kw(Kw::Full) {
                self.pos += 1;
                JoinKind::Full
            } else if self.at_kw(Kw::Inner) {
                self.pos += 1;
                JoinKind::Inner
            } else if self.at_kw(Kw::Join) {
                JoinKind::Inner
            } else {
                return Ok(());
            };

            self.eat_kw(Kw::Outer);
            if !self.eat_kw(Kw::Join) {
                return self.err("ожидалось СОЕДИНЕНИЕ");
            }

            let source = self.parse_source()?;
            let on = if self.eat_kw(Kw::On) {
                Some(self.parse_condition()?)
            } else {
                None
            };

            query.joins.push(Join {
                kind,
                source,
                on,
                offset,
            });
        }
    }

    fn parse_source(&mut self) -> Result<Source> {
        // Подзапрос в источнике.
        if self.at_punct('(') {
            self.pos += 1;
            if self.depth >= MAX_DEPTH {
                return self.err("слишком глубокая вложенность подзапросов");
            }
            if !self.at_kw(Kw::Select) {
                return self.err("в источнике ожидался подзапрос");
            }
            self.depth += 1;
            let parsed = self.parse_subquery_queries();
            // Счётчик глубины обязан вернуться даже при ошибке: иначе
            // восстановление после `Err` упрётся в исчерпанный лимит.
            self.depth -= 1;
            let queries = parsed?;
            if !self.eat_punct(')') {
                return self.err("не закрыта скобка подзапроса");
            }
            let alias = self.parse_alias()?;
            return Ok(Source {
                table: Table::Subquery(Box::new(Package { queries })),
                alias,
            });
        }

        // Имя таблицы, переданное параметром.
        if let Some(token) = self.peek() {
            if token.kind == Kind::Param {
                let named = Named {
                    name: token.text.clone(),
                    offset: token.offset,
                };
                self.pos += 1;
                let alias = self.parse_alias()?;
                return Ok(Source {
                    table: Table::Parameter(named),
                    alias,
                });
            }
        }

        let offset = self.offset();
        let mut parts = vec![self.parse_ident()?];
        while self.at_punct('.') {
            self.pos += 1;
            parts.push(self.parse_ident()?);
        }

        let table = if is_meta_kind(&parts[0]) && parts.len() >= 2 {
            // Составной путь (`ВнешнийИсточникДанных.<Ист>.Таблица.<Табл>` или
            // куб с измерениями) в подмножество не входит — но `Err` здесь
            // стоил бы молчания ВСЕХ правил по этому тексту, а не только по
            // этому источнику. Отдаём `Unknown`: потребитель обязан такой
            // источник пропускать (см. `Table::Unknown`).
            if parts.len() > 3 {
                if self.at_punct('(') {
                    // Скобки съедаем, чтобы не сбить разбор остального запроса.
                    self.parse_call_params()?;
                }
                Table::Unknown(Named {
                    name: parts.last().cloned().unwrap_or_default(),
                    offset,
                })
            } else {
                // `MetaTable` хранит ровно три сегмента.
                let mut meta = MetaTable {
                    kind: parts[0].clone(),
                    name: parts[1].clone(),
                    sub_table: parts.get(2).cloned(),
                    params: Vec::new(),
                    has_parens: false,
                    offset,
                };
                if self.at_punct('(') {
                    meta.has_parens = true;
                    meta.params = self.parse_call_params()?;
                }
                Table::Meta(meta)
            }
        } else {
            // Скобки после имени, не являющегося метаданными, — это уже не
            // таблица, а что-то, чего подмножество не знает.
            if self.at_punct('(') {
                return self.err("непонятный источник со скобками");
            }
            Table::Temp(Named {
                name: parts.join("."),
                offset,
            })
        };

        let alias = self.parse_alias()?;
        Ok(Source { table, alias })
    }

    /// Выборки внутри скобок подзапроса: первая плюс присоединённые через
    /// `ОБЪЕДИНИТЬ`. Вызывается при уже увеличенном `depth`.
    fn parse_subquery_queries(&mut self) -> Result<Vec<Query>> {
        let mut queries = vec![self.parse_query()?];
        // `ОБЪЕДИНИТЬ` внутри скобок: `parse_query` уже снял само слово,
        // осталось разобрать следующую выборку.
        while self.at_kw(Kw::Select) {
            queries.push(self.parse_query()?);
        }
        attach_union_indexes(&mut queries);
        Ok(queries)
    }

    /// Алиас источника: `КАК Имя` либо просто имя следом.
    ///
    /// `КАК` без имени — ошибка: молча оставить алиас пустым значит потерять
    /// часть синтаксиса и дать правилам неверную картину запроса.
    fn parse_alias(&mut self) -> Result<Option<Named>> {
        if self.eat_kw(Kw::As) {
            // После `КАК` стоит имя, даже если оно совпало с ключевым словом.
            if let Some(token) = self.peek() {
                if is_name_like(token) {
                    let named = Named {
                        name: token.text.clone(),
                        offset: token.offset,
                    };
                    self.pos += 1;
                    return Ok(Some(named));
                }
            }
            return self.err("после КАК ожидалось имя");
        }
        if let Some(token) = self.peek() {
            if token.kind == Kind::Ident {
                let named = Named {
                    name: token.text.clone(),
                    offset: token.offset,
                };
                self.pos += 1;
                return Ok(Some(named));
            }
        }
        Ok(None)
    }

    fn parse_ident(&mut self) -> Result<String> {
        // Заготовка под `СтрШаблон`: `ИЗ Документ.%1 КАК Т`. Настоящее имя
        // подставляется в рантайме, и правила про метаданные обязаны такие
        // имена пропускать — но остальной запрос разбирается как обычно.
        if self.at_punct('%') {
            if let Some(next) = self.tokens.get(self.pos + 1) {
                if next.kind == Kind::Number {
                    let text = format!("%{}", next.text);
                    self.pos += 2;
                    return Ok(text);
                }
            }
        }
        // Имя-шаблон из конструктора запроса: `ПОМЕСТИТЬ #ИмяТаблицы`.
        // Правила такие имена пропускают (`is_template_name`), но разбор
        // остального запроса ломать нельзя.
        if self.at_punct('#') {
            if let Some(next) = self.tokens.get(self.pos + 1) {
                if next.kind == Kind::Ident {
                    let text = format!("#{}", next.text);
                    self.pos += 2;
                    return Ok(text);
                }
            }
        }
        match self.peek() {
            Some(token) if token.kind == Kind::Ident => {
                let text = token.text.clone();
                self.pos += 1;
                Ok(text)
            }
            _ => self.err("ожидалось имя"),
        }
    }

    fn parse_name(&mut self) -> Result<Named> {
        let offset = self.offset();
        let name = self.parse_ident()?;
        Ok(Named { name, offset })
    }

    /// Имя, возможно квалифицированное точкой: поля `ИНДЕКСИРОВАТЬ ПО` в
    /// типовых пишут вместе с алиасом источника (`Таблица.Аналитика`).
    fn parse_path_name(&mut self) -> Result<Named> {
        let offset = self.offset();
        let mut parts = vec![self.parse_ident()?];
        while self.at_punct('.') {
            self.pos += 1;
            parts.push(self.parse_ident()?);
        }
        Ok(Named {
            name: parts.join("."),
            offset,
        })
    }

    fn at_punct(&self, c: char) -> bool {
        self.peek().is_some_and(|t| t.is_punct(c))
    }

    /// Разобрать скобки вызова, разделив содержимое по запятым верхнего уровня.
    ///
    /// `Err` — скобки не закрыты: иначе остаток текста (в том числе следующий
    /// оператор пакета) был бы проглочен как содержимое вызова.
    fn parse_call_params(&mut self) -> Result<Vec<Condition>> {
        let mut params = Vec::new();
        if !self.eat_punct('(') {
            return Ok(params);
        }

        let mut depth = 1usize;
        let mut current = Condition {
            offset: self.offset(),
            ..Default::default()
        };
        let mut path: Vec<String> = Vec::new();
        let mut path_offset = 0usize;
        let mut after_dot = false;

        while let Some(token) = self.peek().cloned() {
            if token.is_punct('(') {
                depth += 1;
            } else if token.is_punct(')') {
                depth -= 1;
                if depth == 0 {
                    self.pos += 1;
                    break;
                }
            }

            if depth == 1 && token.is_punct(',') {
                flush_path(&mut path, path_offset, &mut current);
                params.push(std::mem::take(&mut current));
                current.offset = token.offset;
                after_dot = false;
                self.pos += 1;
                continue;
            }

            current.is_empty = false;
            if token.is(Kw::Or) {
                current.has_or = true;
                // Внутри скобок вызова верхним уровнем считается сам параметр.
                if depth == 1 {
                    current.has_top_level_or = true;
                }
            }
            let next_is_dot = self
                .tokens
                .get(self.pos + 1)
                .is_some_and(|t| t.is_punct('.'));
            collect_field(
                &token,
                next_is_dot,
                false,
                &mut path,
                &mut path_offset,
                &mut after_dot,
                &mut current,
            );
            self.pos += 1;
        }

        if depth > 0 {
            return self.err("не закрыта скобка в параметрах");
        }

        flush_path(&mut path, path_offset, &mut current);
        if !current.is_empty || !params.is_empty() {
            params.push(current);
        }
        Ok(params)
    }

    /// Проглотить условие, сохранив упомянутые поля и наличие `ИЛИ`.
    ///
    /// `Err` — условие оборвалось на незакрытой скобке: продолжение текста
    /// (например, следующий оператор пакета) иначе было бы проглочено.
    fn parse_condition(&mut self) -> Result<Condition> {
        let start = self.pos;
        // После ПО может идти другой источник через запятую. Подзапрос
        // в его параметрах уже не относится к условию соединения.
        let mut first_expression = true;
        let mut condition = Condition {
            offset: self.offset(),
            ..Default::default()
        };
        let mut path: Vec<String> = Vec::new();
        let mut path_offset = 0usize;
        let mut after_dot = false;
        let mut prev_was_as = false;
        let mut depth = 0usize;

        while let Some(token) = self.peek().cloned() {
            if token.is_punct('(') {
                depth += 1;
            } else if token.is_punct(')') {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            } else if token.is_punct(';') && depth == 0 {
                break;
            } else if depth == 0 {
                if token.is_punct(',') {
                    first_expression = false;
                }
                if let Kind::Keyword(kw) = token.kind {
                    if SECTION_KEYWORDS.contains(&kw) {
                        break;
                    }
                }
            } else if token.is(Kw::Select) {
                // Подзапрос внутри скобок: его поля принадлежат другому
                // источнику и в fields внешнего условия попадать не должны.
                // Флаг has_subquery сигналит потребителю «поля неполны».
                condition.has_subquery = true;
                if first_expression {
                    condition.subquery_offset.get_or_insert(token.offset);
                }
                let outer = depth;
                self.pos += 1;
                while let Some(t) = self.peek() {
                    if t.is_punct('(') {
                        depth += 1;
                    } else if t.is_punct(')') {
                        if depth == outer {
                            // Закрылась скобка, внутри которой был подзапрос.
                            depth -= 1;
                            self.pos += 1;
                            break;
                        }
                        depth -= 1;
                    }
                    self.pos += 1;
                }
                prev_was_as = false;
                continue;
            }

            condition.is_empty = false;
            if token.is(Kw::Or) {
                condition.has_or = true;
                if depth == 0 {
                    condition.has_top_level_or = true;
                }
            }
            if token.is_punct('*') && depth == 0 {
                // Джокер состава полей (`ВЫБРАТЬ *`, `ВЫБРАТЬ Т.*`,
                // `ВЫБРАТЬ ПЕРВЫЕ 10 *`), а не умножение и не аргумент
                // `КОЛИЧЕСТВО(*)`. Признак — справа нет операнда: у умножения он
                // есть всегда (`Т.А * 2`, `Т.А * -1`), у вызова — скобка, у
                // джокера — запятая, ключевое слово или конец условия. Иначе
                // `ВЫБРАТЬ КОЛИЧЕСТВО(*)` глушило правило о физической таблице
                // регистра — состав полей «неизвестен», хотя он известен.
                let next_is_operand = self.tokens.get(self.pos + 1).is_some_and(|t| {
                    matches!(t.kind, Kind::Ident | Kind::Number | Kind::Str | Kind::Param)
                        || t.is_punct('.')
                        || t.is_punct('(')
                        || t.is_punct('+')
                        || t.is_punct('-')
                });
                if !next_is_operand {
                    condition.has_star = true;
                    condition.wildcard_offset.get_or_insert(token.offset);
                }
            }
            let next_is_dot = self
                .tokens
                .get(self.pos + 1)
                .is_some_and(|t| t.is_punct('.'));
            let is_alias = prev_was_as;
            prev_was_as = token.is(Kw::As);
            collect_field(
                &token,
                next_is_dot,
                is_alias,
                &mut path,
                &mut path_offset,
                &mut after_dot,
                &mut condition,
            );
            self.pos += 1;
        }

        if depth > 0 {
            return self.err("не закрыта скобка в условии");
        }

        flush_path(&mut path, path_offset, &mut condition);
        condition.transformed_field = transformed_field(&self.tokens[start..self.pos]);
        Ok(condition)
    }
}

/// Only direct fields can carry their source type into a query result.
/// Do not infer the result of an aggregate, cast, or another expression.
fn projections(tokens: &[Token]) -> Vec<(Vec<String>, String)> {
    let mut result = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for end in 0..=tokens.len() {
        if let Some(t) = tokens.get(end) {
            if t.is_punct('(') {
                depth += 1;
            }
            if t.is_punct(')') {
                depth = depth.saturating_sub(1);
            }
            if depth != 0 || !t.is_punct(',') {
                continue;
            }
        }
        let column = &tokens[start..end];
        start = end + 1;
        let (path, alias) = match column {
            [path @ .., kw, alias] if kw.is(Kw::As) => (path, Some(alias)),
            _ => (column, None),
        };
        let Some(last) = path.last() else { continue };
        if path.len() % 2 == 1
            && path.iter().enumerate().all(|(i, t)| {
                if i % 2 == 0 {
                    matches!(t.kind, Kind::Ident | Kind::Keyword(_))
                } else {
                    t.is_punct('.')
                }
            })
        {
            result.push((
                path.iter().step_by(2).map(|t| t.text.clone()).collect(),
                alias.unwrap_or(last).text.clone(),
            ));
        }
    }
    result
}

fn transformed_field(tokens: &[Token]) -> Option<usize> {
    // Limit this heuristic to simple comparisons against a constant or parameter.
    // Avoid correlated subqueries, aggregate expressions and supplementary filters.
    if tokens
        .iter()
        .any(|t| t.is(Kw::And) || t.is(Kw::Or) || t.is(Kw::Select))
    {
        return None;
    }
    let eq = tokens.iter().position(|t| t.is_punct('='))?;
    let (a, b) = (&tokens[..eq], &tokens[eq + 1..]);
    let constant = |side: &[Token]| matches!(side, [t] if matches!(t.kind, Kind::Param | Kind::Number | Kind::Str));
    let expr = if constant(b) {
        a
    } else if constant(a) {
        b
    } else {
        return None;
    };
    if !expr
        .windows(3)
        .any(|w| w[1].is_punct('.') && w[2].kind == Kind::Ident)
    {
        return None;
    }
    let head = expr.first()?;
    let function = expr.get(1).is_some_and(|t| t.is_punct('('))
        && matches!(
            head.text.to_lowercase().as_str(),
            "год"
                | "year"
                | "месяц"
                | "month"
                | "день"
                | "day"
                | "началопериода"
                | "beginofperiod"
                | "конецпериода"
                | "endofperiod"
                | "врег"
                | "upper"
                | "нрег"
                | "lower"
                | "подстрока"
                | "substring"
        );
    let arithmetic = expr
        .iter()
        .any(|t| matches!(t.text.as_str(), "+" | "-" | "*" | "/"));
    (function || arithmetic).then_some(head.offset)
}

/// Накопить путь поля из лексем `Имя . Имя . Имя`.
///
/// `after_dot` обязателен: без него два имени подряд (`Товары Т` — источник и
/// его алиас) слиплись бы в один путь `Товары.Т`, которого в запросе нет.
///
/// `is_alias` — предыдущая лексема была `КАК`: имя после неё это алиас
/// выражения (`СУММА(Т.Кол) КАК Регистратор`), а не поле источника. Попадание
/// алиаса в `fields` даёт ложные срабатывания правил.
fn collect_field(
    token: &Token,
    next_is_dot: bool,
    is_alias: bool,
    path: &mut Vec<String>,
    path_offset: &mut usize,
    after_dot: &mut bool,
    condition: &mut Condition,
) {
    if is_alias {
        flush_path(path, *path_offset, condition);
        *after_dot = false;
        return;
    }
    // Ключевое слово рядом с точкой — это имя: `В.Ссылка`, `Т.В`. Само по себе
    // (`И`, `ИЛИ` между условиями) — оператор, и полем считаться не должно.
    let is_name = token.kind == Kind::Ident || (is_name_like(token) && (*after_dot || next_is_dot));
    if is_name {
        if !path.is_empty() && !*after_dot {
            flush_path(path, *path_offset, condition);
        }
        if path.is_empty() {
            *path_offset = token.offset;
        }
        path.push(token.text.clone());
        *after_dot = false;
        return;
    }
    if token.is_punct('.') && !path.is_empty() {
        *after_dot = true;
        return;
    }
    flush_path(path, *path_offset, condition);
    *after_dot = false;
}

/// `ИНДЕКСИРОВАТЬ ПО` при `ОБЪЕДИНИТЬ` стоит в тексте после ПОСЛЕДНЕЙ выборки
/// цепочки, а `ПОМЕСТИТЬ` — на первой: без переноса правило о неиндексированной
/// временной таблице срабатывало бы на корректном запросе.
fn attach_union_indexes(queries: &mut [Query]) {
    let mut i = 0;
    while i < queries.len() {
        if queries[i].into.is_some()
            && queries[i].has_union_continuation
            && queries[i].index_fields.is_empty()
        {
            let mut last = i;
            while last + 1 < queries.len() && queries[last].has_union_continuation {
                last += 1;
            }
            if last > i && !queries[last].index_fields.is_empty() {
                queries[i].index_fields = std::mem::take(&mut queries[last].index_fields);
            }
            i = last + 1;
            continue;
        }
        i += 1;
    }
}

fn flush_path(path: &mut Vec<String>, offset: usize, condition: &mut Condition) {
    if path.is_empty() {
        return;
    }
    condition.fields.push(Field {
        path: std::mem::take(path),
        offset,
    });
}

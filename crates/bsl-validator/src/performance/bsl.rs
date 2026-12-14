//! Однопроходный анализ локальных значений. Неизвестный получатель не считается
//! ссылкой. Сводка локальных вызовов строится отдельно, порядок методов не важен.
use super::Review;
use bsl_parse::AstFacts;
use std::collections::{HashMap, HashSet, VecDeque};
use tree_sitter::Node;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Value {
    Query(Option<usize>),
    Result(Option<usize>),
    Selection(Option<usize>),
    Reference,
    Text,
    Table,
    IndexedTable,
    RecordSet,
    Loaded(usize),
}

type Values = HashMap<String, Value>;

fn lower(node: Node, source: &str) -> String {
    source[node.byte_range()].to_lowercase()
}

fn child<'t>(node: Node<'t>, kind: &str) -> Option<Node<'t>> {
    let mut cursor = node.walk();
    let found = node.named_children(&mut cursor).find(|n| n.kind() == kind);
    found
}

fn bare(node: Node) -> Node {
    let mut node = node;
    while matches!(
        node.kind(),
        "expression" | "access" | "const_expression" | "parenthesized_expression"
    ) && node.named_child_count() == 1
    {
        node = node.named_child(0).unwrap();
    }
    node
}

fn receiver(call: Node) -> Option<Node> {
    let prev = call.prev_named_sibling()?;
    (prev.kind() == "access").then(|| bare(prev))
}

fn manager(node: Node, source: &str) -> Option<String> {
    let head = bare(node.named_child(0)?);
    if head.kind() != "identifier" || node.named_child(1)?.kind() != "property" {
        return None;
    }
    Some(lower(head, source))
}

fn lookup(method: &str) -> bool {
    matches!(
        method,
        "найтипокоду"
            | "найтипонаименованию"
            | "найтипономеру"
            | "найтипореквизиту"
            | "findbycode"
            | "findbydescription"
            | "findbynumber"
            | "findbyattribute"
    )
}

fn execute(method: &str) -> bool {
    matches!(
        method,
        "выполнить"
            | "execute"
            | "выполнитьпакет"
            | "executebatch"
            | "выполнитьпакетспромежуточнымиданными"
            | "executebatchwithintermediatedata"
    )
}

#[derive(Default)]
struct Procedure {
    name: String,
    directive: String,
    executes: bool,
    calls: Vec<(String, usize, bool)>,
}

// Для загрузки объекта учитываем все использования, включая передачу
// в другую процедуру, возврат, изменение свойства и вызов метода.
struct Load {
    field: Option<String>,
    escapes: bool,
}

#[derive(Default)]
struct State {
    vars: Values,
    loads: HashMap<usize, Load>,
    loops: Vec<(usize, usize)>,
    additions: HashSet<String>,
    // Присваивание внутри ветви нельзя считать достоверным после её конца.
    conditional: Vec<HashSet<String>>,
}

impl State {
    fn bind(&mut self, name: String, value: Option<Value>) {
        if let Some(changed) = self.conditional.last_mut() {
            changed.insert(name.clone());
        }
        if let Some(v) = value {
            self.vars.insert(name, v);
        } else {
            self.vars.remove(&name);
        }
    }
    fn in_loop(&self, node: Node) -> bool {
        self.loops
            .iter()
            .rev()
            .any(|&(start, end)| start <= node.start_byte() && node.end_byte() <= end)
    }
}

impl Review<'_> {
    fn query_in(&self, node: Node) -> Option<usize> {
        self.projections
            .range(node.byte_range())
            .next()
            .map(|(key, _)| *key)
    }

    fn value(&self, node: Node, vars: &Values) -> Option<Value> {
        let node = bare(node);
        let source = self.source;
        match node.kind() {
            "identifier" => vars.get(&lower(node, source)).copied(),
            "string" => Some(Value::Text),
            "new_expression" => match lower(node.child_by_field_name("type")?, source).as_str() {
                "запрос" | "query" => Some(Value::Query(self.query_in(node))),
                "таблицазначений" | "valuetable" => Some(Value::Table),
                _ => None,
            },
            "property_access" | "access" | "call_expression" => {
                let head = bare(node.named_child(0)?);
                let member = node.named_child(1)?;
                if member.kind() == "property" {
                    let Value::Selection(Some(key)) = vars.get(&lower(head, source))? else {
                        return None;
                    };
                    return self
                        .projections
                        .get(key)?
                        .contains(&lower(member, source))
                        .then_some(Value::Reference);
                }
                let name = lower(member.child_by_field_name("name")?, source);
                let method = name.as_str();
                if let Some(collection) = manager(head, source) {
                    match collection.as_str() {
                        "справочники" | "документы" | "catalogs" | "documents"
                            if lookup(method) || matches!(method, "получитьссылку" | "getref") =>
                        {
                            return Some(Value::Reference)
                        }
                        "регистрысведений"
                        | "регистрынакопления"
                        | "informationregisters"
                        | "accumulationregisters"
                            if matches!(method, "создатьнаборзаписей" | "createrecordset") =>
                        {
                            return Some(Value::RecordSet)
                        }
                        _ => {}
                    }
                }
                let base = if head.kind() == "identifier" {
                    vars.get(&lower(head, source)).copied()
                } else if matches!(method, "выбрать" | "select" | "выгрузить" | "unload")
                    && head
                        .named_child(0)
                        .is_some_and(|n| bare(n).kind() == "identifier")
                {
                    self.value(head, vars)
                } else {
                    None
                };
                match (base, method) {
                    (Some(Value::Query(key)), "выполнить" | "execute") => {
                        Some(Value::Result(key))
                    }
                    (Some(Value::Result(key)), "выбрать" | "select") => {
                        Some(Value::Selection(key))
                    }
                    (Some(Value::Result(_)), "выгрузить" | "unload") => Some(Value::Table),
                    (Some(Value::Reference), "получитьобъект" | "getobject") => {
                        Some(Value::Loaded(member.start_byte()))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn assign(&mut self, node: Node, state: &mut State) {
        let (Some(left), Some(right)) = (
            node.child_by_field_name("left"),
            node.child_by_field_name("right"),
        ) else {
            return;
        };
        let source = self.source;
        if left.kind() == "property_access" {
            if let (Some(base), Some(field)) = (left.named_child(0), left.named_child(1)) {
                let name = lower(base, source);
                if matches!(lower(field, source).as_str(), "текст" | "text")
                    && matches!(state.vars.get(&name), Some(Value::Query(_)))
                {
                    state.bind(name, Some(Value::Query(self.query_in(right))));
                }
            }
            return;
        }
        let name = lower(left, source);
        let rhs = bare(right);
        let mut value = self.value(rhs, &state.vars);
        if state.in_loop(node)
            && state.vars.get(&name) == Some(&Value::Text)
            && rhs.kind() == "binary_expression"
            && rhs
                .child_by_field_name("operator")
                .is_some_and(|op| lower(op, source) == "+")
        {
            let mut first = rhs;
            while let Some(lhs) = first.child_by_field_name("left") {
                first = bare(lhs);
            }
            if lower(first, source) == name {
                self.report(left.start_byte(),"string_append_in_loop",782,"Строка многократно наращивается в цикле.",
                    "При большом числе фрагментов соберите массив и вызовите СтрСоединить после цикла.");
                value = Some(Value::Text);
            }
        }
        if let Some(Value::Loaded(key)) = value {
            state.loads.entry(key).or_insert(Load {
                field: None,
                escapes: false,
            });
        }
        state.bind(name, value);
    }

    fn property(&mut self, node: Node, state: &mut State) {
        let (Some(base), Some(field)) = (node.named_child(0), node.named_child(1)) else {
            return;
        };
        if field.kind() != "property" {
            return;
        }
        let name = lower(field, self.source);
        if let Some(Value::Loaded(key)) = self.value(base, &state.vars) {
            if let Some(load) = state.loads.get_mut(&key) {
                if node
                    .parent()
                    .is_some_and(|p| p.child_by_field_name("left") == Some(node))
                {
                    load.escapes = true;
                }
                load.field = Some(name);
            }
            return;
        }
        if matches!(
            name.as_str(),
            "ссылка" | "ref" | "уникальныйидентификатор" | "uuid"
        ) {
            return;
        }
        if self.value(base, &state.vars) != Some(Value::Reference) {
            return;
        }
        if state.in_loop(node) {
            self.report(
                field.start_byte(),
                "reference_field_in_loop",
                496,
                "Чтение реквизита ссылки внутри цикла может загружать объект.",
                "Получите поле в исходном запросе или выберите значения для всех ссылок до цикла.",
            );
        } else {
            self.report(field.start_byte(),"object_for_attribute",496,
                "Чтение отдельного реквизита ссылки может загружать весь объект.",
                "Проверьте возможность получить поля запросом или через ЗначенияРеквизитовОбъекта БСП.");
        }
    }

    fn call(&mut self, call: Node, state: &mut State, proc: &mut Procedure, facts: &AstFacts) {
        let Some(id) = call.child_by_field_name("name") else {
            return;
        };
        let method = lower(id, self.source);
        let method = method.as_str();
        let byte = id.start_byte();
        let repeated = state.in_loop(call);
        let Some(head) = receiver(call) else {
            if facts.declarations.contains(method) {
                proc.calls.push((method.to_owned(), byte, repeated));
            } else if repeated
                && matches!(
                    method,
                    "строка" | "string" | "сообщить" | "message" | "стршаблон" | "strtemplate"
                )
            {
                if let Some(args) = call.child_by_field_name("arguments") {
                    let mut cursor = args.walk();
                    for (i, arg) in args.named_children(&mut cursor).enumerate() {
                        if i == 0 && matches!(method, "стршаблон" | "strtemplate") {
                            continue;
                        }
                        if self.value(arg, &state.vars) == Some(Value::Reference) {
                            self.presentation(arg);
                        }
                    }
                }
            }
            return;
        };
        let name = lower(head, self.source);
        let receiver = self.value(head, &state.vars);
        if matches!(receiver, Some(Value::Query(_))) && execute(method) {
            proc.executes = true;
            if repeated {
                self.report(
                    byte,
                    "query_in_loop",
                    436,
                    "Выполнение запроса в теле цикла.",
                    "Рассмотрите одну выборку по набору ключей, если итерации независимы.",
                );
            }
        }
        if matches!(method, "добавить" | "add") {
            if let Some((table, "индексы" | "indexes")) = name.rsplit_once('.') {
                if state.vars.get(table) == Some(&Value::Table) {
                    state.bind(table.to_owned(), Some(Value::IndexedTable));
                }
            }
            if repeated && receiver == Some(Value::RecordSet) {
                state.additions.insert(name.clone());
            }
        }
        if !repeated {
            return;
        }
        if lookup(method)
            && manager(head, self.source).is_some_and(|s| {
                matches!(
                    s.as_str(),
                    "справочники" | "документы" | "catalogs" | "documents"
                )
            })
        {
            self.report(
                byte,
                "manager_lookup_in_loop",
                436,
                "Поиск менеджером на каждой итерации.",
                "Получите соответствие ключей и ссылок заранее с учётом владельца и периода.",
            );
        }
        if name == "общегоназначения"
            && matches!(
                method,
                "значениереквизитаобъекта" | "значенияреквизитовобъекта"
            )
        {
            self.report(byte,"bsp_read_in_loop",436,"Единичное чтение реквизитов БСП внутри цикла.",
                "Получите данные набора ссылок заранее. Для неизменной ссылки вынесите вызов из цикла.");
        }
        if receiver == Some(Value::Table)
            && matches!(method, "найти" | "найтистроки" | "find" | "findrows")
        {
            self.report(
                byte,
                "table_search_in_loop",
                452,
                "Повторный поиск по таблице значений без видимого индекса.",
                "Для большой таблицы проверьте индекс по полям поиска и его селективность.",
            );
        }
        if receiver == Some(Value::RecordSet)
            && matches!(method, "записать" | "write")
            && state.additions.contains(&name)
        {
            self.report(
                byte,
                "record_set_write_in_loop",
                792,
                "Набор записей пополняется и записывается внутри цикла.",
                "Если совпадают отборы и режим замещения, рассмотрите пакетную запись.",
            );
        }
    }

    fn presentation(&mut self, node: Node) {
        self.report(
            node.start_byte(),
            "reference_presentation_in_loop",
            449,
            "В цикле запрашивается представление ссылки.",
            "Выберите ПРЕДСТАВЛЕНИЕ в запросе до обхода и используйте готовую строку.",
        );
    }

    fn inspect(&mut self, node: Node, state: &mut State, proc: &mut Procedure, facts: &AstFacts) {
        match node.kind() {
            "method_call" => self.call(node, state, proc, facts),
            "property_access" | "access" if node.named_child_count() > 1 => {
                self.property(node, state)
            }
            "identifier" if !state.loads.is_empty() => {
                if let Some(Value::Loaded(key)) = state.vars.get(&lower(node, self.source)) {
                    // Пропускаем только основание чтения свойства.
                    let read = node
                        .parent()
                        .and_then(|n| n.parent())
                        .is_some_and(|p| p.named_child(1).is_some_and(|c| c.kind() == "property"));
                    if !read {
                        if let Some(load) = state.loads.get_mut(key) {
                            load.escapes = true;
                        }
                    }
                }
            }
            "binary_expression"
                if state.in_loop(node)
                    && node
                        .child_by_field_name("operator")
                        .is_some_and(|op| lower(op, self.source) == "+") =>
            {
                if let (Some(a), Some(b)) = (
                    node.child_by_field_name("left"),
                    node.child_by_field_name("right"),
                ) {
                    match (self.value(a, &state.vars), self.value(b, &state.vars)) {
                        (Some(Value::Text), Some(Value::Reference)) => self.presentation(b),
                        (Some(Value::Reference), Some(Value::Text)) => self.presentation(a),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    pub(crate) fn check_module(&mut self, root: Node, facts: &AstFacts) {
        let mut methods = Vec::new();
        let mut proc = Procedure::default();
        let mut state = State::default();
        let mut stack = vec![(root, false)];
        while let Some((node, exit)) = stack.pop() {
            let kind = node.kind();
            if exit {
                match kind {
                    "assignment_statement" => self.assign(node, &mut state),
                    "while_statement" | "for_each_statement" | "for_statement" => {
                        state.loops.pop();
                        if state.loops.is_empty() {
                            state.additions.clear();
                        }
                    }
                    "if_statement" | "try_statement" => {
                        for name in state.conditional.pop().unwrap_or_default() {
                            state.bind(name, None);
                        }
                    }
                    "procedure_definition" | "function_definition" | "source_file" => {
                        for (byte, load) in state.loads.drain() {
                            if !load.escapes && load.field.is_some() {
                                self.report(
                                    byte,
                                    "object_for_attribute",
                                    496,
                                    "Загруженный объект используется только для чтения полей.",
                                    "Получите необходимые реквизиты запросом или функцией БСП.",
                                );
                            }
                        }
                        methods.push(std::mem::take(&mut proc));
                        state = State::default();
                    }
                    _ => {}
                }
                continue;
            }
            match kind {
                "function_definition" | "procedure_definition" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        proc.name = lower(name, self.source);
                    }
                    if let Ok(i) = facts
                        .procs
                        .binary_search_by_key(&node.start_byte(), |p| p.byte_start)
                    {
                        proc.directive = facts.procs[i]
                            .directive
                            .as_deref()
                            .unwrap_or_default()
                            .to_lowercase();
                    }
                }
                "while_statement" | "for_each_statement" | "for_statement" => {
                    let start = child(node, "DO_KEYWORD").map_or(node.end_byte(), |n| n.end_byte());
                    state.loops.push((start, node.end_byte()));
                    if let Some(var) = child(node, "identifier") {
                        state.bind(lower(var, self.source), None);
                    }
                }
                "if_statement" | "try_statement" => state.conditional.push(HashSet::new()),
                _ => self.inspect(node, &mut state, &mut proc, facts),
            }
            if node.named_child_count() > 0 {
                stack.push((node, true));
                let base = stack.len();
                let mut cursor = node.walk();
                stack.extend(node.named_children(&mut cursor).map(|c| (c, false)));
                stack[base..].reverse();
            }
        }
        self.local_calls(&methods);
    }

    fn local_calls(&mut self, methods: &[Procedure]) {
        // Обратный обход от реальных выполнений запроса. Для рекурсии достаточно
        // одного посещения каждой процедуры, независимо от глубины графа.
        let mut callers: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut queue = VecDeque::new();
        let mut servers = HashSet::new();
        for proc in methods {
            if proc.executes {
                queue.push_back(proc.name.as_str());
            }
            if matches!(
                proc.directive.as_str(),
                "насервере" | "насерверебезконтекста" | "atserver" | "atservernocontext"
            ) {
                servers.insert(proc.name.as_str());
            }
            for (name, _, _) in &proc.calls {
                callers.entry(name).or_default().push(&proc.name);
            }
        }
        let mut next: HashMap<&str, Option<&str>> =
            queue.iter().map(|&name| (name, None)).collect();
        while let Some(name) = queue.pop_front() {
            for &parent in callers.get(name).into_iter().flatten() {
                if let std::collections::hash_map::Entry::Vacant(slot) = next.entry(parent) {
                    slot.insert(Some(name));
                    queue.push_back(parent);
                }
            }
        }
        for proc in methods {
            for (name, byte, repeated) in &proc.calls {
                if !repeated {
                    continue;
                }
                if matches!(proc.directive.as_str(), "наклиенте" | "atclient")
                    && servers.contains(name.as_str())
                {
                    self.report(
                        *byte,
                        "server_call_in_loop",
                        487,
                        format!("В цикле вызывается серверный метод {name}."),
                        "Передайте набор данных на сервер за один вызов.",
                    );
                } else if next.contains_key(name.as_str()) {
                    let path = std::iter::successors(Some(name.as_str()), |step| next[step])
                        .collect::<Vec<_>>()
                        .join(" → ");
                    self.report(*byte,"local_query_in_loop",436,format!("Вызов в цикле может привести к запросу: {path} → Выполнить."),
                        "Проверьте ветвления и кеш. По возможности передайте в метод все ключи сразу.");
                }
            }
        }
    }
}

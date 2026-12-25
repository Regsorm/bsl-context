//! Проверка: код обращается к объекту конфигурации, которого нет.
//!
//! `УправлениеПрогрессом.Установить(1, 0)` и
//! `Справочники.НесуществующийСправочник.ПустаяСсылка()` — самый частый класс
//! ошибок слабой модели. Справка платформы о конфигурации ничего не знает,
//! поэтому имена сверяются с внешним источником ([`crate::symbols::SymbolSource`]).
//!
//! # Почему так много условий молчания
//!
//! Голова обращения `Имя.Член` — не обязательно имя общего модуля. Это может
//! быть реквизит объекта (`Товары.Очистить()` в модуле объекта), реквизит формы,
//! член контекста формы (`Элементы`), локальная переменная. Состава реквизитов
//! объекта у валидатора нет вовсе, состав реквизитов формы — только если его
//! передали. Поэтому правило про общий модуль работает лишь там, где неявного
//! контекста объекта заведомо нет (общий модуль, голый фрагмент, форма с
//! известными реквизитами), а во всех прочих модулях молчит.

use std::collections::HashSet;

use platform_index::{PlatformIndex, Type};

use bsl_parse::AstFacts;

use crate::context_names::FORM_TYPE;
use crate::expression::{fuzzy_confidence_for, lev, pos_at, Confidence, ExprError, ExprErrorKind};
use crate::symbols::SymbolSource;

/// Менеджер объектов конфигурации в коде → (коллекция каталога выгрузки,
/// префикс типа-менеджера ОБЪЕКТА в справке платформы).
///
/// Только русские имена: сервер работает с русской платформой (`shcntx_ru`).
/// Таблица сверена с живым индексом; в частности, три плана в `meta_type`
/// остаются во множественном числе — соответствие держит symbol-source.
///
/// Третий столбец — префикс типа менеджера КОНКРЕТНОГО объекта
/// (`Справочники.Х` → тип `СправочникМенеджер.<Имя справочника>`). По нему
/// [`manager_object_type`] находит тип в справке и берёт его методы для проверки
/// вызова `Коллекция.Объект.Метод(...)`. Префикс в единственном числе (тип
/// одного объекта), тогда как коллекция глобального контекста — во множественном
/// (`СправочникиМенеджер`). Если префикс в справке не найден — проверка метода
/// молчит (безопасный отказ, без ложной находки).
pub(crate) const MANAGER_COLLECTIONS: &[(&str, &str, &str)] = &[
    ("Справочники", "Catalogs", "СправочникМенеджер"),
    ("Документы", "Documents", "ДокументМенеджер"),
    (
        "РегистрыСведений",
        "InformationRegisters",
        "РегистрСведенийМенеджер",
    ),
    (
        "РегистрыНакопления",
        "AccumulationRegisters",
        "РегистрНакопленияМенеджер",
    ),
    (
        "РегистрыБухгалтерии",
        "AccountingRegisters",
        "РегистрБухгалтерииМенеджер",
    ),
    (
        "РегистрыРасчета",
        "CalculationRegisters",
        "РегистрРасчетаМенеджер",
    ),
    ("Перечисления", "Enums", "ПеречислениеМенеджер"),
    (
        "ПланыВидовХарактеристик",
        "ChartsOfCharacteristicTypes",
        "ПланВидовХарактеристикМенеджер",
    ),
    ("ПланыСчетов", "ChartsOfAccounts", "ПланСчетовМенеджер"),
    (
        "ПланыВидовРасчета",
        "ChartsOfCalculationTypes",
        "ПланВидовРасчетаМенеджер",
    ),
    (
        "БизнесПроцессы",
        "BusinessProcesses",
        "БизнесПроцессМенеджер",
    ),
    ("Задачи", "Tasks", "ЗадачаМенеджер"),
    ("ПланыОбмена", "ExchangePlans", "ПланОбменаМенеджер"),
    ("Константы", "Constants", "КонстантаМенеджер"),
    ("Обработки", "DataProcessors", "ОбработкаМенеджер"),
    ("Отчеты", "Reports", "ОтчетМенеджер"),
    (
        "ЖурналыДокументов",
        "DocumentJournals",
        "ЖурналДокументовМенеджер",
    ),
    ("КритерииОтбора", "FilterCriteria", "КритерийОтбораМенеджер"),
    (
        "Последовательности",
        "Sequences",
        "ПоследовательностьМенеджер",
    ),
];

/// Идентификатор коллекции для источника имён по русскому имени коллекции
/// метаданных (`Справочники` → `Catalogs`) — для ветки `Метаданные.<Коллекция>`
/// (issue #43). `None` — коллекция вне таблицы менеджеров (`ОбщиеМодули`,
/// `Языки`, …): источник имён её не знает, проверять нечего.
pub(crate) fn collection_id_for_metadata(collection: &str) -> Option<&'static str> {
    let needle = collection.to_lowercase();
    MANAGER_COLLECTIONS
        .iter()
        .find(|(name, _, _)| name.to_lowercase() == needle)
        .map(|(_, id, _)| *id)
}

/// Имя вида объекта метаданных в единственном числе (`Справочники` → `Справочник`):
/// из него собирается имя типа справки `ОбъектМетаданных: Справочник`.
pub(crate) fn metadata_singular_for(collection: &str) -> Option<&'static str> {
    let needle = collection.to_lowercase();
    MANAGER_COLLECTIONS
        .iter()
        .find(|(name, _, _)| name.to_lowercase() == needle)
        .and_then(|(_, _, prefix)| prefix.strip_suffix("Менеджер"))
}

/// Имена контекста, которых нет в справке платформы, но которые реальны в коде:
/// основной реквизит формы и сам объект. Через них идёт обращение к реквизитам
/// (`Объект.Товары`), головой общего модуля они не бывают.
const CONTEXT_HEADS: &[&str] = &["Объект", "ЭтотОбъект", "ЭтаФорма", "Форма"];

#[allow(clippy::too_many_arguments)]
pub(crate) fn check_config_objects(
    index: &PlatformIndex,
    src: &str,
    facts: &AstFacts,
    module_path: Option<&str>,
    form_module: bool,
    form_attributes: Option<&HashSet<String>>,
    symbols: Option<&dyn SymbolSource>,
    errors: &mut Vec<ExprError>,
) {
    let Some(symbols) = symbols else {
        return;
    };

    // Состав реквизитов формы неизвестен — в модуле формы молчим совсем: любое
    // имя может оказаться реквизитом. Тот же приём, что у правила A в
    // context_names.rs (там он снял основную массу ложных находок).
    if form_module && form_attributes.is_none() {
        return;
    }

    let bound = locally_bound_names(facts);
    let managed_form = form_module && facts.has_directives;

    // Правило про общий модуль работает, ТОЛЬКО если источник знает экспортные
    // переменные модуля приложения (`ПараметрыПриложения`). Они видны без
    // префикса отовсюду, и не зная их, правило принимает
    // `ПараметрыПриложения.Вставить(...)` за обращение к несуществующему модулю
    // — на УТ это 123 ложные находки на одном имени. `None` (источник не умеет
    // или недоступен) → правило молчит целиком. На правило про объекты
    // конфигурации это не влияет: там голова — менеджер платформы.
    let global_vars = symbols.global_variables();
    let common_module_context =
        global_vars.is_some() && has_no_object_context(module_path, form_module);

    for dot in &facts.dots {
        let head_lower = dot.head.to_lowercase();

        // Имя связано локально (`Перем Х` или `Х = ...`) — это переменная,
        // а не объект конфигурации.
        if bound.contains(&head_lower) {
            continue;
        }
        // Реквизит формы перекрывает любое имя.
        if form_attributes.is_some_and(|a| a.contains(&head_lower)) {
            continue;
        }

        // ── (б) Менеджер объектов конфигурации: `Справочники.Имя` ──
        if let Some(collection) = collection_for_manager(&dot.head) {
            // Мусор восстановления дерева — не имя объекта.
            if !is_identifier_like(&dot.member) {
                continue;
            }
            // Член после менеджера — не обязательно имя объекта: у самого
            // менеджера есть методы (`ПланыОбмена.ГлавныйУзел()`,
            // `Справочники.ТипВсеСсылки()`). Замер на УТ: без этого условия
            // 967 ложных находок, все — методы менеджеров.
            if manager_type_has_member(index, &dot.head, &dot.member) {
                continue;
            }
            // Тип-менеджер не разрешился из справки (пустой/неполный индекс) —
            // отличить метод менеджера от имени объекта нечем: молчим, иначе
            // легитимные `Справочники.ТипВсеСсылки()` становятся находками.
            if manager_type_for(index, &dot.head).is_none() {
                continue;
            }
            let member_lower = dot.member.to_lowercase();
            if symbols.object_exists(collection, &member_lower) == Some(false) {
                let (line, col) = pos_at(src, dot.member_byte);
                errors.push(ExprError::new_with_confidence(
                    line,
                    col,
                    ExprErrorKind::UnknownMetadataObject,
                    format!("Объект '{}' не существует в '{}'.", dot.member, dot.head),
                    source_confidence(Some(symbols)),
                    suggestion_for(symbols, collection, &dot.member),
                    Vec::new(),
                ));
            }
            continue;
        }

        // ── (а) Общий модуль: `ИмяМодуля.Метод()` ──
        if !common_module_context {
            continue;
        }
        // Процедуру общего модуля можно только ВЫЗВАТЬ — свойств у него не
        // бывает. Обращение к свойству (`ТипЭлементаФорматированногоДокумента.
        // ПереводСтроки`) общим модулем быть не может: это значение
        // платформенного перечисления, и если справка о нём не знает, молчание
        // — единственный честный ответ (в справке 8.3.27 такого типа нет).
        if !dot.member_is_call {
            continue;
        }
        // Голова, не являющаяся идентификатором, — мусор восстановления дерева
        // после ошибки: в самой УТ есть строки вида `X = "1.2.643" "1.2.643"`
        // (два литерала подряд), где разбор выдаёт головой `1`.
        if !is_identifier_like(&dot.head) {
            continue;
        }
        // Экспортная переменная модуля приложения: видна без префикса отовсюду.
        if global_vars
            .as_ref()
            .is_some_and(|vars| vars.contains(&head_lower))
        {
            continue;
        }
        // Сравнение через to_lowercase(), а не eq_ignore_ascii_case: ASCII-функция
        // не сворачивает регистр кириллицы (тот же нюанс, что у
        // collection_for_manager ниже) — иначе «объект» с маленькой буквы не
        // совпал бы с константой таблицы.
        if CONTEXT_HEADS.iter().any(|n| n.to_lowercase() == head_lower) {
            continue;
        }
        if index.find_type(&dot.head).is_some() {
            continue;
        }
        if index.find_global_property(&dot.head).is_some() {
            continue;
        }
        // Член контекста управляемой формы (`Элементы`, `Параметры`, `Команды`).
        if managed_form && form_type_has_member(index, &dot.head) {
            continue;
        }
        if symbols.object_exists("CommonModules", &head_lower) == Some(false) {
            // Голова — правдоподобная опечатка глобального свойства: находку
            // уже дало правило голов (`UnknownGlobalProperty`), вторая на той
            // же строке — шум (дубль `Справочник.Метод()` из двух правил).
            if closest_global_property(index, &dot.head).is_some() {
                continue;
            }
            let (line, col) = pos_at(src, dot.head_byte);
            errors.push(ExprError::new_with_confidence(
                line,
                col,
                ExprErrorKind::UnknownCommonModule,
                format!("Общий модуль '{}' не существует в конфигурации.", dot.head),
                source_confidence(Some(symbols)),
                suggestion_for(symbols, "CommonModules", &dot.head),
                Vec::new(),
            ));
        }
    }

    // ── (в) Метод у менеджера объекта: `Справочники.Сотрудники.НайтиПоРеквизиту(...)` ──
    // Получатель метода — двухсегментная голова `Коллекция.Объект`, поэтому вызов
    // попал не в `facts.dots`, а в `facts.manager_calls` (см. `ManagerCallFact`).
    for call in &facts.manager_calls {
        let collection_lower = call.collection.to_lowercase();
        // Имя коллекции связано локально или перекрыто реквизитом формы —
        // это переменная, а не менеджер объектов конфигурации.
        if bound.contains(&collection_lower) {
            continue;
        }
        if form_attributes.is_some_and(|a| a.contains(&collection_lower)) {
            continue;
        }
        let Some((collection, prefix)) = manager_collection_with_prefix(&call.collection) else {
            continue; // голова — не менеджер объектов конфигурации
        };
        // Объект должен реально существовать. Если нет — первичная ошибка это сам
        // объект (её даёт ветка (б) как `UnknownMetadataObject`); метод не трогаем,
        // чтобы не выдать вторую находку на ту же строку. `None` (источник не знает)
        // тоже пропускаем: без подтверждённого объекта проверять метод небезопасно.
        let object_lower = call.object.to_lowercase();
        if symbols.object_exists(collection, &object_lower) != Some(true) {
            continue;
        }
        // Тип-менеджер объекта из справки платформы (`СправочникМенеджер.<Имя>`).
        let Some(manager_type) = manager_object_type(index, prefix) else {
            continue; // вид менеджера не описан в справке — молчим
        };
        let method_lower = call.method.to_lowercase();
        // Метод есть у менеджера в справке (или это его свойство) — законный вызов.
        if type_has_member(manager_type, &method_lower) {
            continue;
        }
        // Метод объявлен где-то в конфигурации — почти всегда экспорт модуля
        // менеджера этого объекта (`Справочники.Валюты.ЗагрузитьКурсы()`), которого
        // справка платформы не знает. Это НЕ опечатка — молчим. Главный отсекатель
        // ложных находок на реальном коде.
        if symbols.method_exists(&method_lower) {
            continue;
        }
        // Осталось: метода нет ни у менеджера в справке, ни в конфигурации. Находкой
        // считаем, только если имя близко к настоящему методу менеджера — тогда это
        // опечатка (`НайтиПоРеквизитам` → `НайтиПоРеквизиту`). Далёкое имя молча
        // пропускаем: возможна невидимая источнику процедура, ложная находка хуже.
        let Some((suggestion, confidence)) = closest_manager_method(manager_type, &call.method)
        else {
            continue;
        };
        let (line, col) = pos_at(src, call.method_byte);
        errors.push(ExprError::new_with_confidence(
            line,
            col,
            ExprErrorKind::UnknownManagerMethod,
            // Имя из самого кода (`Справочники.Номенклатура`), а НЕ `manager_type.name_ru`:
            // у шаблонного типа справки оно вида «СправочникМенеджер.<Имя справочника>
            // (CatalogManager.<Catalog name>)» — в сообщении это мусор.
            format!(
                "У '{}.{}' нет метода '{}'. Возможно, вы имели в виду '{}'.",
                call.collection, call.object, call.method, suggestion
            ),
            confidence,
            Some(suggestion),
            Vec::new(),
        ));
    }
}

/// Проверка головы обращения `Имя.Член`, когда `Имя` не объявлено в модуле и не
/// найдено в платформенном контексте, но написано похоже на настоящее свойство.
///
/// Типовой случай — имя коллекции в форме языка ЗАПРОСОВ: в запросе таблица
/// называется `Справочник.Номенклатура`, а в коде менеджер зовётся
/// `Справочники.Номенклатура`. Модель, только что писавшая текст запроса,
/// переносит запросную форму в код; платформа такой модуль не компилирует, а
/// валидатор молчал. Хуже того, неверная голова отключала и проверку имени
/// объекта внутри цепочки: после `Справочник.` можно было подставить что угодно.
///
/// **Находка эмиттится только при сходстве с реальным свойством.** Голова, ни на
/// что не похожая, пропускается молча — иначе находку получило бы каждое
/// обращение к общему модулю конфигурации (`ОбщегоНазначения.Метод()`), чьи
/// имена платформе неизвестны в принципе. Пороги — общие с
/// `UnknownGlobalMethod` (`fuzzy_confidence_for`).
///
/// В отличие от [`check_config_objects`], правило НЕ требует внешнего источника
/// имён: имена коллекций платформенные, а не конфигурационные, поэтому оно
/// работает и при неподнятом источнике. Источник, если он есть, используется
/// только чтобы не трогать законную голову — имя общего модуля конфигурации.
#[allow(clippy::too_many_arguments)]
pub(crate) fn check_global_property_heads(
    index: &PlatformIndex,
    src: &str,
    facts: &AstFacts,
    module_path: Option<&str>,
    form_module: bool,
    form_attributes: Option<&HashSet<String>>,
    form_elements: Option<&HashSet<String>>,
    symbols: Option<&dyn SymbolSource>,
    errors: &mut Vec<ExprError>,
) {
    // XML включает имена реквизитов, элементов и команд. Когда явного
    // списка реквизитов нет, используем XML только для проверки перечислений.
    let enum_only = form_module && form_attributes.is_none();
    if enum_only && form_elements.is_none_or(HashSet::is_empty) {
        return;
    }
    let bound = locally_bound_names(facts);
    let managed_form = form_module && facts.has_directives;

    // Имена, видимые в модуле ВЛАДЕЛЬЦА без префикса: реквизиты и табличные
    // части объекта, измерения и ресурсы регистра. В справке платформы их нет —
    // состав знает только источник имён. Без этой сверки табличная часть
    // `Заказы` (обработка `ФормированиеЗаказовПоставщикам`) получала подсказку
    // «возможно, вы имели в виду Задачи» и `valid: false` на корректном коде
    // (issue #42, п. 2). `None` — состава нет: правило работает как раньше.
    let owner_schema = if form_module {
        None
    } else {
        owner_schema(symbols, module_path)
    };

    for dot in &facts.dots {
        let head_lower = dot.head.to_lowercase();

        if bound.contains(&head_lower) {
            continue;
        }
        if form_attributes.is_some_and(|a| a.contains(&head_lower)) {
            continue;
        }
        // Реквизит или табличная часть собственного объекта — законная голова.
        if owner_schema
            .as_ref()
            .is_some_and(|schema| schema.implicit_name(&head_lower))
        {
            continue;
        }
        // Мусор восстановления дерева после ошибки разбора — головой может
        // оказаться число.
        if !is_identifier_like(&dot.head) {
            continue;
        }
        // Верная форма имени менеджера — своё правило (проверка имени объекта).
        if collection_for_manager(&dot.head).is_some() {
            continue;
        }
        if index.find_global_property(&dot.head).is_some() || index.find_type(&dot.head).is_some() {
            continue;
        }
        if CONTEXT_HEADS.iter().any(|n| n.to_lowercase() == head_lower) {
            continue;
        }
        if managed_form && form_type_has_member(index, &dot.head) {
            continue;
        }
        // Имя общего модуля конфигурации — законная голова. Источник знает их
        // поимённо; без источника защитой служит сама проверка на сходство.
        if symbols.is_some_and(|s| s.object_exists("CommonModules", &head_lower) == Some(true)) {
            continue;
        }

        if !dot.member_is_call
            && looks_like_enum(index, &head_lower, &dot.member)
            && !form_elements
                .is_some_and(|names| names.iter().any(|name| name.to_lowercase() == head_lower))
            && !symbols
                .and_then(|s| s.global_variables())
                .is_some_and(|vars| vars.contains(&head_lower))
        {
            let (line, col) = pos_at(src, dot.head_byte);
            errors.push(ExprError::new_with_confidence(line,col,ExprErrorKind::UnknownEnumType,
                format!("Возможное имя системного перечисления '{}' отсутствует в справке. Проверьте тип для значения '{}'.",dot.head,dot.member),
                Confidence::Low,None,Vec::new()));
            continue;
        }
        if enum_only {
            continue;
        }
        if let Some((suggestion, confidence)) = closest_global_property(index, &dot.head) {
            let (line, col) = pos_at(src, dot.head_byte);
            errors.push(ExprError::new_with_confidence(
                line,
                col,
                ExprErrorKind::UnknownGlobalProperty,
                format!(
                    "'{}' не найдено в глобальном контексте платформы. \
                     Возможно, вы имели в виду '{}'.",
                    dot.head, suggestion
                ),
                confidence,
                Some(suggestion),
                Vec::new(),
            ));
            continue;
        }

        // Опечатки глобального имени нет. В модуле ОБЪЕКТА и НАБОРА ЗАПИСЕЙ
        // сверим голову ещё и с составом собственного объекта (issue #42, п. 1):
        // `НетТакойТЧ1.Итог("Сумма")` — не опечатка платформенного имени, но и не
        // имя из состава. Состав берём из источника имён, а стандартные реквизиты
        // (`Ссылка`, `Номер`, `Проведен`, …) и методы объекта — из шаблонного типа
        // справки `ДокументОбъект.<Имя документа>`. Нет ни того, ни другого —
        // находка с пониженной уверенностью: состав мог быть неполон.
        if let (Some(schema), Some(path)) = (owner_schema.as_ref(), module_path) {
            if let Some(context) = crate::module_context::context_type(index, path, false, None) {
                if !context_has_member(context, &head_lower) {
                    let owner = crate::module_context::owner_of_anywhere(path)
                        .map(|(_, name)| name)
                        .unwrap_or_default();
                    let suggestion = closest_object_member(schema, &dot.head);
                    let message = match &suggestion {
                        Some(member) => format!(
                            "'{}' не найдено ни в составе объекта '{}', ни в глобальном \
                             контексте платформы. Возможно, вы имели в виду '{}'.",
                            dot.head, owner, member
                        ),
                        None => format!(
                            "'{}' не найдено ни в составе объекта '{}', ни в глобальном \
                             контексте платформы.",
                            dot.head, owner
                        ),
                    };
                    let (line, col) = pos_at(src, dot.head_byte);
                    errors.push(ExprError::new_with_confidence(
                        line,
                        col,
                        ExprErrorKind::UnknownGlobalProperty,
                        message,
                        Confidence::Low,
                        suggestion,
                        Vec::new(),
                    ));
                }
            }
        }
    }
}

/// Имя — свойство или метод типа контекста владельца (`ДокументОбъект.<Имя>`,
/// `РегистрНакопленияНаборЗаписей.<Имя>`)? Так в модуле объекта законны
/// стандартные реквизиты (`Ссылка`, `Номер`, `Дата`, `Проведен`, `Регистратор`, …)
/// и методы объекта (`Записать`, `Прочитать`, …), которых нет ни в справке как
/// отдельных имён, ни в составе из источника.
/// A dotted expression alone cannot distinguish an enum from a variable.
/// Require a value documented for a platform enum and either a close spelling
/// of its type or a conventional type name. Unknown bindings stay low confidence.
fn looks_like_enum(index: &PlatformIndex, head: &str, value: &str) -> bool {
    if head.chars().count() < 5 || value.is_empty() {
        return false;
    }
    let conventional = [
        "тип",
        "вид",
        "режим",
        "способ",
        "вариант",
        "состояние",
        "положение",
        "направление",
        "статус",
        "type",
        "mode",
        "kind",
    ]
    .iter()
    .any(|prefix| head.starts_with(prefix));
    index.types.values().any(|ty| {
        if !ty.is_enum() || ty.is_open_enum() {
            return false;
        }
        let plausible = conventional
            || [&ty.name_ru, &ty.name_en].iter().any(|name| {
                name.len().abs_diff(head.len()) <= 4 && lev(head, &name.to_lowercase()) <= 2
            });
        plausible && crate::enum_values::has_value(&ty.enum_values, value)
    })
}

fn context_has_member(ty: &Type, name_lower: &str) -> bool {
    ty.properties
        .iter()
        .any(|p| p.name_ru.to_lowercase() == name_lower)
        || ty
            .methods
            .iter()
            .any(|m| m.name_ru.to_lowercase() == name_lower)
}

/// Ближайшее по написанию имя из состава объекта — но только когда это
/// правдоподобная опечатка (та же двухпороговая эвристика, что у глобальных имён).
fn closest_object_member(schema: &crate::symbols::ObjectSchema, head: &str) -> Option<String> {
    let head_lc = head.to_lowercase();
    let mut best: Option<(String, usize)> = None;
    for name in schema
        .attributes
        .iter()
        .chain(schema.tabular_sections.iter())
        .chain(schema.dimensions.iter())
        .chain(schema.resources.iter())
        .map(|field| field.name.as_str())
    {
        let distance = lev(&head_lc, &name.to_lowercase());
        match &best {
            Some((_, best_distance)) if distance >= *best_distance => {}
            _ => best = Some((name.to_string(), distance)),
        }
    }
    let (suggestion, distance) = best?;
    fuzzy_confidence_for(head, &suggestion, distance).map(|_| suggestion)
}

/// Ближайшее по написанию свойство глобального контекста — но только когда это
/// правдоподобная опечатка (двухпороговая эвристика `fuzzy_confidence_for`, та
/// же, что у `UnknownGlobalMethod`).
///
/// Имена менеджеров объектов добавлены к списку явно: в справке платформы они
/// есть как свойства глобального контекста, но таблица `MANAGER_COLLECTIONS` —
/// источник истины именно для них, и зависеть здесь от полноты `hbk` не стоит.
fn closest_global_property(index: &PlatformIndex, head: &str) -> Option<(String, Confidence)> {
    let head_lc = head.to_lowercase();
    let candidates = index
        .global_properties
        .iter()
        .map(|p| p.name_ru.as_str())
        .chain(MANAGER_COLLECTIONS.iter().map(|(name, _, _)| *name));

    let mut best: Option<(String, usize)> = None;
    for name in candidates {
        let d = lev(&head_lc, &name.to_lowercase());
        match &best {
            Some((_, best_d)) if d >= *best_d => {}
            _ => best = Some((name.to_string(), d)),
        }
    }
    let (suggestion, distance) = best?;
    let confidence = fuzzy_confidence_for(head, &suggestion, distance)?;
    Some((suggestion, confidence))
}

/// Состав объекта-владельца модуля из источника имён.
///
/// `None` — состава нет, и правило голов не меняется: путь не передан, модуль не
/// объектный (в модуле менеджера реквизиты объекта без префикса НЕ видны, и
/// молчание по составу скрыло бы настоящую опечатку), папка не из выгрузки,
/// коллекция источнику неизвестна или он не знает такой объект. Молчание здесь
/// было бы сильнее, но и дороже: под него попал бы и настоящий вызов с опечаткой
/// в имени глобального свойства (`Метаданны.Справочники`).
fn owner_schema(
    symbols: Option<&dyn SymbolSource>,
    module_path: Option<&str>,
) -> Option<crate::symbols::ObjectSchema> {
    let symbols = symbols?;
    let path = module_path?;
    // Неявный контекст объекта есть только у модуля объекта и набора записей.
    if !matches!(
        crate::module_context::module_kind(path),
        crate::module_context::ModuleKind::Object | crate::module_context::ModuleKind::RecordSet
    ) {
        return None;
    }
    let (folder, name) = crate::module_context::owner_of_anywhere(path)?;
    // Идентификатор коллекции для источника — второй столбец таблицы менеджеров
    // (`Catalogs`, `Documents`, `DataProcessors`, …); папка выгрузки пишется так
    // же, но сверяем без учёта регистра, как и остальной разбор путей.
    let (_, collection, _) = MANAGER_COLLECTIONS
        .iter()
        .find(|(_, folder_in_table, _)| folder_in_table.eq_ignore_ascii_case(folder))?;
    symbols.object_schema(collection, &name.to_lowercase())
}

/// Имена, связанные локально ГДЕ-ЛИБО в модуле: любое присваивание простому
/// идентификатору (`Перем Х` — `declaration=true`, и обычное `Х = ...` —
/// `declaration=false`, оно тоже связывает имя, даже без предшествующего
/// `Перем`), переменные циклов и параметры всех процедур/функций модуля.
/// Область видимости намеренно НЕ учитывается: цена несимметрична — лишнее
/// молчание (имя связано в другой процедуре модуля) безвредно, а пропуск
/// реально связанного где-то имени даёт ложную находку.
///
/// Переменные циклов — самый массовый источник: замер на УТ без них дал 39431
/// ложную находку (`Для Каждого КлючЗначение Из ... Цикл КлючЗначение.Ключ`),
/// потому что цикл связывает имя, не порождая присваивания в дереве.
pub(crate) fn locally_bound_names(facts: &AstFacts) -> HashSet<String> {
    let mut names: HashSet<String> = facts
        .assigns
        .iter()
        .map(|a| a.name.to_lowercase())
        .collect();
    names.extend(facts.loop_vars.iter().cloned());
    for proc in &facts.procs {
        names.extend(proc.params.iter().cloned());
    }
    names
}

/// Член принадлежит самому МЕНЕДЖЕРУ, а не является именем объекта?
///
/// `ПланыОбмена.ГлавныйУзел()` и `Справочники.ТипВсеСсылки()` синтаксически
/// неотличимы от `Справочники.Номенклатура`, но это методы типа-менеджера.
/// Тип берётся из справки: у глобального свойства `Справочники` это
/// `СправочникиМенеджер`.
///
/// Имя типа в справке обёрнуто в обратные кавычки (`` `СправочникиМенеджер` ``) —
/// без их снятия `find_type` не находит тип, гейт молча не срабатывает и все
/// методы менеджеров возвращаются ложными находками.
fn manager_type_has_member(index: &PlatformIndex, head: &str, member: &str) -> bool {
    let Some(manager_type) = manager_type_for(index, head) else {
        return false;
    };
    let member_lower = member.to_lowercase();
    manager_type.methods.iter().any(|m| {
        m.name_ru.to_lowercase() == member_lower || m.name_en.to_lowercase() == member_lower
    }) || manager_type.properties.iter().any(|p| {
        p.name_ru.to_lowercase() == member_lower || p.name_en.to_lowercase() == member_lower
    })
}

/// Тип-менеджер глобального свойства из справки: `Справочники` →
/// `СправочникиМенеджер`. `None` — справка не знает ни свойство, ни тип
/// (пустой/неполный индекс): проверки, опирающиеся на состав менеджера,
/// обязаны в этом случае молчать.
fn manager_type_for<'a>(index: &'a PlatformIndex, head: &str) -> Option<&'a Type> {
    let property = index.find_global_property(head)?;
    index.find_type(property.type_name.trim_matches('`'))
}

/// Похоже на идентификатор BSL: начинается с буквы или подчёркивания.
/// Дерево tree-sitter после ошибки разбора выдаёт головой что угодно, включая
/// числа, — такую «голову» проверять бессмысленно.
fn is_identifier_like(name: &str) -> bool {
    name.chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_')
}

/// Найти коллекцию каталога выгрузки по имени менеджера объектов в коде.
/// Сравнение — только через `to_lowercase()` обеих строк: `eq_ignore_ascii_case`
/// не сворачивает регистр кириллицы (ASCII-функция), поэтому «справочники» с
/// маленькой буквы не совпал бы с константой таблицы.
fn collection_for_manager(head: &str) -> Option<&'static str> {
    let head_lower = head.to_lowercase();
    MANAGER_COLLECTIONS
        .iter()
        .find(|(name, _, _)| name.to_lowercase() == head_lower)
        .map(|(_, collection, _)| *collection)
}

/// Как [`collection_for_manager`], но возвращает ещё и префикс типа-менеджера
/// объекта (третий столбец таблицы) — нужен проверке вызова метода менеджера.
pub(crate) fn manager_collection_with_prefix(head: &str) -> Option<(&'static str, &'static str)> {
    let head_lower = head.to_lowercase();
    MANAGER_COLLECTIONS
        .iter()
        .find(|(name, _, _)| name.to_lowercase() == head_lower)
        .map(|(_, collection, prefix)| (*collection, *prefix))
}

/// Коллекция метаданных для вида параметризованного типа из справки.
pub(crate) fn collection_for_type_family(base: &str) -> Option<&'static str> {
    let kind = [
        "МенеджерЗаписи",
        "НаборЗаписей",
        "КлючЗаписи",
        "Менеджер",
        "Объект",
        "Ссылка",
        "Запись",
        "Выборка",
        "Список",
    ]
    .into_iter()
    .find_map(|suffix| base.strip_suffix(suffix))?;
    MANAGER_COLLECTIONS.iter().find_map(|(_, folder, manager)| {
        (manager.strip_suffix("Менеджер") == Some(kind)).then_some(*folder)
    })
}

/// Тип менеджера конкретного объекта вида по префиксу справки платформы:
/// `СправочникМенеджер` → тип `СправочникМенеджер.<Имя справочника>`. В справке
/// такой шаблонный тип на каждый вид ровно один — берём первый по префиксу.
/// `None` — вид в справке не описан (проверка обязана промолчать).
///
/// Ключи `index.types` — `name_ru` в нижнем регистре; ищем начинающийся на
/// `<префикс>.` (точка обязательна: `СправочникМенеджер.` не должен совпасть
/// с гипотетическим `СправочникМенеджерЧтоТо`).
fn manager_object_type<'a>(index: &'a PlatformIndex, prefix: &str) -> Option<&'a Type> {
    let needle = format!("{}.", prefix.to_lowercase());
    // Обход HashMap недетерминирован: при нескольких шаблонных типах выбор
    // «первого» плавал между запусками. Ровно один — берём; больше — молчим
    // (fail-open: неверный тип дал бы ложную находку).
    let mut found: Option<&Type> = None;
    for (key, ty) in &index.types {
        if key.starts_with(&needle) {
            if found.is_some() {
                return None;
            }
            found = Some(ty);
        }
    }
    found
}

/// Есть ли у типа член (метод или свойство) с таким именем (регистронезависимо,
/// оба языка)?
fn type_has_member(ty: &Type, member_lower: &str) -> bool {
    ty.methods.iter().any(|m| {
        m.name_ru.to_lowercase() == member_lower || m.name_en.to_lowercase() == member_lower
    }) || ty.properties.iter().any(|p| {
        p.name_ru.to_lowercase() == member_lower || p.name_en.to_lowercase() == member_lower
    })
}

/// Ближайший МЕТОД типа-менеджера к `name` с уверенностью по двухпороговой
/// эвристике [`fuzzy_confidence_for`] (та же, что у `UnknownGlobalMethod`).
/// `None` — ни на один метод не похоже: это не опечатка платформенного метода,
/// а, скорее всего, метод модуля менеджера, которого справка не знает, — молчим.
/// Сверяется только русское имя: методы менеджеров в справке англ. имени не имеют.
fn closest_manager_method(ty: &Type, name: &str) -> Option<(String, Confidence)> {
    let name_lower = name.to_lowercase();
    let mut best: Option<(String, usize)> = None;
    for m in &ty.methods {
        let distance = lev(&name_lower, &m.name_ru.to_lowercase());
        match &best {
            Some((_, best_distance)) if distance >= *best_distance => {}
            _ => best = Some((m.name_ru.clone(), distance)),
        }
    }
    let (candidate, distance) = best?;
    let confidence = fuzzy_confidence_for(name, &candidate, distance)?;
    Some((candidate, confidence))
}

/// Заведомо ОТСУТСТВУЕТ неявный контекст объекта — то есть правило про общий
/// модуль применимо?
///
/// true только для трёх случаев: `module_path` не передан, это путь общего
/// модуля (у него нет собственных реквизитов вовсе), либо это модуль формы
/// (сюда попадаем только когда реквизиты формы уже известны — см. проверку в
/// начале `check_config_objects`). Во всех прочих модулях (объекта, набора
/// записей, менеджера значения) реквизиты объекта доступны без префикса
/// (`Товары.Очистить()`), а их состава у валидатора нет вовсе — там правило
/// молчит.
///
/// ВНИМАНИЕ, осознанный компромисс в ветке `None`. Правило написано против
/// выдуманного общего модуля в СГЕНЕРИРОВАННОМ коде, у которого пути в
/// выгрузке ещё нет, — там `module_path` не передают, и при `None => false`
/// правило не работало бы в главном своём случае. Плата: если клиент пришлёт
/// текст модуля ОБЪЕКТА, не указав `module_path`, обращения к реквизитам и
/// табличным частям (`Товары.Очистить()`) дадут `UnknownCommonModule` с
/// высокой уверенностью. Отличить такой вход от фрагмента валидатор не может:
/// у него на руках только текст. Лечится на стороне вызывающего — передавать
/// `module_path`, когда он известен; об этом предупреждают описание
/// инструмента `validate_module` и README.
fn has_no_object_context(module_path: Option<&str>, form_module: bool) -> bool {
    match module_path {
        None => true,
        Some(path) => is_common_module(path) || form_module,
    }
}

/// Путь модуля — общий модуль конфигурации/расширения
/// (`.../CommonModules/<Имя>/Ext/Module.bsl`)? Регистр и вид слэшей значения
/// не имеют — тот же приём, что у `is_form_module` в `context_names.rs`.
fn is_common_module(module_path: &str) -> bool {
    let p = module_path.replace('\\', "/").to_lowercase();
    common_module_re().is_match(&p)
}

fn common_module_re() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"(?:^|/)commonmodules/[^/]+/ext/module\.bsl$").unwrap())
}

/// Есть ли у типа `ФормаКлиентскогоПриложения` свойство или метод с таким
/// именем (регистронезависимо)? Проверяем оба списка: голова обращения может
/// оказаться и свойством контекста формы (`Элементы`), и его методом
/// (`Закрыть`) — для головы обращения важно любое совпадение.
fn form_type_has_member(index: &PlatformIndex, name: &str) -> bool {
    let Some(form_type) = index.find_type(FORM_TYPE) else {
        return false;
    };
    let name_lower = name.to_lowercase();
    form_type
        .properties
        .iter()
        .any(|p| p.name_ru.to_lowercase() == name_lower)
        || form_type
            .methods
            .iter()
            .any(|m| m.name_ru.to_lowercase() == name_lower)
}

/// Уверенность находки по ответу ИСТОЧНИКА имён: у «тонкого» источника (пустой
/// или почти пустой индекс, issue #46) ответ «не найдено» — не доказательство.
/// Транспорт при этом исправен, и отличить «объекта нет» от «источник ничего не
/// знает» было нечем: такие находки понижаются до `Low`.
fn source_confidence(symbols: Option<&dyn SymbolSource>) -> Confidence {
    match symbols {
        Some(source) if source.is_thin() => Confidence::Low,
        _ => Confidence::High,
    }
}

/// Ближайшее имя из коллекции по расстоянию Левенштейна — но только когда это
/// правдоподобная опечатка (двухпороговая эвристика `fuzzy_confidence_for`,
/// та же, что у `UnknownGlobalMethod`).
///
/// Выдуманное имя (`УправлениеПрогрессом`) не похоже ни на одно реальное —
/// `fuzzy_confidence_for` в этом случае вернёт `None`, и подсказки не будет.
/// Это правильно: ложная подсказка хуже её отсутствия, слабая модель воспримет
/// её как подтверждённый факт.
pub(crate) fn suggestion_for(
    symbols: &dyn SymbolSource,
    collection: &str,
    name: &str,
) -> Option<String> {
    let names = symbols.collection_names(collection)?;
    let name_lower = name.to_lowercase();
    let mut best: Option<(String, usize)> = None;
    for candidate in &names {
        let distance = lev(&name_lower, &candidate.to_lowercase());
        let better = match &best {
            // Тай-брейк по имени: обход HashSet недетерминирован, а подсказка
            // обязана совпадать между запусками при равном расстоянии.
            Some((best_name, best_distance)) => {
                distance < *best_distance || (distance == *best_distance && candidate < best_name)
            }
            None => true,
        };
        if better {
            best = Some((candidate.clone(), distance));
        }
    }
    let (candidate, distance) = best?;
    fuzzy_confidence_for(name, &candidate, distance)?;
    Some(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Справка платформы, если она доступна в окружении.
    fn real_index() -> Option<PlatformIndex> {
        let root = std::env::var("BSL_CONTEXT_PLATFORM_PATH").ok()?;
        let root = std::path::Path::new(&root);
        let hbk = [
            root.join("shcntx_ru.hbk"),
            root.join("bin").join("shcntx_ru.hbk"),
        ]
        .into_iter()
        .find(|p| p.exists())?;
        platform_index::load_from_hbk(&hbk).ok()
    }

    /// Находки правила про голову обращения на настоящей справке платформы.
    /// Источник имён конфигурации НЕ подключён — правило обязано работать и так.
    fn heads_findings(source: &str) -> Vec<crate::expression::ExprError> {
        let Some(index) = real_index() else {
            return Vec::new();
        };
        let result = crate::module::validate_module_at_level(&index, source, 1);
        result
            .errors
            .into_iter()
            .filter(|e| e.kind == ExprErrorKind::UnknownGlobalProperty)
            .collect()
    }

    /// Имя коллекции в форме языка запросов: в коде менеджер называется во
    /// множественном числе. Пять видов из ТЗ — на каждом находка с подсказкой.
    /// `#[ignore]`: нужен `BSL_CONTEXT_PLATFORM_PATH`.
    #[test]
    #[ignore]
    fn singular_manager_head_is_caught_with_suggestion() {
        if real_index().is_none() {
            eprintln!("skip: BSL_CONTEXT_PLATFORM_PATH не задан");
            return;
        }
        let cases = [
            ("Справочник.Номенклатура", "Справочники"),
            ("Документ.РеализацияТоваровУслуг", "Документы"),
            ("РегистрСведений.КурсыВалют", "РегистрыСведений"),
            ("Перечисление.СтатусыДокументов", "Перечисления"),
            ("РегистрНакопления.ТоварыОрганизаций", "РегистрыНакопления"),
        ];
        for (chain, expected) in cases {
            let src = format!("Процедура Тест()\n\tП = {chain};\nКонецПроцедуры\n");
            let found = heads_findings(&src);
            assert_eq!(
                found.len(),
                1,
                "ожидалась одна находка на '{chain}': {found:?}"
            );
            assert_eq!(
                found[0].suggestion.as_deref(),
                Some(expected),
                "подсказка на '{chain}'"
            );
            assert_eq!(
                found[0].confidence,
                Confidence::High,
                "уверенность на '{chain}'"
            );
        }
    }

    /// Верная форма находки не даёт — иначе правило ломает законный код.
    #[test]
    #[ignore]
    fn plural_manager_head_is_silent() {
        if real_index().is_none() {
            eprintln!("skip: BSL_CONTEXT_PLATFORM_PATH не задан");
            return;
        }
        for chain in [
            "Справочники.Номенклатура",
            "Документы.РеализацияТоваровУслуг",
        ] {
            let src = format!("Процедура Тест()\n\tП = {chain};\nКонецПроцедуры\n");
            assert!(
                heads_findings(&src).is_empty(),
                "ложная находка на '{chain}'"
            );
        }
    }

    /// Голова, объявленная в самом модуле, законна: это обычная переменная.
    #[test]
    #[ignore]
    fn declared_variable_head_is_silent() {
        if real_index().is_none() {
            eprintln!("skip: BSL_CONTEXT_PLATFORM_PATH не задан");
            return;
        }
        let src = "Процедура Тест()\n\tСправочник = Справочники.Номенклатура;\n\t\
                   П = Справочник.ПустаяСсылка();\nКонецПроцедуры\n";
        assert!(
            heads_findings(src).is_empty(),
            "переменная не должна давать находку"
        );
    }

    /// Обращение к общему модулю конфигурации не похоже ни на одно свойство
    /// платформы — правило обязано молчать даже без источника имён. Это защита
    /// от лавины: таких вызовов в типовом модуле десятки.
    #[test]
    #[ignore]
    fn common_module_head_is_silent() {
        if real_index().is_none() {
            eprintln!("skip: BSL_CONTEXT_PLATFORM_PATH не задан");
            return;
        }
        let src = "Процедура Тест()\n\t\
                   ОбщегоНазначения.СообщитьПользователю(\"текст\");\n\t\
                   ОбщегоНазначенияКлиентСервер.ПроверитьПараметр(1, 2);\n\
                   КонецПроцедуры\n";
        assert!(
            heads_findings(src).is_empty(),
            "вызов общего модуля не должен давать находку"
        );
    }

    /// Внутри текста запроса `Справочник.Номенклатура` — ПРАВИЛЬНАЯ форма.
    /// Разбор не должен заглядывать в строковый литерал, в том числе
    /// многострочный с продолжением через `|`.
    #[test]
    #[ignore]
    fn query_text_inside_string_is_silent() {
        if real_index().is_none() {
            eprintln!("skip: BSL_CONTEXT_PLATFORM_PATH не задан");
            return;
        }
        let src = "Процедура Тест()\n\tЗапрос = Новый Запрос;\n\tЗапрос.Текст = \"\n\t\
                   |ВЫБРАТЬ\n\t|\tТ.Ссылка\n\t|ИЗ\n\t|\tСправочник.Номенклатура КАК Т\";\n\
                   КонецПроцедуры\n";
        assert!(
            heads_findings(src).is_empty(),
            "текст запроса не должен давать находку"
        );
    }

    /// КАЖДЫЙ префикс типа-менеджера из `MANAGER_COLLECTIONS` разрешается в тип
    /// настоящей справки. Иначе проверка метода для этого вида молча не сработает
    /// (не ложная находка, но упущенная опечатка) — префикс сверен с 1С неверно.
    /// `#[ignore]`: нужен `BSL_CONTEXT_PLATFORM_PATH`.
    #[test]
    #[ignore]
    fn every_manager_prefix_resolves_on_real_index() {
        let Some(index) = real_index() else {
            eprintln!("skip: BSL_CONTEXT_PLATFORM_PATH не задан");
            return;
        };
        for (collection, _, prefix) in MANAGER_COLLECTIONS {
            assert!(
                manager_object_type(&index, prefix).is_some(),
                "префикс '{prefix}' (коллекция {collection}) не разрешился в тип-менеджер справки",
            );
        }
    }
}

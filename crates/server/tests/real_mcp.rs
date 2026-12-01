//! Integration-тесты Phase 4: вызовы tool-методов на реальном `shcntx_ru.hbk`.
//!
//! Поднимаем `BslContextServer` напрямую (без HTTP-транспорта) и проверяем,
//! что Markdown-ответы содержат ожидаемый контент. Это smoke по контракту
//! tool'ов; полный MCP-роутинг проверится в Phase 7 после деплоя.
//!
//! Запуск:
//! ```pwsh
//! $env:BSL_CONTEXT_PLATFORM_PATH = 'C:\Program Files\1cv8\8.3.27.1786'
//! cargo test -p bsl-context-server --test real_mcp -- --nocapture
//! ```

use std::path::PathBuf;
use std::sync::Arc;

use bsl_context_server::mcp_server::{
    BslContextServer, GetMemberParams, InfoParams, RebuildSymbolIndexParams,
    ReconnectSymbolSourceParams, SearchParams, TypeNameParams, ValidateEnumParams,
    ValidateMethodCallParams, ValidateModuleParams,
};
use platform_index::load_from_hbk;
use rmcp::handler::server::wrapper::Parameters;

fn hbk_path() -> Option<PathBuf> {
    let root = std::env::var("BSL_CONTEXT_PLATFORM_PATH")
        .ok()
        .map(PathBuf::from)?;
    let candidates = [
        root.join("shcntx_ru.hbk"),
        root.join("bin").join("shcntx_ru.hbk"),
    ];
    candidates.into_iter().find(|p| p.exists())
}

async fn make_server() -> Option<BslContextServer> {
    let path = hbk_path()?;
    let index = load_from_hbk(&path).ok()?;
    Some(BslContextServer::new(index))
}

#[tokio::test]
async fn search_finds_real_method() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    let md = srv
        .search(Parameters(SearchParams {
            query: "СтрНайти".into(),
            limit: Some(5),
        }))
        .await;
    println!("--- search('СтрНайти') ---\n{md}");
    assert!(
        md.contains("СтрНайти"),
        "результат должен содержать имя метода"
    );
}

#[tokio::test]
async fn info_returns_type_card() {
    let Some(srv) = make_server().await else {
        return;
    };
    let md = srv
        .info(Parameters(InfoParams {
            name: "ТаблицаЗначений".into(),
            kind: None,
        }))
        .await;
    println!("--- info('ТаблицаЗначений') ---\n{md}");
    assert!(md.contains("# ТаблицаЗначений"));
    assert!(md.contains("## Методы"));
}

#[tokio::test]
async fn get_member_returns_method() {
    let Some(srv) = make_server().await else {
        return;
    };
    let md = srv
        .get_member(Parameters(GetMemberParams {
            type_name: "ТаблицаЗначений".into(),
            member_name: "Добавить".into(),
        }))
        .await;
    println!("--- get_member(ТаблицаЗначений.Добавить) ---\n{md}");
    assert!(md.contains("Добавить"));
}

#[tokio::test]
async fn get_members_value_table() {
    let Some(srv) = make_server().await else {
        return;
    };
    let md = srv
        .get_members(Parameters(TypeNameParams {
            type_name: "ТаблицаЗначений".into(),
        }))
        .await;
    println!("--- get_members(ТаблицаЗначений) ---\n{md}");
    assert!(md.contains("# ТаблицаЗначений"));
    assert!(md.contains("## Методы"));
    assert!(md.contains("## Свойства"));
}

#[tokio::test]
async fn parameterized_types_resolve_by_short_name_or_placeholder() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    for name in [
        "РегистрБухгалтерииНаборЗаписей",
        "РегистрБухгалтерииНаборЗаписей.<Имя регистра бухгалтерии>",
        "AccountingRegisterRecordSet",
    ] {
        let info = srv
            .info(Parameters(InfoParams {
                name: name.into(),
                kind: None,
            }))
            .await;
        let members = srv
            .get_members(Parameters(TypeNameParams {
                type_name: name.into(),
            }))
            .await;
        assert!(info.contains("Прочитать"), "{name}: {info}");
        assert_eq!(info, members);
    }
    let missing = srv
        .get_members(Parameters(TypeNameParams {
            type_name: "РегистрБухгалтерииНаборЗаписей.ВыдуманныйРегистр".into(),
        }))
        .await;
    assert!(missing.contains("Не найдено"));
}

#[tokio::test]
async fn get_constructors_returns_real_signatures() {
    let Some(srv) = make_server().await else {
        return;
    };
    let md = srv
        .get_constructors(Parameters(TypeNameParams {
            type_name: "ТаблицаЗначений".into(),
        }))
        .await;
    println!("--- get_constructors(ТаблицаЗначений) ---\n{md}");
    assert!(
        md.contains("Конструктор"),
        "результат должен содержать заголовок 'Конструктор'"
    );
    assert!(md.contains("Новый ТаблицаЗначений"));
}

#[tokio::test]
async fn get_enum_values_canonical_638() {
    let Some(srv) = make_server().await else {
        return;
    };
    let md = srv
        .get_enum_values(Parameters(TypeNameParams {
            type_name: "ТипРазмещенияТекстаТабличногоДокумента".into(),
        }))
        .await;
    println!("--- get_enum_values(ТипРазмещенияТекстаТабличногоДокумента) ---\n{md}");
    for name in ["Авто", "Забивать", "Обрезать", "Переносить"] {
        assert!(md.contains(name), "должен присутствовать '{name}'");
    }
}

#[tokio::test]
async fn get_enum_values_rejects_non_enum_type() {
    let Some(srv) = make_server().await else {
        return;
    };
    let md = srv
        .get_enum_values(Parameters(TypeNameParams {
            type_name: "ТаблицаЗначений".into(),
        }))
        .await;
    println!("--- get_enum_values(ТаблицаЗначений) ---\n{md}");
    assert!(md.contains("не является системным перечислением"));
}

#[tokio::test]
async fn validate_enum_canonical_638() {
    // Канонический баг #638: 'Перенос' нет, должно быть 'Переносить'.
    let Some(srv) = make_server().await else {
        return;
    };
    let json = srv
        .validate_enum(Parameters(ValidateEnumParams {
            type_name: "ТипРазмещенияТекстаТабличногоДокумента".into(),
            value_name: "Перенос".into(),
        }))
        .await;
    println!("--- validate_enum(...Перенос) ---\n{json}");
    let v: serde_json::Value = serde_json::from_str(&json).expect("json");
    assert_eq!(v["valid"], false);
    let similar: Vec<String> = v["similar"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["name"].as_str().unwrap().to_string())
        .collect();
    assert!(
        similar.iter().any(|s| s == "Переносить"),
        "должна быть подсказка 'Переносить', получено {similar:?}"
    );
}

#[tokio::test]
async fn validate_enum_accepts_valid_value() {
    let Some(srv) = make_server().await else {
        return;
    };
    let json = srv
        .validate_enum(Parameters(ValidateEnumParams {
            type_name: "ТипРазмещенияТекстаТабличногоДокумента".into(),
            value_name: "Переносить".into(),
        }))
        .await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["valid"], true);
}

#[tokio::test]
async fn validate_enum_accepts_value_with_english_synonym() {
    // Issue #2: `Windows_x86 (Windows_x86)` в справке — синоним с `_` не
    // отрезался, и значение объявлялось несуществующим.
    let Some(srv) = make_server().await else {
        return;
    };
    for (ty, val) in [
        ("ТипПлатформы", "Windows_x86"),
        ("ВариантИнтерфейсаКлиентскогоПриложения", "Версия8_2"),
    ] {
        let json = srv
            .validate_enum(Parameters(ValidateEnumParams {
                type_name: ty.into(),
                value_name: val.into(),
            }))
            .await;
        println!("--- validate_enum({ty}.{val}) ---\n{json}");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["valid"], true, "{ty}.{val}");
        let all: Vec<&str> = v["all_valid_values"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_str().unwrap())
            .collect();
        assert!(all.contains(&val), "имя без синонима в списке: {all:?}");
    }
}

#[tokio::test]
async fn validate_enum_open_collection_is_not_rejected() {
    // Issue #2: `ЦветаСтиля` / `БиблиотекаКартинок` пополняет конфигурация.
    let Some(srv) = make_server().await else {
        return;
    };
    for ty in ["ЦветаСтиля", "БиблиотекаКартинок"] {
        let json = srv
            .validate_enum(Parameters(ValidateEnumParams {
                type_name: ty.into(),
                value_name: "ПрикладноеЗначениеТест".into(),
            }))
            .await;
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["open_collection"], true, "{ty}");
        assert_eq!(v["valid"], true, "{ty}");
    }
}

#[tokio::test]
async fn validate_method_call_rejects_extra_argument() {
    let Some(srv) = make_server().await else {
        return;
    };
    // У 'СтрНайти' максимум 5 аргументов (Строка, Подстрока, НаправлениеПоиска,
    // НачальнаяПозиция, НомерВхождения). 6 аргументов должно дать valid=false.
    let json = srv
        .validate_method_call(Parameters(ValidateMethodCallParams {
            method_name: "СтрНайти".into(),
            arg_count: 6,
        }))
        .await;
    println!("--- validate_method_call(СтрНайти, 6) ---\n{json}");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["valid"], false);
    assert!(
        !v["signatures"].as_array().unwrap().is_empty(),
        "должна быть минимум одна сигнатура"
    );
}

#[tokio::test]
async fn validate_method_call_accepts_normal_call() {
    let Some(srv) = make_server().await else {
        return;
    };
    let json = srv
        .validate_method_call(Parameters(ValidateMethodCallParams {
            method_name: "СтрНайти".into(),
            arg_count: 2,
        }))
        .await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["valid"], true);
}

#[tokio::test]
async fn tools_whitelist_hides_and_blocks_tools() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    // Без белого списка доступно всё.
    assert!(srv.is_tool_allowed("search"));
    assert!(srv.is_tool_allowed("validate_module"));

    // Неизвестное имя в списке не роняет сервер и ничего не разрешает.
    // Клонируем, а не грузим hbk второй раз: загрузка индекса — десятки секунд.
    let srv2 = srv.clone().apply_tools_whitelist(&[
        "validate_module".to_string(),
        "нет_такого_инструмента".to_string(),
    ]);
    assert!(srv2.is_tool_allowed("validate_module"));
    assert!(!srv2.is_tool_allowed("search"));

    // С белым списком — только перечисленное.
    let srv = srv.apply_tools_whitelist(&["validate_module".to_string()]);
    assert!(srv.is_tool_allowed("validate_module"));
    assert!(!srv.is_tool_allowed("search"));
}

#[tokio::test]
async fn rebuild_symbol_index_refuses_when_source_is_not_lite() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    // Слот сконфигурирован, но источник — не lite (например, прямое чтение базы
    // code-index): пересобирать через этот инструмент нечего, это чужой индекс.
    let cfg = bsl_context_server::config::SymbolSourceConfig {
        kind: "code_index_db".to_string(),
        db_path: Some(std::path::PathBuf::from(r"C:\Repo1C\.code-index\index.db")),
        ..Default::default()
    };
    let srv = srv.with_sources(vec![("ut".to_string(), cfg, Ok(None))]);

    let json = srv
        .rebuild_symbol_index(Parameters(RebuildSymbolIndexParams {
            repo: Some("ut".to_string()),
        }))
        .await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["ok"], false);
    assert!(v["message"]
        .as_str()
        .unwrap()
        .contains("пересобирать нечего"));
}

#[tokio::test]
async fn rebuild_symbol_index_builds_database_and_creates_directory() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    let corpus = std::env::var("BSL_CONTEXT_CORPUS_PATH").unwrap_or_default();
    let root = std::path::Path::new(&corpus);
    if !root.exists() {
        eprintln!("skip: корпуса нет — задайте BSL_CONTEXT_CORPUS_PATH");
        return;
    }
    // Каталога заведомо нет — инструмент обязан его создать.
    let dir = std::env::temp_dir()
        .join("bslctx_rebuild_test")
        .join("nested");
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    let db = dir.join("wms_lite.db");

    let cfg = bsl_context_server::config::SymbolSourceConfig {
        kind: "lite".to_string(),
        root: Some(root.to_path_buf()),
        db_path: Some(db.clone()),
        ..Default::default()
    };
    let srv = srv.with_sources(vec![("wms".to_string(), cfg, Ok(None))]);

    let json = srv
        .rebuild_symbol_index(Parameters(RebuildSymbolIndexParams {
            repo: Some("wms".to_string()),
        }))
        .await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["ok"], true, "ответ: {json}");
    assert!(v["modules"].as_u64().unwrap() > 0);
    assert!(db.exists(), "база не создана");
    // Источник подменён в памяти.
    assert!(srv.slot("wms").unwrap().source.read().await.is_some());
    // Временный файл убран.
    assert!(!db.with_extension("db.tmp").exists());

    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

/// Источник в слоте пуст, но база на диске есть: валидация обязана поднять его
/// сама. До этой правки слот с `None` оставался пустым до перезапуска процесса —
/// сетевой источник ронял свой `healthy` навсегда, а пересоздать его было нечем.
#[tokio::test]
async fn validate_module_reconnects_source_on_demand() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    let dir = std::env::temp_dir().join("bslctx_reconnect_test");
    let _ = std::fs::remove_dir_all(&dir);
    let root = dir.join("dump");
    let module = root.join("base/CommonModules/Гло/Ext/Module.bsl");
    std::fs::create_dir_all(module.parent().unwrap()).unwrap();
    std::fs::write(&module, "Процедура ИмяИзГло() Экспорт\nКонецПроцедуры\n").unwrap();
    std::fs::write(
        root.join("base/CommonModules/Гло.xml"),
        "<?xml version=\"1.0\"?>\n<MetaDataObject><CommonModule><Properties><Name>Гло</Name><Global>true</Global></Properties></CommonModule></MetaDataObject>\n",
    )
    .unwrap();
    let db = dir.join("lite.db");
    lite_index::build(&root, &db, 0).expect("сборка индекса");

    // Слот настроен и база на месте, но источник в памяти НЕ поднят.
    let cfg = bsl_context_server::config::SymbolSourceConfig {
        kind: "lite".to_string(),
        root: Some(root.clone()),
        db_path: Some(db.clone()),
        ..Default::default()
    };
    let srv = srv.with_sources(vec![("ut".to_string(), cfg, Ok(None))]);
    assert!(srv.slot("ut").unwrap().source.read().await.is_none());

    let json = srv
        .validate_module(Parameters(ValidateModuleParams {
            source: "Процедура Тест()\n\tИмяИзГло();\nКонецПроцедуры".into(),
            level: None,
            profile: None,
            path: None,
            module_path: None,
            form_attributes: None,
            repo: Some("ut".to_string()),
        }))
        .await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert!(
        v.get("valid").is_some(),
        "ожидалась валидация, а не отказ: {json}"
    );
    assert!(
        srv.slot("ut").unwrap().source.read().await.is_some(),
        "источник должен быть поднят на лету"
    );
    // Имя из глобального общего модуля источник знает — ложной находки нет.
    assert_eq!(v["valid"], true, "неожиданные находки: {json}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn validate_module_rejects_unknown_repo() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    let cfg = bsl_context_server::config::SymbolSourceConfig {
        kind: "lite".to_string(),
        db_path: Some(std::path::PathBuf::from(r"C:\tools\bsl-context\ut_lite.db")),
        ..Default::default()
    };
    let srv = srv.with_sources(vec![("ut".to_string(), cfg, Ok(None))]);

    let json = srv
        .validate_module(Parameters(ValidateModuleParams {
            source: "Процедура Тест()\nКонецПроцедуры".into(),
            level: None,
            profile: None,
            path: None,
            module_path: None,
            form_attributes: None,
            repo: Some("нет-такого".to_string()),
        }))
        .await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["ok"], false);
    assert!(
        v["message"].as_str().unwrap().contains("ut"),
        "в сообщении должны быть перечислены доступные алиасы: {json}"
    );
}

#[tokio::test]
async fn validate_module_requires_repo_when_sources_configured() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    let cfg = bsl_context_server::config::SymbolSourceConfig {
        kind: "lite".to_string(),
        db_path: Some(std::path::PathBuf::from(r"C:\tools\bsl-context\ut_lite.db")),
        ..Default::default()
    };
    let srv = srv.with_sources(vec![("ut".to_string(), cfg, Ok(None))]);

    let json = srv
        .validate_module(Parameters(ValidateModuleParams {
            source: "Процедура Тест()\nКонецПроцедуры".into(),
            level: None,
            profile: None,
            path: None,
            module_path: None,
            form_attributes: None,
            repo: None,
        }))
        .await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["ok"], false);
    assert!(v["message"].as_str().unwrap().contains("repo обязателен"));
}

#[tokio::test]
async fn validate_module_without_sources_checks_platform_only() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    // Ни одной конфигурации не настроено — repo не нужен, проверка идёт только
    // против справки платформы (как до появления параметра repo).
    let json = srv
        .validate_module(Parameters(ValidateModuleParams {
            source: "Процедура Тест()\n\tА = ТипРазмещенияТекстаТабличногоДокумента.Перенос;\nКонецПроцедуры".into(),
            level: None,
            profile: None,
            path: None,
            module_path: None,
            form_attributes: None,
            repo: None,
        }))
        .await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert!(
        v.get("valid").is_some(),
        "ожидался обычный результат валидации: {json}"
    );
}

#[tokio::test]
async fn validate_module_degrades_when_lite_index_not_built() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    // Слот настроен (kind = "lite"), но источник — None: rebuild_symbol_index ни разу
    // не запускали. Отказывать нельзя: платформенный индекс исправен, и проверки
    // против него от имён конфигурации не зависят. Ответ — находки плюс признак
    // неполноты, а не {ok:false}.
    let cfg = bsl_context_server::config::SymbolSourceConfig {
        kind: "lite".to_string(),
        db_path: Some(std::path::PathBuf::from(r"C:\tools\bsl-context\ut_lite.db")),
        ..Default::default()
    };
    let srv = srv.with_sources(vec![("ut".to_string(), cfg, Ok(None))]);

    let json = srv
        .validate_module(Parameters(ValidateModuleParams {
            source: "Процедура Тест()\nКонецПроцедуры".into(),
            level: None,
            profile: None,
            path: None,
            module_path: None,
            form_attributes: None,
            repo: Some("ut".to_string()),
        }))
        .await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert!(
        v.get("valid").is_some(),
        "ожидалась валидация, а не отказ: {json}"
    );
    assert_eq!(
        v["symbols_available"], false,
        "признак неполноты обязателен: {json}"
    );
    assert!(
        v["degraded_reason"]
            .as_str()
            .unwrap()
            .contains("rebuild_symbol_index"),
        "причина должна указывать на rebuild_symbol_index: {json}"
    );
}

/// §4 ТЗ: платформенные находки не теряются при неподнятом источнике имён.
///
/// Проверочный модуль из ТЗ: `СЕГОДНЯ()` — такой функции в BSL нет. Раньше
/// вызов отвечал `{ok:false}`, и выдуманный метод проходил в готовый код.
#[tokio::test]
async fn validate_module_degraded_still_finds_invented_call() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    let cfg = bsl_context_server::config::SymbolSourceConfig {
        kind: "code_index_mcp".to_string(),
        url: Some("http://127.0.0.1:1/mcp".to_string()),
        repo: Some("ut".to_string()),
        ..Default::default()
    };
    let srv = srv.with_sources(vec![(
        "ut".to_string(),
        cfg,
        Err("code-index mcp: initialize не прошёл".to_string()),
    )]);

    let json = srv
        .validate_module(Parameters(ValidateModuleParams {
            source: "Функция ПолучитьДанные() Экспорт\n\tВозврат СЕГОДНЯ();\nКонецФункции".into(),
            level: None,
            profile: Some("full".to_string()),
            path: None,
            module_path: None,
            form_attributes: None,
            repo: Some("ut".to_string()),
        }))
        .await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        v["symbols_available"], false,
        "признак неполноты обязателен: {json}"
    );
    let errors = v["errors"].as_array().expect("errors обязателен");
    let finding = errors
        .iter()
        .find(|e| {
            e["message"]
                .as_str()
                .unwrap_or_default()
                .contains("СЕГОДНЯ")
        })
        .unwrap_or_else(|| panic!("находка по СЕГОДНЯ должна остаться: {json}"));
    // §4 п.2: находка остаётся, но с пониженной уверенностью — без имён
    // конфигурации утверждать «метода нет нигде» валидатор не вправе.
    assert_eq!(
        finding["confidence"], "low",
        "уверенность должна быть понижена: {json}"
    );
    // Текст последней ошибки подключения виден вызывающему, а не только в журнале.
    // Ошибка здесь — от повторной попытки (её сервер делает перед отказом), а не
    // та, что передана в слот на старте: смысл проверки в том, что причина названа.
    assert!(
        v["degraded_reason"]
            .as_str()
            .unwrap()
            .contains("initialize"),
        "причина отказа источника должна быть в ответе: {json}"
    );
}

/// §8 п.3 ТЗ: без имён конфигурации ни одной находки `UndeclaredMethod`
/// с высокой уверенностью — иначе повторяется случай с 1420 ложными находками
/// на каждый вызов процедуры глобального общего модуля.
#[tokio::test]
async fn validate_module_degraded_has_no_high_undeclared() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    let cfg = bsl_context_server::config::SymbolSourceConfig {
        kind: "code_index_mcp".to_string(),
        url: Some("http://127.0.0.1:1/mcp".to_string()),
        repo: Some("ut".to_string()),
        ..Default::default()
    };
    let srv = srv.with_sources(vec![("ut".to_string(), cfg, Err("нет связи".to_string()))]);

    let json = srv
        .validate_module(Parameters(ValidateModuleParams {
            source: "Процедура Тест()\n\tЗаписьЖурналаРегистрацииСлужебная();\n\t\
                     ПолучитьНастройкуПользователяСлужебная();\nКонецПроцедуры"
                .into(),
            level: None,
            profile: Some("full".to_string()),
            path: None,
            module_path: None,
            form_attributes: None,
            repo: Some("ut".to_string()),
        }))
        .await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    let high_undeclared = v["errors"]
        .as_array()
        .expect("errors обязателен")
        .iter()
        .filter(|e| e["kind"] == "undeclared_method" && e["confidence"] == "high")
        .count();
    assert_eq!(
        high_undeclared, 0,
        "лавина ложных High не должна вернуться: {json}"
    );
}

/// §7.1 ТЗ: состояние источников видно отдельным вызовом, без разбора текста
/// сообщения об ошибке.
#[tokio::test]
async fn symbol_sources_status_reports_state_and_error() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    let cfg = bsl_context_server::config::SymbolSourceConfig {
        kind: "code_index_mcp".to_string(),
        url: Some("http://127.0.0.1:1/mcp".to_string()),
        repo: Some("ut".to_string()),
        ..Default::default()
    };
    let srv = srv.with_sources(vec![(
        "ut".to_string(),
        cfg,
        Err("initialize не прошёл".to_string()),
    )]);

    let json = srv.symbol_sources_status().await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["ok"], true);
    let src = &v["sources"][0];
    assert_eq!(src["repo"], "ut");
    assert_eq!(src["kind"], "code_index_mcp");
    assert_eq!(src["connected"], false);
    assert_eq!(src["state"], "not_connected");
    assert!(
        src["last_error"].as_str().unwrap().contains("initialize"),
        "текст последней ошибки должен быть в ответе: {json}"
    );
}

/// §7.1 ТЗ: попытку подключения можно повторить снаружи. Источника по адресу
/// нет, поэтому проверяется сам факт попытки и внятность ответа, а не успех.
#[tokio::test]
async fn reconnect_symbol_source_reports_result() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    let cfg = bsl_context_server::config::SymbolSourceConfig {
        kind: "code_index_mcp".to_string(),
        url: Some("http://127.0.0.1:1/mcp".to_string()),
        repo: Some("ut".to_string()),
        timeout_ms: 300,
        ..Default::default()
    };
    let srv = srv.with_sources(vec![("ut".to_string(), cfg, Err("нет связи".to_string()))]);

    let json = srv
        .reconnect_symbol_source(Parameters(ReconnectSymbolSourceParams {
            repo: Some("ut".to_string()),
        }))
        .await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        v["ok"], true,
        "ok:false только когда repo не настроен: {json}"
    );
    assert_eq!(v["repo"], "ut");
    assert_eq!(v["state"], "not_connected");
    assert!(
        v["last_error"].is_string(),
        "причина обязана быть названа: {json}"
    );

    // repo не настроен — вот это уже отказ инструмента.
    let json = srv
        .reconnect_symbol_source(Parameters(ReconnectSymbolSourceParams {
            repo: Some("нет-такого".to_string()),
        }))
        .await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["ok"], false, "неизвестный repo — отказ: {json}");
}

#[tokio::test]
async fn validate_module_rejects_repo_when_no_sources_configured() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    // Сервер вообще без слотов (make_server их не настраивает), но клиент явно
    // просит repo — отказ должен называть причину, а не тихо съесть параметр.
    let json = srv
        .validate_module(Parameters(ValidateModuleParams {
            source: "Процедура Тест()\nКонецПроцедуры".into(),
            level: None,
            profile: None,
            path: None,
            module_path: None,
            form_attributes: None,
            repo: Some("ut".to_string()),
        }))
        .await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["ok"], false);
    assert!(
        v["message"]
            .as_str()
            .unwrap()
            .contains("не настроено ни одной конфигурации"),
        "сообщение: {json}"
    );
}

// ── Горячая перечитка config.toml (`reload_config`) ────────────────────────
//
// Сервер собирается клоном от `make_server()`: загрузка hbk — десятки секунд, а
// второй раз она тесту не нужна.

/// Записать config.toml во временный каталог и вернуть путь к нему.
///
/// `entries` — пары (алиас, db_path). Секции объявлены как `kind = "lite"` с
/// заведомо несуществующей базой: источник штатно остаётся «не собранным», и
/// наружу ни один запрос не уходит.
fn write_config(dir: &std::path::Path, entries: &[(&str, &str)]) -> PathBuf {
    let mut text = String::new();
    for (repo, db_path) in entries {
        // Литеральные строки TOML: в пути на Windows обратные слэши, и обычная
        // строка разбиралась бы как escape-последовательности.
        text.push_str(&format!(
            "[[symbol_sources]]\nrepo = \"{repo}\"\nkind = \"lite\"\ndb_path = '{db_path}'\n\n"
        ));
    }
    let path = dir.join("config.toml");
    std::fs::write(&path, text).expect("запись config.toml");
    path
}

fn string_array(v: &serde_json::Value, key: &str) -> Vec<String> {
    v[key]
        .as_array()
        .unwrap_or_else(|| panic!("поле {key} должно быть массивом: {v}"))
        .iter()
        .map(|x| x.as_str().unwrap().to_string())
        .collect()
}

/// Секция, дописанная в config.toml после старта, появляется в карте после перечитки.
#[tokio::test]
async fn reload_config_adds_section_written_after_start() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    let dir = tempfile::TempDir::new().unwrap();
    write_config(dir.path(), &[("ut", "C:/no/such/ut_lite.db")]);
    let srv = srv.with_config_path(dir.path().join("config.toml"));
    assert!(srv.slot("ut").is_none(), "слоты строит перечитка");

    // Первая перечитка — начальная карта из файла.
    let json = srv.reload_config().await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["ok"], true, "ответ: {json}");
    assert_eq!(
        string_array(&v, "added"),
        vec!["ut".to_string()],
        "ответ: {json}"
    );
    assert!(srv.slot("ut").is_some());

    // Секцию дописали уже на работающем сервере.
    write_config(
        dir.path(),
        &[
            ("ut", "C:/no/such/ut_lite.db"),
            ("bp", "C:/no/such/bp_lite.db"),
        ],
    );
    let json = srv.reload_config().await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["ok"], true, "ответ: {json}");
    assert_eq!(
        string_array(&v, "added"),
        vec!["bp".to_string()],
        "ответ: {json}"
    );
    assert!(
        srv.slot("bp").is_some(),
        "алиас должен быть в карте: {json}"
    );
    assert!(srv.slot("ut").is_some());
}

/// Неизменившийся слот остаётся тем же объектом (иначе у подключённого источника
/// погас бы кэш и разорвалась сессия к code-index), изменённый — пересоздаётся.
#[tokio::test]
async fn reload_config_keeps_unchanged_slot_and_recreates_changed() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    let dir = tempfile::TempDir::new().unwrap();
    write_config(
        dir.path(),
        &[
            ("ut", "C:/no/such/ut_lite.db"),
            ("bp", "C:/no/such/bp_lite.db"),
        ],
    );
    let srv = srv.with_config_path(dir.path().join("config.toml"));

    // Первая перечитка — начальная карта.
    let json = srv.reload_config().await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["ok"], true, "ответ: {json}");
    let ut_before = srv.slot("ut").unwrap();
    let bp_before = srv.slot("bp").unwrap();

    // «bp» правим, «ut» оставляем как был.
    write_config(
        dir.path(),
        &[
            ("ut", "C:/no/such/ut_lite.db"),
            ("bp", "C:/no/such/bp_lite_v2.db"),
        ],
    );
    let json = srv.reload_config().await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["ok"], true, "ответ: {json}");
    assert_eq!(
        string_array(&v, "unchanged"),
        vec!["ut".to_string()],
        "ответ: {json}"
    );
    assert_eq!(
        string_array(&v, "recreated"),
        vec!["bp".to_string()],
        "ответ: {json}"
    );
    assert!(
        Arc::ptr_eq(&ut_before, &srv.slot("ut").unwrap()),
        "неизменившийся слот должен остаться тем же объектом"
    );
    assert!(
        !Arc::ptr_eq(&bp_before, &srv.slot("bp").unwrap()),
        "изменённый слот должен быть пересоздан"
    );
}

/// Удалённая из файла секция уходит из карты.
#[tokio::test]
async fn reload_config_removes_deleted_section() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    let dir = tempfile::TempDir::new().unwrap();
    write_config(
        dir.path(),
        &[
            ("ut", "C:/no/such/ut_lite.db"),
            ("bp", "C:/no/such/bp_lite.db"),
        ],
    );
    let srv = srv.with_config_path(dir.path().join("config.toml"));
    let json = srv.reload_config().await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["ok"], true, "ответ: {json}");
    assert!(srv.slot("ut").is_some());

    write_config(dir.path(), &[("bp", "C:/no/such/bp_lite.db")]);
    let json = srv.reload_config().await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["ok"], true, "ответ: {json}");
    assert_eq!(
        string_array(&v, "removed"),
        vec!["ut".to_string()],
        "ответ: {json}"
    );
    assert!(
        srv.slot("ut").is_none(),
        "удалённый алиас должен уйти из карты: {json}"
    );
    assert!(srv.slot("bp").is_some());
}

/// Алиас, дописанный в файл после старта, подхватывается и `reconnect_symbol_source`:
/// переподключать нечего, если алиаса нет в карте, — поэтому вызов сначала перечитывает
/// config.toml.
#[tokio::test]
async fn reconnect_symbol_source_picks_up_section_written_after_start() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    let dir = tempfile::TempDir::new().unwrap();
    write_config(dir.path(), &[("ut", "C:/no/such/ut_lite.db")]);
    let srv = srv.with_config_path(dir.path().join("config.toml"));
    assert!(srv.slot("bp").is_none());

    write_config(
        dir.path(),
        &[
            ("ut", "C:/no/such/ut_lite.db"),
            ("bp", "C:/no/such/bp_lite.db"),
        ],
    );
    let json = srv
        .reconnect_symbol_source(Parameters(ReconnectSymbolSourceParams {
            repo: Some("bp".to_string()),
        }))
        .await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["ok"], true, "ответ: {json}");
    assert_eq!(v["repo"], "bp");
}

/// Сервер запущен без `--config` — перечитывать нечего, и это должно быть сказано
/// внятно, а не паникой.
#[tokio::test]
async fn reload_config_without_config_path_reports_refusal() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    let json = srv.reload_config().await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["ok"], false, "ответ: {json}");
    assert!(
        v["message"].as_str().unwrap().contains("без --config"),
        "сообщение: {json}"
    );
}

// ── Issue #13: проверка модуля по пути к файлу ─────────────────────────────

/// Сервер с единственным источником имён, у которого задан корень выгрузки.
/// Источник при этом не поднят (базы нет) — файл всё равно обязан прочитаться,
/// а ответ обязан нести отпечаток прочитанного.
async fn server_with_root(root: &std::path::Path) -> Option<BslContextServer> {
    let srv = make_server().await?;
    let cfg = bsl_context_server::config::SymbolSourceConfig {
        kind: "lite".to_string(),
        db_path: Some(root.join("нет-такой-базы.db")),
        root: Some(root.to_path_buf()),
        repo: Some("ut".to_string()),
        ..Default::default()
    };
    Some(srv.with_sources(vec![(
        "ut".to_string(),
        cfg,
        Err("база не собрана".to_string()),
    )]))
}

#[tokio::test]
async fn validate_module_by_path_reads_file_and_reports_fingerprint() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let nested = root
        .join("base")
        .join("CommonModules")
        .join("Тест")
        .join("Ext");
    std::fs::create_dir_all(&nested).unwrap();
    let module = nested.join("Module.bsl");
    std::fs::write(
        &module,
        "Процедура Тест()\n\tХ = Новый НетТакогоТипа;\nКонецПроцедуры\n",
    )
    .unwrap();

    let Some(srv) = server_with_root(root).await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    let json = srv
        .validate_module(Parameters(ValidateModuleParams {
            source: String::new(),
            path: Some("base/CommonModules/Тест/Ext/Module.bsl".to_string()),
            level: Some(3),
            profile: Some("full".to_string()),
            module_path: None,
            form_attributes: None,
            repo: Some("ut".to_string()),
        }))
        .await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();

    // module_path выведен из пути — модуль формы распознаётся сам, без параметра.
    assert_eq!(
        v["source_module_path"], "base/CommonModules/Тест/Ext/Module.bsl",
        "ответ: {json}"
    );
    assert!(v["source_path"].as_str().unwrap().ends_with("Module.bsl"));
    assert_eq!(
        v["source_bytes"].as_u64().unwrap(),
        std::fs::metadata(&module).unwrap().len(),
        "ответ: {json}"
    );
    assert!(v["source_modified"].as_str().is_some(), "ответ: {json}");

    // Текст дошёл до валидатора: несуществующий конструктор — находка.
    assert!(
        v["errors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "unknown_new_type"),
        "ответ: {json}"
    );
}

#[tokio::test]
async fn validate_module_by_path_refuses_file_outside_root() {
    let root_dir = tempfile::tempdir().unwrap();
    let outside_dir = tempfile::tempdir().unwrap();
    let alien = outside_dir.path().join("Чужой.bsl");
    std::fs::write(&alien, "Процедура Тест()\nКонецПроцедуры\n").unwrap();

    let Some(srv) = server_with_root(root_dir.path()).await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    for candidate in [
        alien.to_string_lossy().to_string(),
        "../Чужой.bsl".to_string(),
    ] {
        let json = srv
            .validate_module(Parameters(ValidateModuleParams {
                source: String::new(),
                path: Some(candidate.clone()),
                level: None,
                profile: None,
                module_path: None,
                form_attributes: None,
                repo: Some("ut".to_string()),
            }))
            .await;
        assert!(
            json.contains("выходит за корень") || json.contains("файл не найден"),
            "путь {candidate} должен быть отвергнут: {json}"
        );
    }
}

/// Путь в `source` — отказ, а не молчаливое `valid: true` (issue #13).
#[tokio::test]
async fn validate_module_refuses_path_passed_as_source() {
    let Some(srv) = make_server().await else {
        eprintln!("skip: hbk не найден");
        return;
    };
    let json = srv
        .validate_module(Parameters(ValidateModuleParams {
            source: r"b:\projects\x\src\cf\CommonModules\НетТакогоМодуля\Ext\Module.bsl"
                .to_string(),
            path: None,
            level: Some(3),
            profile: Some("full".to_string()),
            module_path: None,
            form_attributes: None,
            repo: None,
        }))
        .await;
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["ok"], false, "ответ: {json}");
    assert!(
        v["message"].as_str().unwrap().contains("ПУТЬ к файлу"),
        "сообщение: {json}"
    );
    assert!(
        v.get("valid").is_none(),
        "вместо ложного valid: true должен быть отказ: {json}"
    );
}

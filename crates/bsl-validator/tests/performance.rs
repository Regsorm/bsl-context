use bsl_validator::{validate_module_with_profile, Profile};
use platform_index::PlatformIndex;

fn check(src: &str, expected: &[&str]) {
    let index = PlatformIndex::new();
    let result = validate_module_with_profile(&index, src, None, None, 3, Profile::Full);
    assert!(result.tree_parsed);
    assert!(
        result.query_parse_failures.is_empty(),
        "{:?}",
        result.query_parse_failures
    );
    let kinds: Vec<_> = result.performance.iter().map(|f| f.kind).collect();
    assert_eq!(kinds, expected, "{src}");
    assert_eq!(result.valid, result.errors.is_empty());
    assert!(
        validate_module_with_profile(&index, src, None, None, 3, Profile::Strict)
            .performance
            .is_empty()
    );
}

fn in_loop(setup: &str, body: &str, expected: &[&str]) {
    check(&format!("Процедура Тест(Коды)\n{setup}\nДля Каждого Код Из Коды Цикл\n{body}\nКонецЦикла;\nКонецПроцедуры"),expected);
}

#[test]
fn repeated_reads() {
    in_loop("З = Новый Запрос;", "З.Выполнить();", &["query_in_loop"]);
    in_loop(
        "",
        "Товар = Справочники.Товары.НайтиПоКоду(Код);",
        &["manager_lookup_in_loop"],
    );
    in_loop(
        "",
        "Имя = ОбщегоНазначения.ЗначениеРеквизитаОбъекта(Код, \"Имя\");",
        &["bsp_read_in_loop"],
    );
    in_loop(
        "З = Новый Запрос; З = Новый Структура;",
        "З.Выполнить(); Обертка.Товары.НайтиПоКоду(Код);",
        &[],
    );
    in_loop("", "// З.Выполнить();\nТекст = \"З.Выполнить();\";", &[]);
}

#[test]
fn projected_reference_and_scalar() {
    let setup = r#"З = Новый Запрос;
З.Текст = "ВЫБРАТЬ Т.Ссылка КАК Товар, Т.Наименование КАК Имя ИЗ Справочник.Товары КАК Т";
В = З.Выполнить().Выбрать();"#;
    in_loop(
        setup,
        "Имя = В.Товар.Наименование; Текст = Строка(В.Товар);",
        &["reference_field_in_loop", "reference_presentation_in_loop"],
    );
    in_loop(
        setup,
        "Имя = В.Имя; Текст = Строка(В.Имя); Имя = Код.Товар.Наименование;",
        &[],
    );
    in_loop(
        setup,
        "В = Новый Структура; Имя = В.Товар.Наименование;",
        &[],
    );
}

#[test]
fn loaded_object_must_be_read_only() {
    let load = "Т = Справочники.Товары.НайтиПоКоду(Код); Об = Т.ПолучитьОбъект();";
    check(
        &format!("{load} Имя = Об.Наименование;"),
        &["object_for_attribute"],
    );
    check(
        &format!("{load} Имя = Об.Наименование; Об.Записать();"),
        &[],
    );
    check(&format!("{load} Об.Наименование = Имя;"), &[]);
}

#[test]
fn local_calls_and_cycles() {
    check(
        "Процедура Начало(Строки)
    Для Каждого Стр Из Строки Цикл Прочитать(Стр); КонецЦикла;
КонецПроцедуры
Процедура Прочитать(Стр)
    ВычислитьДанные(Стр);
КонецПроцедуры
Процедура ВычислитьДанные(Стр)
    З = Новый Запрос; З.Выполнить();
КонецПроцедуры",
        &["local_query_in_loop"],
    );
    check(
        "Procedure Recur()
    While True Do Recur(); EndDo;
EndProcedure",
        &[],
    );
    check(
        "&НаКлиенте
Процедура Заполнить(Строки)
    Для Каждого Стр Из Строки Цикл НаСервер(Стр); КонецЦикла;
КонецПроцедуры
&НаСервереБезКонтекста
Процедура НаСервер(Стр)
КонецПроцедуры",
        &["server_call_in_loop"],
    );
}

#[test]
fn collections_and_records() {
    in_loop(
        "Т = Новый ТаблицаЗначений;",
        "Строки = Т.НайтиСтроки(Отбор);",
        &["table_search_in_loop"],
    );
    in_loop(
        "Т = Новый ТаблицаЗначений; Т.Индексы.Добавить(\"Код\");",
        "Строки = Т.НайтиСтроки(Отбор);",
        &[],
    );
    in_loop(
        "Текст = \"\";",
        "Текст = Текст + Код;",
        &["string_append_in_loop"],
    );
    in_loop("Сумма = 0;", "Сумма = Сумма + Код;", &[]);
    in_loop(
        "Набор = РегистрыСведений.Цены.СоздатьНаборЗаписей();",
        "Стр = Набор.Добавить(); Набор.Записать();",
        &["record_set_write_in_loop"],
    );
}

#[test]
fn query_shapes() {
    check(
        r#"З = Новый Запрос("ВЫБРАТЬ А.Код ИЗ Справочник.Товары КАК А
    |ЛЕВОЕ СОЕДИНЕНИЕ Справочник.Коды КАК Б ПО А.Код = Б.Код,
    |РегистрСведений.Курсы.СрезПоследних(, Валюта В (ВЫБРАТЬ Код ИЗ ВТ)) КАК К");"#,
        &[],
    );
    let columns = r#"З = Новый Запрос("ВЫБРАТЬ А.Код,
    | А.* ИЗ Справочник.Товары КАК А");"#;
    let result =
        validate_module_with_profile(&PlatformIndex::new(), columns, None, None, 3, Profile::Full);
    assert_eq!(result.performance[0].line, 2);
    for (text,expected) in [
        ("ВЫБРАТЬ * ИЗ Справочник.Товары КАК Т","select_all_fields"),
        ("ВЫБРАТЬ Т.Родитель.Ссылка ИЗ Справочник.Товары КАК Т","redundant_ref"),
        ("ВЫБРАТЬ Т.Регистратор.Дата ИЗ РегистрНакопления.ОстаткиТоваров КАК Т","composite_ref_dereference"),
        ("ВЫБРАТЬ Т.Код ИЗ Документ.Заказ КАК Т ГДЕ ГОД(Т.Дата) = &Год","computed_filter_field"),
        ("ВЫБРАТЬ Т.Код ИЗ Справочник.Товары КАК Т СОЕДИНЕНИЕ Справочник.Коды КАК К ПО К.Код В (ВЫБРАТЬ А.Код ИЗ ВТ КАК А)","subquery_in_join_condition"),
        ("ВЫБРАТЬ Т.Код ИЗ Справочник.Товары КАК Т СОЕДИНЕНИЕ РегистрНакопления.Товары.Остатки() КАК О ПО Т.Ссылка = О.Товар","join_with_virtual_table")
    ] {check(&format!("З = Новый Запрос(\"{text}\");"),&[expected]);}
    check(
        r#"З = Новый Запрос("ВЫБРАТЬ КОЛИЧЕСТВО(*), Т.Цена * 2 ИЗ Справочник.Товары КАК Т ГДЕ Т.Код = &Код");"#,
        &[],
    );
}
#[test]
fn distinguish_specific_and_composite_references() {
    struct Symbols;
    impl bsl_validator::SymbolSource for Symbols {
        fn method_exists(&self, _: &str) -> bool {
            false
        }
        fn describe(&self) -> String {
            "test".into()
        }
        fn object_schema(&self, _: &str, _: &str) -> Option<bsl_validator::ObjectSchema> {
            Some(bsl_validator::ObjectSchema {
                field_types: [
                    (
                        "основание".into(),
                        "документссылка.заказ | документссылка.чек".into(),
                    ),
                    ("заказ".into(), "документссылка.заказ".into()),
                ]
                .into(),
                ..Default::default()
            })
        }
    }
    let code = r#"З = Новый Запрос("ВЫБРАТЬ Т.Заказ.Дата,
    | Т.Основание.Дата ИЗ Документ.Чек КАК Т");"#;
    let r = bsl_validator::validate_module_with_symbols(
        &PlatformIndex::new(),
        code,
        3,
        Profile::Full,
        None,
        None,
        Some(&Symbols),
    );
    assert_eq!(r.performance.len(), 2);
    assert_eq!(r.performance[0].kind, "single_ref_dereference");
    assert_eq!(r.performance[1].line, 2);
    assert_eq!(r.performance[1].kind, "composite_ref_dereference");
    check(code, &[]);
}

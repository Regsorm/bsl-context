use bsl_validator::{validate_module_with_symbols_and_form_kind, ExprErrorKind as K, Profile};
use platform_index::{EnumValue, PlatformIndex, Type};
use std::collections::HashSet;

fn count(src: &str, kind: K) -> usize {
    count_with_form(src, kind, "Товар")
}
fn count_with_form(src: &str, kind: K, element: &str) -> usize {
    let mut index = PlatformIndex::new();
    index.insert_type(Type {
        name_ru: "ВидПоляФормы".into(),
        name_en: "FormFieldType".into(),
        description: String::new(),
        methods: vec![],
        properties: vec![],
        constructors: vec![],
        enum_values: vec![EnumValue {
            name_ru: "Флажок".into(),
            name_en: "CheckBox".into(),
            description: String::new(),
            note: None,
        }],
        note: None,
        availability: None,
    });
    validate_module_with_symbols_and_form_kind(
        &index,
        src,
        3,
        Profile::Full,
        Some("CommonForms/Test/Ext/Form/Module.bsl"),
        None,
        None,
        None,
        Some(&HashSet::from([element.into()])),
    )
    .errors
    .iter()
    .filter(|e| e.kind == kind)
    .count()
}
#[test]
fn declaration_order() {
    assert_eq!(
        count(
            "#Если Клиент Тогда\nХ = 1;\n#Иначе\nПроцедура П()\nКонецПроцедуры\n#КонецЕсли",
            K::DeclarationAfterStatement
        ),
        0
    );
    let proc = "&НаКлиенте\nПроцедура Тест()\nСообщить(1);\nКонецПроцедуры";
    assert_eq!(
        count(
            &format!(
                "#Область Начало\nХ = Ложь;\n#КонецОбласти\n#Область Потом\n{proc}\n#КонецОбласти"
            ),
            K::DeclarationAfterStatement
        ),
        1
    );
    assert_eq!(
        count(
            &format!("Перем Х;\n{proc}\nХ = 1;"),
            K::DeclarationAfterStatement
        ),
        0
    );
    assert_eq!(
        count(
            "Run();\nFunction Test()\nReturn 1;\nEndFunction",
            K::DeclarationAfterStatement
        ),
        1
    );
}
#[test]
fn matching_end() {
    for (start, end, n) in [
        ("Процедура", "КонецФункции", 1),
        ("Function", "EndProcedure", 1),
        ("Процедура", "EndProcedure", 0),
        ("Function", "КонецФункции", 0),
    ] {
        assert_eq!(
            count(&format!("{start} Тест()\n{end}"), K::UnbalancedModuleBlock),
            n
        );
    }
}
#[test]
fn enum_or_variable() {
    for (params, expr, n) in [
        ("", "ТипЭлементаУправления.Флажок", 1),
        ("ТипЭлементаУправления", "ТипЭлементаУправления.Флажок", 0),
        ("", "ВидПоляФормы.Флажок", 0),
        ("", "ВидПоляФормм.Флажок", 1),
        ("", "Объект.Флажок", 0),
    ] {
        assert_eq!(
            count(
                &format!("Процедура Тест({params})\nХ = {expr};\nКонецПроцедуры"),
                K::UnknownEnumType
            ),
            n,
            "{expr}"
        );
    }
}
#[test]
fn callbacks() {
    for (args, decl, missing, private) in [
        (r#""Тест", ЭтотОбъект"#, "", 1, 0),
        (
            r#""Тест", ЭтотОбъект"#,
            "Процедура Тест()\nКонецПроцедуры",
            0,
            1,
        ),
        (
            r#""тест", ЭтаФорма"#,
            "Процедура Тест() Экспорт\nКонецПроцедуры",
            0,
            0,
        ),
        (r#""Тест", ДругаяФорма"#, "", 0, 0),
        (r#""Тест" + Имя, ЭтотОбъект"#, "", 0, 0),
        (
            r#""Тест", ЭтотОбъект"#,
            "Функция Тест() Экспорт\nВозврат 1;\nКонецФункции",
            0,
            0,
        ),
        ("Имя, ЭтотОбъект", "", 0, 0),
    ] {
        let src = format!(
            "Процедура Начало()\nА = Новый ОписаниеОповещения({args});\nКонецПроцедуры\n{decl}"
        );
        assert_eq!(count(&src, K::UnknownNotificationHandler), missing, "{src}");
        assert_eq!(
            count(&src, K::NonExportedNotificationHandler),
            private,
            "{src}"
        );
    }
}
#[test]
fn guard_scope() {
    for (cond, n) in [
        (r#"НЕ Элементы.Найти("Поле") = Неопределено"#, 2),
        (r#"Элементы.Найти("Поле") <> Неопределено"#, 2),
        (r#"Элементы.Найти("Другое") <> Неопределено"#, 3),
        (r#"Элементы.Найти("Поле") = Неопределено"#, 3),
    ] {
        let access = "Элементы.Поле.Видимость = Истина;";
        assert_eq!(
            count(
                &format!("Если {cond} Тогда\n{access}\nИначе\n{access}\nКонецЕсли;\n{access}"),
                K::UnknownFormElement
            ),
            n,
            "{cond}"
        );
    }
}
#[test]
fn only_literal_added_is_known() {
    assert_eq!(count("Элементы.Добавить(\"Поле\", Тип(\"ПолеФормы\"));\nЭлементы.Поле.Видимость = Истина;\nЭлементы.Опечатка.Видимость = Ложь;",K::UnknownFormElement),1);
}

#[test]
fn qualified_insert_and_dynamic_insert_preserve_typos() {
    let src = r#"Группа = ЭтаФорма.Элементы.Вставить("Новая", Тип("ГруппаФормы"), Элементы.Товар);
Элементы.Вставить(Имя, Тип("ПолеФормы"), Элементы.Товар);
ЭтаФорма.Элементы.Добавить("Строка" + Номер, Тип("ПолеФормы"));
Элементы.Новая.Видимость = Истина;
Элементы.Другая.Видимость = Ложь;"#;
    assert_eq!(count(src, K::UnknownFormElement), 1);
    assert_eq!(
        count(&src.replace("Другая", "Новая"), K::UnknownFormElement),
        0
    );
}

#[test]
fn xml_attribute_masks_enum_candidate() {
    let src = "Процедура Тест()\nХ = ТипЭлементаУправления.Флажок;\nКонецПроцедуры";
    assert_eq!(
        count_with_form(src, K::UnknownEnumType, "ТипЭлементаУправления"),
        0
    );
    assert_eq!(count_with_form(src, K::UnknownEnumType, "Другое"), 1);
}

use bsl_validator::{
    validate_module_with_profile, validate_module_with_symbols, ExprErrorKind, Profile,
    SymbolSource,
};
use platform_index::{Method, PlatformIndex, Property, Type};

fn method(name_ru: &str, name_en: &str, return_type: &str) -> Method {
    Method {
        name_ru: name_ru.into(),
        name_en: name_en.into(),
        description: String::new(),
        is_procedure: false,
        return_type: return_type.into(),
        signatures: Vec::new(),
        note: None,
        availability: None,
    }
}

fn platform_type(name: &str, methods: Vec<Method>) -> Type {
    Type {
        name_ru: name.into(),
        name_en: String::new(),
        description: String::new(),
        note: None,
        methods,
        properties: Vec::new(),
        constructors: Vec::new(),
        enum_values: Vec::new(),
        availability: None,
    }
}

fn index() -> PlatformIndex {
    let mut index = PlatformIndex::new();
    let mut document = platform_type("ДокументОбъект.<Имя документа>", vec![]);
    document.properties.push(Property {
        name_ru: "Движения".into(),
        name_en: "RegisterRecords".into(),
        description: String::new(),
        note: None,
        type_name: "КоллекцияДвижений".into(),
        readonly: true,
        availability: None,
    });
    let mut record_set = platform_type(
        "РегистрБухгалтерииНаборЗаписей.<Имя регистра> (AccountingRegisterRecordSet.<Register name>)",
        vec![method("Прочитать", "Read", "")],
    );
    record_set.properties.push(Property {
        name_ru: "Отбор".into(),
        name_en: "Filter".into(),
        description: String::new(),
        note: None,
        type_name: "Отбор".into(),
        readonly: true,
        availability: None,
    });
    let mut description = platform_type("ОписаниеТипов", vec![]);
    description.name_en = "TypeDescription".into();
    for ty in [
        platform_type(
            "РегистрБухгалтерииМенеджер.<Имя регистра> (AccountingRegisterManager.<Register name>)",
            vec![method(
                "СоздатьНаборЗаписей",
                "CreateRecordSet",
                "РегистрБухгалтерииНаборЗаписей.<Имя регистра>",
            )],
        ),
        record_set,
        platform_type("Отбор", vec![method("Очистить", "Clear", "")]),
        platform_type(
            "ДокументМенеджер.<Имя документа>",
            vec![method(
                "СоздатьДокумент",
                "CreateDocument",
                "ДокументОбъект.<Имя документа>",
            )],
        ),
        document,
        platform_type(
            "КоллекцияДвижений",
            vec![method(
                "Получить",
                "Get",
                "РегистрБухгалтерииНаборЗаписей.<Имя регистра>",
            )],
        ),
        description,
    ] {
        index.insert_type(ty);
    }
    index
}

struct NoCustomMethods;

impl SymbolSource for NoCustomMethods {
    fn method_exists(&self, _name_lower: &str) -> bool {
        false
    }

    fn describe(&self) -> String {
        "test".into()
    }
}

fn member_lines(index: &PlatformIndex, src: &str, path: Option<&str>, level: u8) -> Vec<u32> {
    validate_module_with_symbols(
        index,
        src,
        level,
        Profile::Full,
        path,
        None,
        Some(&NoCustomMethods),
    )
    .errors
    .into_iter()
    .filter(|e| e.kind == ExprErrorKind::UnknownTypeMember)
    .map(|e| e.line)
    .collect()
}

#[test]
fn factory_result_uses_documented_type_at_level_three() {
    let index = index();
    let src = "Набор = РегистрыБухгалтерии.РегистрА.СоздатьНаборЗаписей();\nНабор.Прочитать();\nНабор.Читать();";
    assert!(member_lines(&index, src, None, 2).is_empty());
    assert_eq!(member_lines(&index, src, None, 3), [3]);
    assert!(
        validate_module_with_profile(&index, src, None, None, 3, Profile::Full)
            .errors
            .iter()
            .all(|finding| finding.kind != ExprErrorKind::UnknownTypeMember)
    );
    let shadowed = format!("Процедура П(РегистрыБухгалтерии)\n{src}\nКонецПроцедуры");
    assert!(member_lines(&index, &shadowed, None, 3).is_empty());
    let reassigned = src.replace(
        "Набор.Читать();",
        "Набор = НеизвестныйОбъект;\nНабор.Читать();",
    );
    assert!(member_lines(&index, &reassigned, None, 3).is_empty());
}

#[test]
fn factory_type_does_not_escape_its_branch() {
    let index = index();
    let src = "Процедура П(Записи)\nЕсли Условие Тогда\n    Записи = РегистрыБухгалтерии.РегистрА.СоздатьНаборЗаписей();\n    Записи.Читать();\nИначе\n    Записи.МетодДругогоТипа();\nКонецЕсли;\nЗаписи.МетодДругогоТипа();\nКонецПроцедуры";
    assert_eq!(member_lines(&index, src, None, 3), [4]);
}

#[test]
fn factory_record_set_filter_keeps_its_configuration_fields() {
    let index = index();
    let src = "Набор = РегистрыБухгалтерии.РегистрА.СоздатьНаборЗаписей();\nОтборРегистра = Набор.Отбор;\nОтборРегистра.Регистратор.Установить(Ссылка);\nНабор.Читать();";
    assert_eq!(member_lines(&index, src, None, 3), [4]);
}

#[test]
fn movement_iterator_checks_the_item_only_inside_the_loop() {
    let index = index();
    let src = "Объект = Документы.ДокументА.СоздатьДокумент();\nДля Каждого Записи Из Объект.Движения Цикл\n    Записи.Прочитать();\n    Записи.Читать();\nКонецЦикла;\nЗаписи.Читать();";
    assert_eq!(member_lines(&index, src, None, 3), [4]);
    let own_document = "Для Каждого Записи Из Движения Цикл\n    Записи.Читать();\nКонецЦикла;";
    assert!(member_lines(&index, own_document, None, 3).is_empty());
    assert_eq!(
        member_lines(
            &index,
            own_document,
            Some("Documents/ДокументА/Ext/ObjectModule.bsl"),
            3
        ),
        [2]
    );
}

#[test]
fn movement_collection_keeps_configuration_properties_open() {
    let index = index();
    let src = "Объект = Документы.ДокументА.СоздатьДокумент();\nДвижения = Объект.Движения;\nНабор = Движения.ИмяРегистра;\nДвижения.НеизвестныйМетод();";
    assert_eq!(member_lines(&index, src, None, 3), [4]);
}

#[test]
fn type_description_checks_only_static_strings_and_accepts_primitives() {
    let index = index();
    let src = r#"Описание = Новый ОписаниеТипов("Строка, ДокументСсылка, НетТакогоТипа");
Описание2 = New TypeDescription("Number, String, MetadataObject");
Описание5 = Новый ОписаниеТипов("ОбъектМетаданных");
Описание3 = Новый ОписаниеТипов("Строка," + ИмяТипа);
Описание4 = Новый ОписаниеТипов(СписокТипов);"#;
    let errors: Vec<_> = validate_module_with_profile(&index, src, None, None, 3, Profile::Full)
        .errors
        .into_iter()
        .filter(|e| e.kind == ExprErrorKind::UnknownTypeDescriptionType)
        .collect();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors.iter().all(|e| e.line == 1));
    assert!(errors[0].message.contains("ДокументСсылка"));
    assert!(errors[1].message.contains("НетТакогоТипа"));
}

#[test]
fn procedure_requires_known_receiver_and_value_context() {
    let mut index = PlatformIndex::new();
    let mut procedure = method("Прочитать", "Read", "");
    procedure.is_procedure = true;
    index.insert_type(platform_type("Писатель", vec![procedure]));
    index.insert_type(platform_type(
        "Читатель",
        vec![method("Прочитать", "Read", "Булево")],
    ));
    index.insert_type(platform_type(
        "БезСигнатуры",
        vec![method("Прочитать", "Read", "")],
    ));
    for (ty, statement, expected) in [
        ("Писатель", "Х = Об.Прочитать();", 1),
        ("Писатель", "Х = Об.Read();", 1),
        ("Писатель", "Об.Прочитать();", 0),
        ("Читатель", "Х = Об.Прочитать();", 0),
        ("БезСигнатуры", "Х = Об.Прочитать();", 0),
        ("Писатель", "Об = Вход; Х = Об.Прочитать();", 0),
    ] {
        let src = format!("Процедура Тест(Вход)\nОб = Новый {ty};\n{statement}\nКонецПроцедуры");
        let result = validate_module_with_profile(&index, &src, None, None, 3, Profile::Full);
        assert_eq!(
            result
                .errors
                .iter()
                .filter(|e| e.kind == ExprErrorKind::ProcedureAsFunction)
                .count(),
            expected,
            "{src} {result:?}"
        );
    }
}

//! 搜索语法的单元测试（`docs/05` LIB-10 验收：≥ 40 条，含错误输入）。

use rusqlite::types::Value;

use super::lexer::{CompareOp, TokenKind, tokenize};
use super::parser::{Expr, ParsedQuery, parse};
use super::{compile_query, find_field};

/// 固定“当前时间”，让日期字段断言可复现。
const NOW: i64 = 1_800_000_000;
const DAY: i64 = 86_400;

fn parse_ok(input: &str) -> ParsedQuery {
    parse(input).unwrap_or_else(|error| panic!("应能解析 {input:?}：{error:?}"))
}

fn parse_err(input: &str) -> super::SearchSyntaxError {
    parse(input).expect_err(&format!("应报语法错误：{input:?}"))
}

fn condition_of(input: &str) -> (String, CompareOp, String) {
    match parse_ok(input) {
        ParsedQuery::Filter(Expr::Condition {
            field, op, value, ..
        }) => (field.name.to_string(), op, value),
        other => panic!("应为字段条件：{other:?}"),
    }
}

fn compiled(input: &str) -> (String, Vec<Value>) {
    let compiled = compile_query(input, 1, NOW).expect("应能编译");
    (compiled.where_sql, compiled.params)
}

// ---------- 词法（8）----------

#[test]
fn lexes_plain_words_and_whitespace() {
    let kinds: Vec<TokenKind> = tokenize("star fall")
        .expect("分词")
        .into_iter()
        .map(|token| token.kind)
        .collect();
    assert_eq!(
        kinds,
        vec![
            TokenKind::Word("star".into()),
            TokenKind::Word("fall".into())
        ]
    );
}

#[test]
fn lexes_all_operators() {
    for (input, expected) in [
        (":", CompareOp::Contains),
        ("=", CompareOp::Equal),
        (">", CompareOp::Greater),
        (">=", CompareOp::GreaterEqual),
        ("<", CompareOp::Less),
        ("<=", CompareOp::LessEqual),
    ] {
        let kinds: Vec<TokenKind> = tokenize(&format!("rating{input}4"))
            .expect("分词")
            .into_iter()
            .map(|token| token.kind)
            .collect();
        assert!(kinds.contains(&TokenKind::Op(expected)), "{input}");
    }
}

#[test]
fn lexes_keyword_not_inside_words() {
    let kinds: Vec<TokenKind> = tokenize("android OR nothing")
        .expect("分词")
        .into_iter()
        .map(|token| token.kind)
        .collect();
    assert_eq!(
        kinds,
        vec![
            TokenKind::Word("android".into()),
            TokenKind::Or,
            TokenKind::Word("nothing".into()),
        ],
        "android/nothing 不应被当成 AND/NOT"
    );
}

#[test]
fn lexes_minus_only_at_token_start() {
    let kinds: Vec<TokenKind> = tokenize("- read:true spider-man")
        .expect("分词")
        .into_iter()
        .map(|token| token.kind)
        .collect();
    assert_eq!(kinds[0], TokenKind::Minus);
    assert!(kinds.contains(&TokenKind::Word("spider-man".into())));
}

#[test]
fn lexes_nested_parens_positions() {
    let tokens = tokenize("(a:(b))").expect("分词");
    assert_eq!(tokens[0].position, 1);
    assert_eq!(tokens.last().map(|token| token.position), Some(7));
}

#[test]
fn lexes_quoted_value_with_spaces() {
    let kinds: Vec<TokenKind> = tokenize("title:\"Star fall\"")
        .expect("分词")
        .into_iter()
        .map(|token| token.kind)
        .collect();
    assert_eq!(kinds[2], TokenKind::Quoted("Star fall".into()));
}

#[test]
fn lexes_empty_quotes_as_empty_value() {
    let kinds: Vec<TokenKind> = tokenize("title:\"\"")
        .expect("分词")
        .into_iter()
        .map(|token| token.kind)
        .collect();
    assert_eq!(kinds[2], TokenKind::Quoted(String::new()));
}

#[test]
fn lexer_reports_unterminated_quote() {
    let error = tokenize("series:\"oops").expect_err("应报错");
    assert_eq!(error.position, 8);
}

// ---------- 解析（12）----------

#[test]
fn parses_empty_query_as_no_filter() {
    assert_eq!(parse_ok(""), ParsedQuery::Empty);
    assert_eq!(parse_ok("   "), ParsedQuery::Empty);
}

#[test]
fn parses_free_text() {
    assert!(matches!(
        parse_ok("starfall"),
        ParsedQuery::Filter(Expr::FreeText { .. })
    ));
}

#[test]
fn parses_text_condition_with_colon() {
    let (field, op, value) = condition_of("series:Starfall");
    assert_eq!((field.as_str(), op), ("series", CompareOp::Contains));
    assert_eq!(value, "Starfall");
}

#[test]
fn parses_quoted_condition_value() {
    let (_, _, value) = condition_of("title:\"Star fall\"");
    assert_eq!(value, "Star fall");
}

#[test]
fn parses_spaces_around_operator() {
    let (field, op, value) = condition_of("rating >= 4");
    assert_eq!((field.as_str(), op), ("rating", CompareOp::GreaterEqual));
    assert_eq!(value, "4");
}

#[test]
fn parses_implicit_and_as_and() {
    let parsed = parse_ok("read:false 未读");
    assert!(matches!(parsed, ParsedQuery::Filter(Expr::And(_, _))));
}

#[test]
fn parses_explicit_and_or_and_not() {
    assert!(matches!(
        parse_ok("read:false AND rating>=4"),
        ParsedQuery::Filter(Expr::And(_, _))
    ));
    assert!(matches!(
        parse_ok("read:false OR rating>=4"),
        ParsedQuery::Filter(Expr::Or(_, _))
    ));
    assert!(matches!(
        parse_ok("NOT read:true"),
        ParsedQuery::Filter(Expr::Not(_))
    ));
    assert!(matches!(
        parse_ok("-read:true"),
        ParsedQuery::Filter(Expr::Not(_))
    ));
}

#[test]
fn parses_parens_for_precedence() {
    let parsed = parse_ok("(read:false OR rating>=4) filename:cbz");
    match parsed {
        ParsedQuery::Filter(Expr::And(left, _)) => {
            assert!(matches!(*left, Expr::Or(_, _)), "括号应改变结合顺序");
        }
        other => panic!("应为 AND：{other:?}"),
    }
}

#[test]
fn parses_multiple_conditions_in_sequence() {
    let parsed = parse_ok("series:Starfall AND volume:2 AND rating>=4");
    fn depth(expr: &Expr) -> usize {
        match expr {
            Expr::And(left, _) => 1 + depth(left),
            _ => 0,
        }
    }
    match parsed {
        ParsedQuery::Filter(expr) => assert_eq!(depth(&expr), 2, "三个条件应产生两层 AND"),
        other => panic!("应为条件：{other:?}"),
    }
}

#[test]
fn parses_field_names_case_insensitively() {
    let (field, _, _) = condition_of("HasBeenOpened:true");
    assert_eq!(field, "hasbeenopened");
}

#[test]
fn parses_summary_alias_as_synopsis() {
    let (field, _, _) = condition_of("summary:向导");
    assert_eq!(field, "synopsis");
}

#[test]
fn parses_label_and_list_special_fields() {
    assert_eq!(condition_of("label:\"待重读\"").0, "label");
    assert_eq!(condition_of("list:favorites").0, "list");
}

// ---------- 解析错误（10）----------

#[test]
fn rejects_unknown_field_with_position() {
    let error = parse_err("nonsense:1");
    assert_eq!(error.position, 1);
    assert!(error.message.contains("未知字段"), "{error:?}");
}

#[test]
fn rejects_unsupported_field_with_plan_hint() {
    let error = parse_err("characters:Solara");
    assert!(error.message.contains("尚未接入"), "{error:?}");
    assert!(error.message.contains("M5"), "{error:?}");
}

#[test]
fn rejects_missing_value_after_operator() {
    let error = parse_err("rating>=");
    assert!(error.message.contains("缺少取值"), "{error:?}");
}

#[test]
fn rejects_operator_without_field() {
    let error = parse_err(">=4");
    assert!(error.message.contains("缺少字段名"), "{error:?}");
}

#[test]
fn rejects_dangling_and() {
    let error = parse_err("read:false AND");
    assert!(error.message.contains("AND"), "{error:?}");
}

#[test]
fn rejects_dangling_or() {
    let error = parse_err("read:false OR");
    assert!(error.message.contains("OR"), "{error:?}");
}

#[test]
fn rejects_dangling_not() {
    let error = parse_err("NOT");
    assert!(error.message.contains("NOT"), "{error:?}");
}

#[test]
fn rejects_unbalanced_parens() {
    assert!(parse_err("(read:false").message.contains("未闭合"));
    assert!(parse_err("read:false)").message.contains("多余"));
}

#[test]
fn rejects_empty_parens() {
    let error = parse_err("()");
    assert!(error.message.contains("括号内不能为空"), "{error:?}");
}

#[test]
fn rejects_overlong_query() {
    let error = parse_err(&format!("title:{}", "x".repeat(1_100)));
    assert!(error.message.contains("上限"), "{error:?}");
}

// ---------- SQL 编译（15）----------

#[test]
fn compiles_empty_query_to_match_all() {
    let compiled = compile_query("", 1, NOW).expect("编译");
    assert_eq!(compiled.where_sql, "1 = 1");
    assert!(compiled.params.is_empty());
}

#[test]
fn compiles_text_contains_with_escaped_pattern_and_escape_clause() {
    let (sql, params) = compiled("series:Star");
    assert!(
        sql.contains("ci.series LIKE ?1 ESCAPE '\\' COLLATE NOCASE"),
        "{sql}"
    );
    assert_eq!(params, vec![Value::Text("%Star%".into())]);
}

#[test]
fn compiles_text_equal_to_bound_value() {
    let (sql, params) = compiled("series=Starfall");
    assert!(sql.contains("ci.series = ?1 COLLATE NOCASE"), "{sql}");
    assert_eq!(params, vec![Value::Text("Starfall".into())]);
}

#[test]
fn escapes_like_wildcards_from_user_input() {
    let (_, params) = compiled("filename:100%_done");
    assert_eq!(params, vec![Value::Text("%100\\%\\_done%".into())]);
}

#[test]
fn compiles_number_comparisons() {
    let (sql, params) = compiled("rating>=4.5");
    assert!(sql.contains("ci.rating >= ?1"), "{sql}");
    assert_eq!(params, vec![Value::Real(4.5)]);

    let (sql, params) = compiled("numpages>200");
    assert!(sql.contains("COALESCE(ci.num_pages, 0) > ?1"), "{sql}");
    assert_eq!(params, vec![Value::Integer(200)]);
}

#[test]
fn compiles_number_contains_as_equality() {
    let (sql, _) = compiled("numpages:12");
    assert!(sql.contains("= ?1"), "{sql}");
}

#[test]
fn rejects_non_numeric_value_for_number_field() {
    let error = compile_query("rating>=abc", 1, NOW).expect_err("应报错");
    assert!(error.message.contains("需要数字"), "{error:?}");
}

#[test]
fn compiles_bool_aliases() {
    for (value, expected) in [
        ("true", 1),
        ("yes", 1),
        ("1", 1),
        ("false", 0),
        ("no", 0),
        ("0", 0),
    ] {
        let (sql, params) = compiled(&format!("read:{value}"));
        assert!(sql.contains("ci.read = ?1"), "{sql}");
        assert_eq!(params, vec![Value::Integer(expected)], "{value}");
    }
}

#[test]
fn rejects_bad_bool_value() {
    let error = compile_query("read:maybe", 1, NOW).expect_err("应报错");
    assert!(error.message.contains("true/false"), "{error:?}");
}

#[test]
fn rejects_comparison_operator_on_bool() {
    let error = compile_query("read>1", 1, NOW).expect_err("应报错");
    assert!(error.message.contains("只支持"), "{error:?}");
}

#[test]
fn compiles_days_newer_and_older_semantics() {
    let (sql, params) = compiled("added<7");
    assert_eq!(sql, format!("c.added >= {}", NOW - 7 * DAY));
    assert!(params.is_empty(), "天数语义不需要绑定参数");

    let (sql, _) = compiled("added>30");
    assert_eq!(sql, format!("c.added < {}", NOW - 30 * DAY));
}

#[test]
fn compiles_days_equal_as_single_day_window() {
    let (sql, _) = compiled("lastTimeOpened=7");
    assert_eq!(
        sql,
        format!(
            "(ci.last_time_opened >= {} AND ci.last_time_opened < {})",
            NOW - 8 * DAY,
            NOW - 7 * DAY
        )
    );
}

#[test]
fn rejects_fractional_days() {
    let error = compile_query("added<7.5", 1, NOW).expect_err("应报错");
    assert!(error.message.contains("天数"), "{error:?}");
}

#[test]
fn compiles_system_default_lists() {
    let (sql, params) = compiled("list:unread");
    assert!(sql.contains("has_been_opened = 0"), "{sql}");
    assert!(params.is_empty(), "系统列表不需要绑定参数");

    assert!(
        compiled("list:in_progress")
            .0
            .contains("has_been_opened = 1 AND ci.read = 0")
    );
    assert!(
        compiled("list:continue_reading")
            .0
            .contains("has_been_opened = 1")
    );
    assert!(compiled("list:recent").0.contains("strftime"));
    assert!(compiled("list:favorites").0.contains("comic_default_list"));
}

#[test]
fn compiles_label_and_list_exist_subqueries() {
    let (sql, params) = compiled("label:\"待重读\"");
    assert!(sql.contains("FROM comic_label"), "{sql}");
    assert!(sql.contains("l.name LIKE"), "{sql}");
    assert_eq!(params, vec![Value::Text("%待重读%".into())]);

    let (sql, _) = compiled("list=\"周末读\"");
    assert!(sql.contains("FROM comic_reading_list"), "{sql}");
    assert!(sql.contains("r.name ="), "{sql}");
}

#[test]
fn compiles_list_favorites_to_the_system_default_list() {
    let (sql, params) = compiled("list:favorites");
    assert!(sql.contains("FROM comic_default_list"), "{sql}");
    assert!(sql.contains("cdl.default_list_id = 1"), "{sql}");
    assert!(params.is_empty(), "系统列表不需要绑定参数");
}

#[test]
fn compiles_boolean_composition_with_correct_parentheses() {
    let (sql, params) = compiled("read:false AND (rating>=4 OR series:Star)");
    assert!(sql.contains("AND"), "{sql}");
    assert!(sql.contains(" OR "), "{sql}");
    assert_eq!(params.len(), 3, "三个取值应产生三个绑定");
}

#[test]
fn compiles_not_expression() {
    let (sql, params) = compiled("NOT read:true");
    assert!(sql.starts_with("NOT ("), "{sql}");
    assert_eq!(params, vec![Value::Integer(1)]);
}

#[test]
fn compiles_free_text_across_fields() {
    let (sql, params) = compiled("星落");
    for column in [
        "c.file_name",
        "ci.title",
        "ci.series",
        "ci.writer",
        "ci.publisher",
    ] {
        assert!(sql.contains(column), "缺少 {column}：{sql}");
    }
    assert_eq!(params, vec![Value::Text("%星落%".into())]);
}

/// 裸文本同样覆盖库内相对路径（目录名），并且对可分解字符同时绑定 NFC / NFD 两种形式。
#[test]
fn compiles_free_text_with_path_and_canonical_variants() {
    let (sql, params) = compiled("ギャル");
    assert!(sql.contains("c.path"), "裸文本要覆盖目录名：{sql}");
    assert_eq!(params.len(), 2, "NFC / NFD 各一个参数：{sql}");
    assert_eq!(params[0], Value::Text("%ギャル%".into()));
    assert_eq!(
        params[1],
        Value::Text(format!("%{}%", "キ\u{3099}ャル")),
        "第二个参数是 NFD 形式"
    );
    // 纯 ASCII / 无分解的文本只有一个形式，不额外翻倍
    let (_, params) = compiled("starfall");
    assert_eq!(params, vec![Value::Text("%starfall%".into())]);
}

#[test]
fn compiles_with_custom_start_index_for_parameter_chaining() {
    let compiled = compile_query("series:Star", 4, NOW).expect("编译");
    assert!(compiled.where_sql.contains("?4"), "{}", compiled.where_sql);
    assert_eq!(compiled.params.len(), 1);
}

#[test]
fn compiles_folder_field_against_relative_path() {
    let (sql, params) = compiled("folder:连载");
    assert!(sql.contains("c.path LIKE ?1"), "{sql}");
    assert_eq!(params, vec![Value::Text("%连载%".into())]);
}

#[test]
fn compiles_deep_nesting_without_losing_params() {
    let (sql, params) =
        compiled("((read:false AND NOT (rating<2)) OR (numpages>=100 AND series:A))");
    assert_eq!(params.len(), 4, "{sql}");
    assert!(sql.contains("NOT ("), "{sql}");
}

#[test]
fn field_registry_marks_planned_fields_unsupported() {
    assert!(find_field("rating").map(|f| f.supported).unwrap_or(false));
    assert!(
        !find_field("characters")
            .map(|f| f.supported)
            .unwrap_or(true)
    );
}

#[test]
fn field_lookup_is_case_insensitive_with_summary_alias() {
    assert_eq!(
        find_field("hasBeenOpened").map(|field| field.name),
        Some("hasbeenopened")
    );
    assert_eq!(
        find_field("HASBEENOPENED").map(|field| field.name),
        Some("hasbeenopened")
    );
    assert_eq!(
        find_field("summary").map(|field| field.name),
        Some("synopsis")
    );
    assert!(find_field("不存在").is_none());
}

#[test]
fn field_registry_covers_the_spec_table() {
    for name in [
        "title",
        "series",
        "number",
        "volume",
        "rating",
        "tags",
        "writer",
        "penciller",
        "inker",
        "colorist",
        "letterer",
        "coverartist",
        "editor",
        "storyarc",
        "arcnumber",
        "arccount",
        "characters",
        "teams",
        "locations",
        "maincharacter",
        "synopsis",
        "publisher",
        "imprint",
        "format",
        "agerating",
        "genre",
        "languageiso",
        "date",
        "seriesgroup",
        "alternateseries",
        "alternatenumber",
        "alternatecount",
        "count",
        "read",
        "hasbeenopened",
        "edited",
        "color",
        "numpages",
        "filename",
        "folder",
        "added",
        "lasttimeopened",
        "completed",
        "finished",
        "updated",
        "label",
        "list",
    ] {
        assert!(find_field(name).is_some(), "字段 {name} 应在白名单里");
    }
}

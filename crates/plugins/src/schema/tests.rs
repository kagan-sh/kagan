use serde_json::{Value, json};

use super::{Validator, compile::MAX_DEPTH};

fn compiles(schema: &Value) -> bool {
    Validator::compile(schema).is_ok()
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "test calls pass JSON literals by value"
)]
fn accepts(schema: &Value, instance: Value) -> bool {
    Validator::compile(schema)
        .unwrap()
        .validate(&instance)
        .is_ok()
}

#[test]
fn boolean_schemas_allow_and_deny_everything() {
    let allow = json!(true);
    let deny = json!(false);
    for instance in [
        Value::Null,
        json!(true),
        json!(1),
        json!("x"),
        json!([]),
        json!({}),
    ] {
        assert!(accepts(&allow, instance.clone()));
        assert!(!accepts(&deny, instance));
    }
}

#[test]
fn type_keyword_checks_every_json_type_and_treats_integers_as_numbers() {
    let cases = [
        ("null", json!(null), json!(false)),
        ("boolean", json!(true), json!(0)),
        ("integer", json!(5), json!(5.5)),
        ("number", json!(5.5), json!("5")),
        ("string", json!("x"), json!([])),
        ("array", json!([1]), json!({})),
        ("object", json!({"a": 1}), json!([1])),
    ];
    for (name, good, bad) in cases {
        let schema = json!({ "type": name });
        assert!(accepts(&schema, good), "{name}");
        assert!(!accepts(&schema, bad), "{name}");
    }

    let integer = json!({ "type": "integer" });
    assert!(accepts(&integer, json!(5)));
    assert!(accepts(&integer, json!(5.0)));
    assert!(accepts(&integer, json!(-3)));
    assert!(!accepts(&integer, json!(5.5)));

    let number = json!({ "type": "number" });
    assert!(accepts(&number, json!(5)));
    assert!(accepts(&number, json!(5.0)));
    assert!(accepts(&number, json!(5.5)));

    let nullable = json!({ "type": ["string", "null"] });
    assert!(accepts(&nullable, json!("x")));
    assert!(accepts(&nullable, json!(null)));
    assert!(!accepts(&nullable, json!(1)));
}

#[test]
fn enum_and_const_compare_json_values_numerically() {
    let allowed = json!({ "enum": ["alpha", 1, null, { "k": [1, 2] }] });
    assert!(accepts(&allowed, json!("alpha")));
    assert!(accepts(&allowed, json!(1)));
    assert!(accepts(&allowed, json!(1.0)));
    assert!(accepts(&allowed, json!(null)));
    assert!(accepts(&allowed, json!({ "k": [1.0, 2] })));
    assert!(!accepts(&allowed, json!("beta")));

    let constant = json!({ "const": 1 });
    assert!(accepts(&constant, json!(1)));
    assert!(accepts(&constant, json!(1.0)));
    assert!(!accepts(&constant, json!(2)));

    let object = json!({ "const": { "x": [1, 2] } });
    assert!(accepts(&object, json!({ "x": [1.0, 2] })));
    assert!(!accepts(&object, json!({ "x": [1, 3] })));
}

#[test]
fn string_lengths_count_unicode_scalars() {
    let schema = json!({ "type": "string", "minLength": 2, "maxLength": 3 });
    assert!(!accepts(&schema, json!("")));
    assert!(!accepts(&schema, json!("😀")));
    assert!(accepts(&schema, json!("😀é")));
    assert!(accepts(&schema, json!("😀éa")));
    assert!(!accepts(&schema, json!("😀éab")));
}

#[test]
fn numbers_check_bounds_and_multiples() {
    let range = json!({ "minimum": 1, "maximum": 5 });
    assert!(accepts(&range, json!(1)));
    assert!(accepts(&range, json!(5)));
    assert!(accepts(&range, json!(2.5)));
    assert!(!accepts(&range, json!(0.5)));
    assert!(!accepts(&range, json!(5.5)));
    assert!(accepts(&range, json!("ignored")));

    let exclusive = json!({ "exclusiveMinimum": 1, "exclusiveMaximum": 5 });
    assert!(!accepts(&exclusive, json!(1)));
    assert!(accepts(&exclusive, json!(1.1)));
    assert!(accepts(&exclusive, json!(4.9)));
    assert!(!accepts(&exclusive, json!(5)));

    let tenths = json!({ "multipleOf": 0.1 });
    assert!(accepts(&tenths, json!(0.3)));
    assert!(accepts(&tenths, json!(1)));
    assert!(!accepts(&tenths, json!(0.35)));

    let twos = json!({ "multipleOf": 2 });
    assert!(accepts(&twos, json!(4)));
    assert!(accepts(&twos, json!(-6)));
    assert!(!accepts(&twos, json!(5)));
    assert!(compiles(&json!({ "multipleOf": 0.5 })));
}

#[test]
fn multiple_of_handles_large_values_and_floats_exactly() {
    let twos = json!({ "multipleOf": 2 });
    assert!(!accepts(&twos, json!(1_000_000_001)));
    assert!(accepts(&twos, json!(1_000_000_000)));

    let ones = json!({ "multipleOf": 1 });
    assert!(!accepts(&ones, json!(1_000_000_000.5)));

    let cents = json!({ "multipleOf": 0.01 });
    assert!(!accepts(&cents, json!(5_000_000.005)));

    let tenths = json!({ "multipleOf": 0.1 });
    assert!(accepts(&tenths, json!(0.3)));
}

#[test]
fn arrays_check_items_counts_and_uniqueness() {
    let schema = json!({
        "type": "array",
        "items": { "type": "integer" },
        "minItems": 1,
        "maxItems": 2,
        "uniqueItems": true
    });
    assert!(accepts(&schema, json!([1])));
    assert!(accepts(&schema, json!([1, 2])));
    assert!(!accepts(&schema, json!([])));
    assert!(!accepts(&schema, json!([1, 2, 3])));
    assert!(!accepts(&schema, json!([1, 1])));
    assert!(!accepts(&schema, json!([1, 1.0])));
    assert!(!accepts(&schema, json!([1, "2"])));

    let deny_items = json!({ "items": false });
    assert!(accepts(&deny_items, json!([])));
    assert!(!accepts(&deny_items, json!([1])));
}

#[test]
fn objects_check_required_properties_and_count_limits() {
    let schema = json!({
        "type": "object",
        "required": ["text"],
        "properties": { "text": { "type": "string" }, "count": { "type": "integer" } },
        "minProperties": 1,
        "maxProperties": 2
    });
    assert!(accepts(&schema, json!({ "text": "hi" })));
    assert!(accepts(&schema, json!({ "text": "hi", "count": 2 })));
    assert!(!accepts(&schema, json!({})));
    assert!(!accepts(&schema, json!({ "count": 2 })));
    assert!(!accepts(&schema, json!({ "text": 2 })));
    assert!(!accepts(
        &schema,
        json!({ "text": "hi", "count": 2, "extra": 1 })
    ));
    assert!(!accepts(&schema, json!({ "text": "hi", "count": 1.5 })));
}

#[test]
fn additional_properties_accepts_booleans_and_subschemas() {
    let open = json!({ "type": "object", "properties": { "text": { "type": "string" } } });
    assert!(accepts(&open, json!({ "text": "hi", "extra": 1 })));

    let closed = json!({
        "type": "object",
        "properties": { "text": { "type": "string" } },
        "additionalProperties": false
    });
    assert!(accepts(&closed, json!({ "text": "hi" })));
    assert!(!accepts(&closed, json!({ "text": "hi", "extra": 1 })));
    assert!(!accepts(
        &json!({ "additionalProperties": false }),
        json!({ "extra": 1 })
    ));

    let typed = json!({
        "type": "object",
        "properties": { "text": { "type": "string" } },
        "additionalProperties": { "type": "integer" }
    });
    assert!(accepts(&typed, json!({ "text": "hi", "extra": 1 })));
    assert!(!accepts(&typed, json!({ "text": "hi", "extra": "no" })));
}

#[test]
fn combinators_check_all_any_one_and_not() {
    let all = json!({ "allOf": [{ "type": "number" }, { "minimum": 2 }] });
    assert!(accepts(&all, json!(3)));
    assert!(!accepts(&all, json!(1)));
    assert!(!accepts(&all, json!("3")));

    let any = json!({ "anyOf": [{ "type": "string" }, { "type": "integer" }] });
    assert!(accepts(&any, json!("x")));
    assert!(accepts(&any, json!(1)));
    assert!(!accepts(&any, json!(1.5)));
    assert!(!accepts(&any, json!(true)));

    let one = json!({ "oneOf": [{ "type": "number" }, { "type": "integer" }] });
    assert!(accepts(&one, json!(1.5)));
    assert!(!accepts(&one, json!(1)));
    assert!(!accepts(&one, json!("x")));

    let not = json!({ "not": { "type": "string" } });
    assert!(accepts(&not, json!(1)));
    assert!(!accepts(&not, json!("x")));
}

#[test]
fn invalid_schemas_fail_to_compile() {
    let invalid = [
        json!("object"),
        json!([]),
        json!(1),
        json!(null),
        json!({ "type": "nonsense" }),
        json!({ "type": 1 }),
        json!({ "type": [] }),
        json!({ "type": ["string", 1] }),
        json!({ "type": ["string", "nonsense"] }),
        json!({ "enum": "x" }),
        json!({ "required": "text" }),
        json!({ "required": ["text", 1] }),
        json!({ "properties": [] }),
        json!({ "properties": { "a": "string" } }),
        json!({ "items": "string" }),
        json!({ "additionalProperties": "string" }),
        json!({ "uniqueItems": "yes" }),
        json!({ "minLength": -1 }),
        json!({ "minLength": 1.5 }),
        json!({ "maxLength": "3" }),
        json!({ "minItems": -1 }),
        json!({ "maxItems": 1.5 }),
        json!({ "minProperties": -1 }),
        json!({ "maxProperties": "1" }),
        json!({ "minimum": "1" }),
        json!({ "maximum": null }),
        json!({ "exclusiveMinimum": true }),
        json!({ "exclusiveMaximum": [1] }),
        json!({ "multipleOf": 0 }),
        json!({ "multipleOf": -1 }),
        json!({ "multipleOf": "2" }),
        json!({ "allOf": "x" }),
        json!({ "allOf": [] }),
        json!({ "anyOf": {} }),
        json!({ "anyOf": [] }),
        json!({ "oneOf": "x" }),
        json!({ "oneOf": [] }),
        json!({ "not": "x" }),
    ];
    for schema in invalid {
        assert!(!compiles(&schema), "should not compile: {schema}");
        assert!(Validator::compile(&schema).is_err(), "{schema}");
    }
}

#[test]
fn unsupported_validation_keywords_fail_to_compile() {
    for keyword in [
        "pattern",
        "patternProperties",
        "$ref",
        "$dynamicRef",
        "if",
        "then",
        "else",
        "prefixItems",
        "contains",
        "propertyNames",
        "dependentRequired",
        "dependentSchemas",
    ] {
        let mut fields = serde_json::Map::new();
        fields.insert(keyword.to_owned(), Value::Bool(true));
        let error = Validator::compile(&Value::Object(fields)).unwrap_err();
        assert!(error.contains("unsupported"), "{keyword}: {error}");
        assert!(error.contains(keyword), "{keyword}: {error}");
    }

    let annotations = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Title",
        "description": "Description",
        "default": 1,
        "examples": [1]
    });
    assert!(compiles(&annotations));
}

#[test]
fn deeply_nested_schemas_are_refused_at_compile_time() {
    let nested = |depth: usize| {
        let mut schema = json!({ "type": "object" });
        for _ in 0..depth {
            schema = json!({ "type": "object", "properties": { "next": schema } });
        }
        schema
    };
    assert!(compiles(&nested(MAX_DEPTH)));
    assert!(!compiles(&nested(MAX_DEPTH + 1)));

    let mut array_items = json!({ "type": "integer" });
    for _ in 0..=MAX_DEPTH {
        array_items = json!({ "type": "array", "items": array_items });
    }
    assert!(!compiles(&array_items));
}

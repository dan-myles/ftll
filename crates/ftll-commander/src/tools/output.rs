//! Structured results (`output_schema`): a thread is asked to end its answer with one JSON value
//! matching a JSON Schema, and `wait` finds that value in its last message and checks it.
//!
//! The check covers the parts of JSON Schema a result's shape needs: `type` (one or a list),
//! `enum`, `const`, `properties`, `required`, `additionalProperties`, `items`, `minItems`,
//! `maxItems`, `minLength`, `maxLength`, `minimum`, `maximum` and `anyOf`. Other keywords are
//! accepted and not checked.

use serde_json::Value;

/// What the thread is told, after its message, when a result must match `schema`.
pub fn instruction(schema: &Value) -> String {
    let schema = serde_json::to_string_pretty(schema).unwrap_or_else(|_| schema.to_string());
    format!(
        "\n\n[FTLL: when you are done, end your reply with one JSON value that matches this JSON Schema, in a \
         ```json block.]\n```json\n{schema}\n```"
    )
}

/// The JSON value at the end of `text`: the last ```json block, else the last fenced block, else
/// the whole text, else the last JSON object or array in it.
pub fn extract(text: &str) -> Option<Value> {
    let fenced: Vec<&str> = text.split("```").collect();
    // Odd pieces are inside fences.
    let mut blocks: Vec<&str> = fenced
        .iter()
        .enumerate()
        .filter(|(i, _)| i % 2 == 1)
        .map(|(_, block)| *block)
        .collect();
    blocks.reverse();
    for block in &blocks {
        let body = block.strip_prefix("json").unwrap_or(block);
        if let Ok(value) = serde_json::from_str::<Value>(body.trim()) {
            return Some(value);
        }
    }
    if let Ok(value) = serde_json::from_str::<Value>(text.trim()) {
        return Some(value);
    }
    // The last top-level object or array in the text.
    let mut found = None;
    let mut at = 0;
    while let Some(offset) = text[at..].find(['{', '[']) {
        let start = at + offset;
        let mut values = serde_json::Deserializer::from_str(&text[start..]).into_iter::<Value>();
        match values.next() {
            Some(Ok(value)) if value.is_object() || value.is_array() => {
                at = start + values.byte_offset();
                found = Some(value);
            }
            _ => at = start + 1,
        }
    }
    if found.is_some() {
        return found;
    }
    None
}

/// Where `value` breaks `schema`, as `path: problem` lines; empty when it matches.
pub fn check(schema: &Value, value: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    walk(schema, value, "$", &mut problems);
    problems
}

fn type_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_i64() || n.is_u64() => "integer",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn is(value: &Value, ty: &str) -> bool {
    let actual = type_of(value);
    actual == ty || (ty == "number" && actual == "integer")
}

fn walk(schema: &Value, value: &Value, path: &str, problems: &mut Vec<String>) {
    let Value::Object(schema) = schema else {
        // `true` matches anything; `false` nothing.
        if schema == &Value::Bool(false) {
            problems.push(format!("{path}: nothing is allowed here"));
        }
        return;
    };
    if let Some(ty) = schema.get("type") {
        let allowed: Vec<&str> = match ty {
            Value::String(ty) => vec![ty.as_str()],
            Value::Array(types) => types.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        if !allowed.is_empty() && !allowed.iter().any(|ty| is(value, ty)) {
            problems.push(format!(
                "{path}: is {}, not {}",
                type_of(value),
                allowed.join(" or ")
            ));
            return;
        }
    }
    if let Some(Value::Array(options)) = schema.get("enum")
        && !options.contains(value)
    {
        problems.push(format!(
            "{path}: {value} is not one of {}",
            Value::Array(options.clone())
        ));
    }
    if let Some(expected) = schema.get("const")
        && expected != value
    {
        problems.push(format!("{path}: is {value}, not {expected}"));
    }
    if let Some(Value::Array(any)) = schema.get("anyOf")
        && !any.iter().any(|option| check(option, value).is_empty())
    {
        problems.push(format!("{path}: matches none of anyOf"));
    }
    match value {
        Value::Object(object) => {
            if let Some(Value::Array(required)) = schema.get("required") {
                for key in required.iter().filter_map(Value::as_str) {
                    if !object.contains_key(key) {
                        problems.push(format!("{path}: `{key}` is missing"));
                    }
                }
            }
            let properties = schema.get("properties").and_then(Value::as_object);
            for (key, inner) in object {
                let at = format!("{path}.{key}");
                match properties.and_then(|p| p.get(key)) {
                    Some(property) => walk(property, inner, &at, problems),
                    None => match schema.get("additionalProperties") {
                        Some(Value::Bool(false)) => problems.push(format!("{at}: is not allowed")),
                        Some(extra @ Value::Object(_)) => walk(extra, inner, &at, problems),
                        _ => {}
                    },
                }
            }
        }
        Value::Array(items) => {
            let count = items.len() as u64;
            if let Some(min) = schema.get("minItems").and_then(Value::as_u64)
                && count < min
            {
                problems.push(format!("{path}: has {count} items, fewer than {min}"));
            }
            if let Some(max) = schema.get("maxItems").and_then(Value::as_u64)
                && count > max
            {
                problems.push(format!("{path}: has {count} items, more than {max}"));
            }
            if let Some(item) = schema.get("items") {
                for (i, inner) in items.iter().enumerate() {
                    walk(item, inner, &format!("{path}[{i}]"), problems);
                }
            }
        }
        Value::String(text) => {
            let length = text.chars().count() as u64;
            if let Some(min) = schema.get("minLength").and_then(Value::as_u64)
                && length < min
            {
                problems.push(format!("{path}: is shorter than {min}"));
            }
            if let Some(max) = schema.get("maxLength").and_then(Value::as_u64)
                && length > max
            {
                problems.push(format!("{path}: is longer than {max}"));
            }
        }
        Value::Number(number) => {
            let n = number.as_f64().unwrap_or_default();
            if let Some(min) = schema.get("minimum").and_then(Value::as_f64)
                && n < min
            {
                problems.push(format!("{path}: {n} is below {min}"));
            }
            if let Some(max) = schema.get("maximum").and_then(Value::as_f64)
                && n > max
            {
                problems.push(format!("{path}: {n} is above {max}"));
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_last_json_block_is_the_result_and_is_checked() {
        let schema = json!({
            "type": "object",
            "properties": {
                "verdict": { "enum": ["pass", "fail"] },
                "count": { "type": "integer", "minimum": 0 },
                "notes": { "type": "array", "items": { "type": "string" } }
            },
            "required": ["verdict", "count"],
            "additionalProperties": false
        });
        let text = "Here is an example: ```json\n{\"verdict\":\"maybe\"}\n```\nDone.\n```json\n{\"verdict\":\"pass\",\"count\":3,\"notes\":[\"ok\"]}\n```";
        let value = extract(text).unwrap();
        assert_eq!(value["count"], 3);
        assert!(check(&schema, &value).is_empty());
        let bad = json!({ "verdict": "maybe", "count": -1, "notes": [1], "extra": true });
        let problems = check(&schema, &bad);
        assert_eq!(problems.len(), 4, "{problems:?}");
        assert!(check(&schema, &json!({ "verdict": "pass" }))[0].contains("`count` is missing"));
        // Bare JSON, and JSON after words, are found too.
        assert_eq!(extract("{\"a\":1}").unwrap(), json!({ "a": 1 }));
        assert_eq!(
            extract("The answer: {\"a\": [1, 2]} as asked.").unwrap(),
            json!({ "a": [1, 2] })
        );
        assert_eq!(extract("no json here"), None);
    }
}

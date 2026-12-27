use super::{discovery::scalar, entities::num};
use serde_json::{Value, json};

enum Step<'a> {
    Key(&'a str),
    Index(usize),
    Scale(f64),
    Round(i32),
    Int,
    Float,
    Default(Value),
    Lower,
    Upper,
    Defined,
}
pub struct Template<'a> {
    json: bool,
    steps: Vec<Step<'a>>,
    condition: Option<(&'a str, Value, Value, Value)>,
}

/// How a filter for text sees it.
fn word(v: &Value) -> Option<String> {
    (v.is_string() || v.is_number() || v.is_boolean()).then(|| scalar(v))
}
fn quoted(s: &str) -> Option<&str> {
    for q in ['\'', '"'] {
        if let Some(s) = s.strip_prefix(q).and_then(|s| s.strip_suffix(q)) {
            return (!s.contains(q)).then_some(s);
        }
    }
    None
}

fn literal(s: &str) -> Option<Value> {
    let s = s.trim();
    if let Some(s) = quoted(s) {
        return Some(json!(s));
    }
    match s {
        "True" | "true" => Some(json!(true)),
        "False" | "false" => Some(json!(false)),
        "None" | "null" => Some(Value::Null),
        _ => serde_json::from_str::<Value>(s).ok().filter(Value::is_number),
    }
}

fn filter<'a>(arg: &str) -> Option<Step<'a>> {
    Some(match arg {
        "int" | "int()" => Step::Int,
        "float" | "float()" => Step::Float,
        "lower" => Step::Lower,
        "upper" => Step::Upper,
        "is_defined" => Step::Defined,
        "round" | "round()" => Step::Round(0),
        _ if arg.starts_with("round(") => Step::Round(arg[6..].strip_suffix(')')?.trim().parse::<i32>().ok().filter(|n| (-15..=15).contains(n))?),
        _ => Step::Default(literal(arg.strip_prefix("default(")?.strip_suffix(')')?)?),
    })
}
/// What stands behind the operator that `s` begins with, up to the next one.
fn after<'a>(s: &mut &'a str) -> &'a str {
    // Those between quotation marks belong to a word: default('N/A').
    let mut within = None;
    let operator = |c: char| match within {
        Some(q) => {
            within = Some(q).filter(|q| *q != c);
            false
        }
        None => {
            within = Some(c).filter(|c| ['\'', '"'].contains(c));
            ['|', '*', '/'].contains(&c)
        }
    };
    let end = s[1..].find(operator).map_or(s.len(), |i| i + 1);
    let arg = s[1..end].trim();
    *s = &s[end..];
    arg
}
fn rounded(v: f64, n: i32) -> f64 {
    let f = 10f64.powi(n);
    (v * f).round_ties_even() / f
}

impl<'a> Template<'a> {
    pub fn parse(source: &'a str) -> Option<Self> {
        if source.len() > 2048 {
            return None;
        }
        let mut s = source.trim().strip_prefix("{{")?.strip_suffix("}}")?.trim();
        let mut condition = None;
        if let Some((yes, rest)) = s.split_once(" if ") {
            let (test, no) = rest.split_once(" else ")?;
            let (mut op, mut expected) = ("", Value::Null);
            s = test.trim();
            for cmp in ["==", "!=", ">=", "<=", ">", "<"] {
                if let Some((lhs, rhs)) = test.split_once(cmp) {
                    s = lhs.trim();
                    op = cmp;
                    expected = literal(rhs)?;
                    break;
                }
            }
            condition = Some((op, expected, literal(yes)?, literal(no)?));
        }
        let json = s.starts_with("value_json");
        s = s.strip_prefix(if json { "value_json" } else { "value" })?.trim();
        let mut steps = vec![];
        while !s.is_empty() {
            if steps.len() >= 32 {
                return None;
            }
            let step = match s.as_bytes()[0] {
                b'.' if json => {
                    let end = s[1..].find(|c: char| !c.is_alphanumeric() && c != '_').map_or(s.len(), |i| i + 1);
                    if end == 1 {
                        return None;
                    }
                    let k = &s[1..end];
                    s = &s[end..];
                    Step::Key(k)
                }
                b'[' if json => {
                    let (key, rest) = s[1..].split_once(']')?;
                    s = rest;
                    if let Some(k) = quoted(key.trim()) { Step::Key(k) } else { Step::Index(key.trim().parse().ok()?) }
                }
                operator @ (b'|' | b'*' | b'/') => {
                    let arg = after(&mut s);
                    if operator == b'|' {
                        filter(arg)?
                    } else {
                        let mut n = arg.parse::<f64>().ok()?;
                        // A filter belongs to what stands right before it: "x / 1000 | round" rounds the 1000.
                        while s.starts_with('|') {
                            n = match filter(after(&mut s))? {
                                Step::Int => n.trunc(),
                                Step::Round(to) => rounded(n, to),
                                Step::Float | Step::Default(_) | Step::Defined => n,
                                _ => return None,
                            };
                        }
                        let scale = if operator == b'*' { n } else { 1. / n };
                        if !scale.is_finite() {
                            return None;
                        }
                        Step::Scale(scale)
                    }
                }
                _ => return None,
            };
            steps.push(step);
            s = s.trim_start();
        }
        Some(Self { json, steps, condition })
    }
    /// The field of the message that it passes on, and whether as another number.
    pub fn field(&self) -> Option<(&'a str, bool)> {
        let (Step::Key(key), rest) = self.steps.split_first()? else { return None };
        // A reading may come together with its unit.
        let rest = if let [Step::Key("value"), rest @ ..] = rest { rest } else { rest };
        let deeper = rest.iter().any(|s| matches!(s, Step::Key(_) | Step::Index(_)));
        (self.condition.is_none() && !deeper).then(|| (*key, rest.iter().any(|s| matches!(s, Step::Scale(_)))))
    }
    /// Whether it goes through this field.
    pub fn reads(&self, key: &str) -> bool {
        self.steps.iter().any(|s| matches!(s, Step::Key(k) if *k == key))
    }
    /// `None` if the message does not say it, and `Null` if it says that there is nothing.
    pub fn eval(&self, raw: &str, parsed: &Value) -> Option<Value> {
        let mut steps = &self.steps[..];
        let mut selected = Some(parsed);
        while let Some((step, rest)) = steps.split_first() {
            selected = match step {
                Step::Key(k) => selected.and_then(|v| v.get(*k)),
                Step::Index(i) => selected.and_then(|v| v.get(*i)),
                _ => break,
            };
            steps = rest;
        }
        // A field that is there and holds nothing says so.
        let empty = self.json && selected.is_some_and(Value::is_null);
        let mut v = if self.json { selected.cloned().unwrap_or_default() } else { json!(raw) };
        for step in steps {
            v = match step {
                Step::Key(k) => v.get_mut(*k).map(Value::take).unwrap_or_default(),
                Step::Index(i) => v.get_mut(*i).map(Value::take).unwrap_or_default(),
                // It only stands in for what is missing.
                Step::Default(x) if v.is_null() && !empty => x.clone(),
                Step::Default(_) => v,
                // Nothing is still nothing after any arithmetic.
                _ if v.is_null() && empty => v,
                Step::Defined if !v.is_null() => v,
                Step::Defined => return None,
                Step::Lower => json!(word(&v)?.to_lowercase()),
                Step::Upper => json!(word(&v)?.to_uppercase()),
                Step::Float => json!(num(&v)?),
                Step::Int => json!(num(&v)?.trunc() as i64),
                Step::Scale(f) => json!(num(&v)? * f),
                Step::Round(n) => json!(rounded(num(&v)?, *n)),
            };
        }
        if v.is_null() && !empty {
            return None;
        }
        if let Some((op, test, yes, no)) = &self.condition {
            let eq = v == *test || v.is_number() && test.is_number() && num(&v) == num(test);
            let pass = match *op {
                "==" => eq,
                "!=" => !eq,
                ">" => num(&v)? > num(test)?,
                "<" => num(&v)? < num(test)?,
                ">=" => num(&v)? >= num(test)?,
                "<=" => num(&v)? <= num(test)?,
                _ => match &v {
                    Value::Bool(b) => *b,
                    Value::String(s) => !s.is_empty(),
                    Value::Number(n) => n.as_f64()? != 0.,
                    Value::Array(a) => !a.is_empty(),
                    Value::Object(o) => !o.is_empty(),
                    _ => false,
                },
            };
            return Some(if pass { yes } else { no }.clone());
        }
        Some(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subset() {
        let run = |s| Template::parse(s)?.eval("On", &json!({"a":[{"b":12.345}],"contact":false}));
        // As in Jinja, a filter behind an operator is about the number there and not about the result.
        assert_eq!(run("{{ value_json['a'][0].b | float * 2 | round(1) }}"), Some(json!(24.69)));
        assert_eq!(run("{{ value_json['a'][0].b | round(1) * 2.4 | int | float }}"), Some(json!(24.6)));
        assert_eq!(run("{{ value_json.missing | default(5) / 2 | int }}"), Some(json!(2.5)));
        assert_eq!(run("{{ value_json.missing | default('N/A') | lower }}"), Some(json!("n/a")));
        assert!(Template::parse("{{ value / 2 | lower }}").is_none() && Template::parse("{{ value * 0.4 | int / 0.4 | int }}").is_none());
        assert_eq!(run("{{ 'ON' if value_json.contact == false else 'OFF' }}"), Some(json!("ON")));
        assert_eq!(run("{{ value | lower | upper }}"), Some(json!("ON")));
        let told = |raw: &str| Template::parse("{{ value_json.a | lower }}").unwrap().eval(raw, &serde_json::from_str(raw).unwrap());
        assert_eq!((told(r#"{"a":true}"#), told(r#"{"a":5}"#), told(r#"{"a":{}}"#)), (Some(json!("true")), Some(json!("5")), None));
        assert_eq!(run("{{ value_json.missing | is_defined }}"), None);
        let says = |s: &str, v: &str| Template::parse(s).unwrap().eval(v, &serde_json::from_str(v).unwrap_or_default());
        for (test, low, high) in
            [(">", false, true), (">=", false, true), ("<", true, false), ("<=", true, false), ("!=", true, true), ("==", false, false)]
        {
            let t = format!("{{{{ true if value_json.w {test} 5 else false }}}}");
            assert_eq!([4, 6].map(|w| says(&t, &json!({ "w": w }).to_string())), [Some(json!(low)), Some(json!(high))], "{test}");
        }
        let healthy = "{{ 'online' if value_json.error == None else 'offline' }}";
        assert_eq!([r#"{"error":null}"#, r#"{"error":"E1"}"#, "{}"].map(|v| says(healthy, v)), [Some(json!("online")), Some(json!("offline")), None]);
        assert_eq!(says("{{ value_json.x }}", r#"{"x":null}"#), Some(Value::Null));
        for t in ["{{ value_json.x | is_defined }}", "{{ value_json.x | float | round(1) }}", "{{ value_json.x / 10 }}"] {
            assert_eq!((says(t, r#"{"x":null}"#), says(t, "{}")), (Some(Value::Null), None), "{t}");
        }
        let there = "{{ 'yes' if value_json.x else 'no' }}";
        for (x, word) in [(json!(true), "yes"), (json!(""), "no"), (json!(0), "no"), (json!([1]), "yes"), (json!({}), "no")] {
            assert_eq!(says(there, &json!({ "x": x }).to_string()), Some(json!(word)), "{x}");
        }
        assert_eq!(says("{{ value_json.x | default(None) }}", "{}"), None);
        assert_eq!([r#"{"x":null}"#, "{}"].map(|v| says("{{ value_json.x | default(0) }}", v)), [Some(Value::Null), Some(json!(0))]);
        assert_eq!(says("{{ value_json.x | round }}", r#"{"x":2.6}"#), Some(json!(3.0)));
        assert_eq!(says("{{ value_json.x | default(false) }}", r#"{"x":"a"}"#), Some(json!("a")));
        assert!(Template::parse(&format!("{{{{ value_json{} }}}}", ".a".repeat(40))).is_none() && Template::parse(&"x".repeat(3000)).is_none());
        for bad in ["{{ value_json. }}", "{{ value_json | foo }}", "{{ value_json.a[0] + 1 }}", "{{ value / 0 }}", "{{ value_json.ä[é] }}"] {
            assert!(Template::parse(bad).is_none())
        }
    }
}

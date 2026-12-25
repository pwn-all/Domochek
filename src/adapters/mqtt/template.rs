use super::entities::num;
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
                    s = s[1..].trim_start();
                    let end = s.find(['|', '*', '/']).unwrap_or(s.len());
                    let arg = s[..end].trim();
                    s = &s[end..];
                    if operator == b'|' {
                        match arg {
                            "int" | "int()" => Step::Int,
                            "float" | "float()" => Step::Float,
                            "lower" => Step::Lower,
                            "upper" => Step::Upper,
                            "is_defined" => Step::Defined,
                            "round" | "round()" => Step::Round(0),
                            _ if arg.starts_with("round(") => {
                                Step::Round(arg[6..].strip_suffix(')')?.trim().parse::<i32>().ok().filter(|n| (-15..=15).contains(n))?)
                            }
                            _ => Step::Default(literal(arg.strip_prefix("default(")?.strip_suffix(')')?)?),
                        }
                    } else {
                        let n = arg.parse::<f64>().ok()?;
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
    pub fn eval(&self, raw: &str, parsed: &Value) -> Option<Value> {
        let mut steps = &self.steps[..];
        let mut selected = parsed;
        while let Some((step, rest)) = steps.split_first() {
            selected = match step {
                Step::Key(k) => &selected[*k],
                Step::Index(i) => &selected[*i],
                _ => break,
            };
            steps = rest;
        }
        let mut v = if self.json { selected.clone() } else { json!(raw) };
        for step in steps {
            v = match step {
                Step::Key(k) => v.get_mut(*k).map(Value::take).unwrap_or_default(),
                Step::Index(i) => v.get_mut(*i).map(Value::take).unwrap_or_default(),
                Step::Default(x) if v.is_null() => x.clone(),
                Step::Default(_) => v,
                Step::Defined if !v.is_null() => v,
                Step::Defined => return None,
                Step::Lower => json!(v.as_str()?.to_lowercase()),
                Step::Upper => json!(v.as_str()?.to_uppercase()),
                Step::Float => json!(num(&v)?),
                Step::Int => json!(num(&v)?.trunc() as i64),
                Step::Scale(f) => json!(num(&v)? * f),
                Step::Round(n) => {
                    let f = 10f64.powi(*n);
                    json!((num(&v)? * f).round_ties_even() / f)
                }
            };
        }
        if v.is_null() {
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
        assert_eq!(run("{{ value_json['a'][0].b | float * 2 | round(1) }}"), Some(json!(24.7)));
        assert_eq!(run("{{ value_json.missing | default(6) / 2 | int }}"), Some(json!(3)));
        assert_eq!(run("{{ 'ON' if value_json.contact == false else 'OFF' }}"), Some(json!("ON")));
        assert_eq!(run("{{ value | lower | upper }}"), Some(json!("ON")));
        assert_eq!(run("{{ value_json.missing | is_defined }}"), None);
        for bad in ["{{ value_json | foo }}", "{{ value_json.a[0] + 1 }}", "{{ value / 0 }}", "{{ value_json.ä[é] }}"] {
            assert!(Template::parse(bad).is_none())
        }
    }
}

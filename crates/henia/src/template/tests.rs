use std::collections::BTreeSet;

use serde_json::Value;

use super::{Binding, Rendered, Scope, Site, Template, TemplateName, parse, render};
use crate::name::{NonEmpty, VarName};

fn var(text: &str) -> VarName {
    text.parse().unwrap_or_else(|error| panic!("{error}"))
}

fn template(source: &str) -> Template {
    parse(TemplateName("test".to_owned()), source.to_owned())
        .unwrap_or_else(|problem| panic!("{problem}"))
}

fn scope(bindings: Vec<(&str, Binding)>) -> Scope {
    Scope {
        bindings: bindings
            .into_iter()
            .map(|(name, binding)| (var(name), binding))
            .collect(),
    }
}

fn text(value: &str) -> Binding {
    Binding::Value(Value::String(value.to_owned()))
}

#[test]
fn execute_template_prints_absent_value_blank() {
    let template = template(
        "[{{ context_commands }}]{% for command in context_commands %}x{% endfor %} {{ name }}",
    );

    let known = scope(vec![
        ("name", text("pr")),
        ("context_commands", Binding::Absent),
    ]);
    assert_eq!(
        render(&template, &known, Site::Body),
        Rendered::Text("[] pr".to_owned())
    );

    let unknown = scope(vec![("context_commands", Binding::Absent)]);
    assert_eq!(
        render(&template, &unknown, Site::Body),
        Rendered::Undefined {
            site: Site::Body,
            names: NonEmpty::new(vec![var("name")]).unwrap_or_else(|| panic!("one name")),
        }
    );
}

#[test]
fn execute_template() {
    let template = template(
        "---
name: code-test
model: {{ model_strong }}
---

# Code Test

Use {{ model_strong }} for complex tasks.
Use {{ model_weak }} for simple tasks.
",
    );
    let models = scope(vec![
        ("model_strong", text("opus")),
        ("model_weak", text("haiku")),
    ]);

    assert_eq!(
        render(&template, &models, Site::Body),
        Rendered::Text(
            "---
name: code-test
model: opus
---

# Code Test

Use opus for complex tasks.
Use haiku for simple tasks.
"
            .to_owned()
        )
    );
}

#[test]
fn execute_template_conditional() {
    let template = template(
        "{% if feature_enabled %}Feature is ON{% else %}Feature is {{ off_label }}{% endif %}",
    );

    assert_eq!(
        template.undeclared,
        BTreeSet::from([var("feature_enabled"), var("off_label")])
    );

    let on = scope(vec![
        ("feature_enabled", text("true")),
        ("off_label", text("OFF")),
    ]);
    assert_eq!(
        render(&template, &on, Site::Body),
        Rendered::Text("Feature is ON".to_owned())
    );

    let off = scope(vec![
        ("feature_enabled", Binding::Value(Value::Bool(false))),
        ("off_label", text("OFF")),
    ]);
    assert_eq!(
        render(&template, &off, Site::Body),
        Rendered::Text("Feature is OFF".to_owned())
    );
}

#[test]
fn undefined_names_only_the_failing_name() {
    let template = template("{% if false %}{{ z }}{% endif %}{{ y }}");

    assert_eq!(
        render(&template, &Scope::default(), Site::Body),
        Rendered::Undefined {
            site: Site::Body,
            names: NonEmpty::new(vec![var("y")]).unwrap_or_else(|| panic!("one name")),
        }
    );
}

use super::sources::{local_const_initializer, unwrap_expression};
use crate::parser::class::property_name;
use crate::parser::router::router_alias_value;
use crate::ParsedFile;
use anyhow::{Context, Result};
use std::borrow::Cow;
use std::collections::HashSet;
use swc_ecma_ast::{Expr, ObjectLit, Prop, PropOrSpread};

pub(super) fn group_entry(property: &PropOrSpread) -> Option<(String, Cow<'_, Expr>)> {
    let PropOrSpread::Prop(property) = property else {
        return None;
    };
    match &**property {
        Prop::KeyValue(property) => Some((
            property_name(&property.key)?,
            Cow::Borrowed(&property.value),
        )),
        Prop::Shorthand(identifier) => Some((
            identifier.sym.to_string(),
            Cow::Owned(Expr::Ident(identifier.clone())),
        )),
        _ => None,
    }
}

pub(super) fn expanded_procedures(map: &ObjectLit) -> Option<Cow<'_, Expr>> {
    let value = named_entry(map, "procedures")?;
    let expression = unwrap_expression(&value);
    (expression.is_ident() || expression.is_member()).then_some(value)
}

pub(super) fn named_entry<'a>(map: &'a ObjectLit, name: &str) -> Option<Cow<'a, Expr>> {
    map.props
        .iter()
        .rev()
        .filter_map(group_entry)
        .find_map(|(key, value)| (key == name).then_some(value))
}

pub(super) fn router_options<'a>(
    decorator: &'a Expr,
    file: &'a ParsedFile,
    name: &str,
) -> Result<Option<&'a ObjectLit>> {
    let Some(argument) = decorator.as_call().and_then(|call| call.args.first()) else {
        return Ok(None);
    };
    if is_undefined(&argument.expr) {
        return Ok(None);
    }
    let options = static_object(file, &argument.expr)
        .filter(|map| {
            argument.spread.is_none()
                && map
                    .props
                    .iter()
                    .all(|property| group_entry(property).is_some())
        })
        .with_context(|| {
            format!(
                "Expected static @Router options for '{}' in '{}'",
                name,
                file.file_path.display()
            )
        })?;
    Ok(Some(options))
}

pub(super) fn static_object<'a>(
    file: &'a ParsedFile,
    expression: &'a Expr,
) -> Option<&'a ObjectLit> {
    static_expression(file, expression)?.as_object()
}

pub(super) fn static_alias(file: &ParsedFile, options: &ObjectLit) -> Option<String> {
    let alias = named_entry(options, "alias")?;
    router_alias_value(static_expression(file, &alias)?)
}

pub(super) fn static_expression<'a>(
    file: &'a ParsedFile,
    mut expression: &'a Expr,
) -> Option<&'a Expr> {
    let mut visited = HashSet::new();
    loop {
        expression = unwrap_expression(expression);
        let Some(identifier) = expression.as_ident() else {
            return Some(expression);
        };
        let name = identifier.sym.as_ref();
        expression = visited
            .insert(name)
            .then(|| local_const_initializer(file, name))
            .flatten()?;
    }
}

pub(super) fn is_undefined(expression: &Expr) -> bool {
    unwrap_expression(expression)
        .as_ident()
        .is_some_and(|identifier| identifier.sym == "undefined")
}

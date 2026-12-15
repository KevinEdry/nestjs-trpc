//! Parses the `nested` option of `@Router`.
//!
//! Only inline object literals of `key: Class` and `key: { ... }` entries are
//! supported. Anything else fails with the span of the unsupported expression,
//! so generation never succeeds with a partial `AppRouter`.

use std::path::Path;

use swc_common::{Span, Spanned};
use swc_ecma_ast::{Expr, ObjectLit, Prop, PropOrSpread};

use super::router::{extract_property_box, property_key_name};
use crate::{ClassReference, NestedRoute};

pub(super) type NestedResult<T> = Result<T, Span>;

fn find_property<'a>(object: &'a ObjectLit, name: &str) -> Option<&'a Expr> {
    object
        .props
        .iter()
        .filter_map(extract_property_box)
        .find_map(|property| {
            let Prop::KeyValue(key_value) = property else {
                return None;
            };
            (property_key_name(&key_value.key).as_deref() == Some(name))
                .then_some(&*key_value.value)
        })
}

/// Parses `name: { ... }` of `object`; a missing property is an empty map.
pub(super) fn parse_nested_property_of(
    object: &ObjectLit,
    name: &str,
    file_path: &Path,
) -> NestedResult<Vec<NestedRoute>> {
    match find_property(object, name) {
        None => Ok(Vec::new()),
        Some(Expr::Object(nested)) => parse_nested_map(nested, file_path),
        Some(other) => Err(other.span()),
    }
}

fn parse_nested_map(object: &ObjectLit, file_path: &Path) -> NestedResult<Vec<NestedRoute>> {
    object
        .props
        .iter()
        .map(|property_or_spread| match property_or_spread {
            PropOrSpread::Prop(property) => parse_nested_entry(property, file_path),
            PropOrSpread::Spread(spread) => Err(spread.span()),
        })
        .collect()
}

fn parse_nested_entry(property: &Prop, file_path: &Path) -> NestedResult<NestedRoute> {
    match property {
        Prop::Shorthand(identifier) => Ok(NestedRoute {
            key: identifier.sym.to_string(),
            procedures: Some(class_reference(&identifier.sym, file_path)),
            children: Vec::new(),
        }),
        Prop::KeyValue(key_value) => {
            let key = property_key_name(&key_value.key).ok_or_else(|| key_value.key.span())?;
            parse_nested_value(key, &key_value.value, file_path)
        }
        other => Err(other.span()),
    }
}

fn parse_nested_value(key: String, value: &Expr, file_path: &Path) -> NestedResult<NestedRoute> {
    match value {
        Expr::Ident(identifier) => Ok(NestedRoute {
            key,
            procedures: Some(class_reference(&identifier.sym, file_path)),
            children: Vec::new(),
        }),
        Expr::Object(object) => parse_nested_level(key, object, file_path),
        other => Err(other.span()),
    }
}

fn parse_nested_level(
    key: String,
    object: &ObjectLit,
    file_path: &Path,
) -> NestedResult<NestedRoute> {
    let Some(procedures) = find_property(object, "procedures") else {
        return Ok(NestedRoute {
            key,
            procedures: None,
            children: parse_nested_map(object, file_path)?,
        });
    };
    let Expr::Ident(procedures) = procedures else {
        return Err(procedures.span());
    };

    Ok(NestedRoute {
        key,
        procedures: Some(class_reference(&procedures.sym, file_path)),
        children: parse_nested_property_of(object, "nested", file_path)?,
    })
}

fn class_reference(class_name: &str, file_path: &Path) -> ClassReference {
    ClassReference {
        class_name: class_name.to_string(),
        file_path: file_path.to_path_buf(),
    }
}

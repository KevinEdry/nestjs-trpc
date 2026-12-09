use std::collections::{BTreeSet, HashMap};

use swc_ecma_ast::{
    Callee, Decl, Expr, Ident, MemberProp, ModuleItem, Prop, PropName, PropOrSpread, Stmt,
};

use crate::{ParsedFile, TsParser};

const SCHEMA_PREFIX: &str = "const __temp = ";

pub fn collect_schema_identifiers(expression: &Expr) -> Vec<String> {
    let mut names = BTreeSet::new();
    visit_references(expression, &mut |identifier, _| {
        if identifier.sym != "z" {
            names.insert(identifier.sym.to_string());
        }
    });
    names.into_iter().collect()
}

pub fn identifiers_in_schema(parser: &TsParser, schema: &str) -> Vec<String> {
    parse_schema(parser, schema)
        .as_ref()
        .and_then(schema_expression)
        .map_or_else(Vec::new, collect_schema_identifiers)
}

pub fn replace_schema_references(
    parser: &TsParser,
    schema: &mut Option<String>,
    replacements: &HashMap<String, String>,
) -> bool {
    if replacements.is_empty() {
        return false;
    }
    let Some(schema) = schema else { return false };
    let Some(parsed) = parse_schema(parser, schema) else {
        return false;
    };
    let Some(expression) = schema_expression(&parsed) else {
        return false;
    };
    let start = parsed.source_file.start_pos.0 as usize + SCHEMA_PREFIX.len();
    let mut edits = Vec::new();
    visit_references(expression, &mut |identifier, shorthand| {
        let name = identifier.sym.as_ref();
        let Some(replacement) = replacements.get(name) else {
            return;
        };
        let beginning = identifier.span.lo.0 as usize - start;
        let end = identifier.span.hi.0 as usize - start;
        let rendered = if shorthand {
            format!("{name}: {replacement}")
        } else {
            replacement.clone()
        };
        edits.push((beginning, end, rendered));
    });
    edits.sort_by_key(|(beginning, _, _)| *beginning);
    let changed = !edits.is_empty();
    for (beginning, end, rendered) in edits.into_iter().rev() {
        schema.replace_range(beginning..end, &rendered);
    }
    changed
}

fn parse_schema(parser: &TsParser, schema: &str) -> Option<ParsedFile> {
    parser
        .parse_source("<schema>", &format!("{SCHEMA_PREFIX}{schema};"))
        .ok()
}

fn schema_expression(parsed: &ParsedFile) -> Option<&Expr> {
    let ModuleItem::Stmt(Stmt::Decl(Decl::Var(declaration))) = parsed.module.body.first()? else {
        return None;
    };
    declaration.decls.first()?.init.as_deref()
}

fn visit_references(expression: &Expr, visit: &mut impl FnMut(&Ident, bool)) {
    match expression {
        Expr::Ident(identifier) => visit(identifier, false),
        Expr::Member(member) => {
            visit_references(&member.obj, visit);
            if let MemberProp::Computed(property) = &member.prop {
                visit_references(&property.expr, visit);
            }
        }
        Expr::Call(call) => {
            if let Callee::Expr(callee) = &call.callee {
                visit_references(callee, visit);
            }
            for argument in &call.args {
                visit_references(&argument.expr, visit);
            }
        }
        Expr::Object(object) => {
            for property in &object.props {
                visit_property(property, visit);
            }
        }
        Expr::Array(array) => {
            for element in array.elems.iter().flatten() {
                visit_references(&element.expr, visit);
            }
        }
        Expr::Paren(parenthesized) => visit_references(&parenthesized.expr, visit),
        Expr::TsAs(assertion) => visit_references(&assertion.expr, visit),
        Expr::TsSatisfies(assertion) => visit_references(&assertion.expr, visit),
        Expr::TsNonNull(assertion) => visit_references(&assertion.expr, visit),
        _ => {}
    }
}

fn visit_property(property: &PropOrSpread, visit: &mut impl FnMut(&Ident, bool)) {
    let PropOrSpread::Prop(property) = property else {
        if let PropOrSpread::Spread(spread) = property {
            visit_references(&spread.expr, visit);
        }
        return;
    };
    match property.as_ref() {
        Prop::KeyValue(property) => {
            if let PropName::Computed(key) = &property.key {
                visit_references(&key.expr, visit);
            }
            visit_references(&property.value, visit);
        }
        Prop::Shorthand(identifier) => visit(identifier, true),
        _ => {}
    }
}

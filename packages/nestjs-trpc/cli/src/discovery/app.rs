use super::router_options::{group_entry, named_entry, static_expression, static_object};
use super::sources::{unwrap_expression, ClassLocation, SourceFiles};
use crate::parser::class::{class_decorator, classes, object_value};
use crate::{ParsedFile, Result, RouterExportKind};
use std::collections::{HashMap, HashSet};
use swc_ecma_ast::{BlockStmtOrExpr, Expr, ExprOrSpread, Lit, ObjectLit, PropOrSpread};

pub(super) struct RegisteredRoot {
    pub location: ClassLocation,
    pub name: RegisteredName,
}

pub(super) enum RegisteredName {
    Class,
    Alias(Option<String>),
}

pub(super) struct RegisteredProviders {
    pub roots: Vec<RegisteredRoot>,
    pub complete: bool,
    pub mount_counts: HashMap<ClassLocation, usize>,
}

pub(super) fn discover_registered_providers(
    sources: &mut SourceFiles<'_>,
    entrypoint: &ParsedFile,
) -> Result<Option<RegisteredProviders>> {
    let mut pending_modules = entrypoint_modules(entrypoint);
    if pending_modules.is_empty() {
        return Ok(None);
    }
    let mut visited_modules = HashSet::new();
    let mut registered = RegisteredProviders {
        roots: Vec::new(),
        complete: true,
        mount_counts: HashMap::new(),
    };
    while let Some(module) = pending_modules.pop() {
        if !visited_modules.insert(module.clone()) {
            continue;
        }
        let file = sources.load(&module.file_path)?;
        let Some(decorator) = module_decorator(&file, &module.name) else {
            continue;
        };
        let Some(options) = module_options(&file, decorator) else {
            registered.complete = false;
            continue;
        };

        registered.complete &= collect_static_entries(&file, options, "imports", |expression| {
            add_import(sources, &file, expression, &mut pending_modules)
        })?;
        let mut module_tokens = HashSet::new();
        registered.complete &= collect_static_entries(&file, options, "providers", |expression| {
            add_provider(
                sources,
                &file,
                expression,
                &mut module_tokens,
                &mut registered,
            )
        })?;
    }
    Ok(Some(registered))
}

fn entrypoint_modules(file: &ParsedFile) -> Vec<ClassLocation> {
    let modules: Vec<_> = classes(file)
        .filter(|class| class_decorator(class.body, "Module").is_some())
        .collect();
    let exported: Vec<_> = modules
        .iter()
        .filter(|module| module.export_kind != RouterExportKind::None)
        .collect();
    if let Some(app) = exported.iter().find(|module| module.name == "AppModule") {
        return vec![ClassLocation::new(file, app)];
    }
    if let [module] = exported.as_slice() {
        return vec![ClassLocation::new(file, module)];
    }
    modules
        .iter()
        .map(|module| ClassLocation::new(file, module))
        .collect()
}

fn add_import(
    sources: &mut SourceFiles<'_>,
    file: &ParsedFile,
    expression: &Expr,
    pending_modules: &mut Vec<ClassLocation>,
) -> Result<bool> {
    let Some((reference, is_static)) = module_reference(expression) else {
        return Ok(false);
    };
    if let Some(imported) = sources.resolve_class(file, reference)? {
        pending_modules.push(imported);
        return Ok(is_static);
    }
    Ok(sources.is_external_import(file, reference))
}

fn add_provider(
    sources: &mut SourceFiles<'_>,
    file: &ParsedFile,
    expression: &Expr,
    module_tokens: &mut HashSet<ClassLocation>,
    registered: &mut RegisteredProviders,
) -> Result<bool> {
    let token_reference = provider_token(expression);
    let token = token_reference
        .map(|reference| sources.resolve_class(file, reference))
        .transpose()?
        .flatten();
    let token_name = token
        .as_ref()
        .map(|token| token.name.clone())
        .or_else(|| token_reference.and_then(|reference| string_token(file, reference)));
    if let Some(token) = token {
        if !module_tokens.insert(token.clone()) {
            return Ok(true);
        }
        *registered.mount_counts.entry(token).or_default() += 1;
    }
    let Some((implementation, name)) = provider_implementation(expression, token_name) else {
        return Ok(expression.as_object().is_some_and(is_custom_provider));
    };
    if let Some(location) = sources.resolve_class(file, implementation)? {
        registered.roots.push(RegisteredRoot { location, name });
        return Ok(true);
    }
    Ok(sources.is_external_import(file, implementation))
}

fn module_decorator<'a>(file: &'a ParsedFile, name: &str) -> Option<&'a Expr> {
    let class = classes(file).find(|class| class.name == name)?;
    class_decorator(class.body, "Module")
}

fn module_options<'a>(file: &'a ParsedFile, decorator: &'a Expr) -> Option<&'a ObjectLit> {
    let argument = decorator.as_call()?.args.first()?;
    argument
        .spread
        .is_none()
        .then(|| static_object(file, &argument.expr))
        .flatten()
}

fn collect_static_entries(
    file: &ParsedFile,
    options: &ObjectLit,
    field: &str,
    mut add_entry: impl FnMut(&Expr) -> Result<bool>,
) -> Result<bool> {
    let dynamic_options = options
        .props
        .iter()
        .any(|property| group_entry(property).is_none());
    let Some(expression) = named_entry(options, field) else {
        return Ok(!dynamic_options);
    };
    let Some(array) = static_expression(file, &expression).and_then(Expr::as_array) else {
        return Ok(false);
    };
    let mut complete = !dynamic_options;
    for ExprOrSpread { spread, expr } in array.elems.iter().flatten() {
        complete &= spread.is_none() && add_entry(unwrap_expression(expr))?;
    }
    Ok(complete)
}

fn module_reference(expression: &Expr) -> Option<(&Expr, bool)> {
    if expression.is_ident() || expression.is_member() {
        return Some((expression, true));
    }
    let call = expression.as_call()?;
    let callee = call.callee.as_expr()?;
    if let Some(member) = callee.as_member() {
        return Some((&member.obj, false));
    }
    if callee.as_ident()?.sym != "forwardRef" {
        return None;
    }
    let callback = call.args.first()?.expr.as_arrow()?;
    match &*callback.body {
        BlockStmtOrExpr::Expr(expression) => Some((unwrap_expression(expression), true)),
        BlockStmtOrExpr::BlockStmt(_) => None,
    }
}

fn provider_token(expression: &Expr) -> Option<&Expr> {
    if expression.is_ident() || expression.is_member() {
        return Some(expression);
    }
    object_value(expression.as_object()?, "provide")
}

fn provider_implementation(
    expression: &Expr,
    token_name: Option<String>,
) -> Option<(&Expr, RegisteredName)> {
    if expression.is_ident() || expression.is_member() {
        return Some((expression, RegisteredName::Class));
    }
    let provider = expression.as_object()?;
    if let Some(implementation) = object_value(provider, "useClass") {
        return Some((implementation, RegisteredName::Class));
    }
    Some((
        object_value(provider, "useExisting")?,
        RegisteredName::Alias(token_name),
    ))
}

fn string_token(file: &ParsedFile, expression: &Expr) -> Option<String> {
    let Expr::Lit(Lit::Str(value)) = static_expression(file, expression)? else {
        return None;
    };
    Some(value.value.to_string_lossy().into_owned())
}

fn is_custom_provider(provider: &ObjectLit) -> bool {
    object_value(provider, "provide").is_some()
        && !provider.props.iter().any(PropOrSpread::is_spread)
}

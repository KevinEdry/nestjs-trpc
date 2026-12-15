//! Loads the procedure providers that `@Router({ nested })` mounts, so the
//! generated `AppRouter` has the same tree as the runtime.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};
use swc_ecma_ast::{Decl, ImportSpecifier, ModuleDecl, ModuleExportName, ModuleItem, Stmt};

use crate::parser::imports::module_path::resolve_module_path;
use crate::parser::imports::ImportResolver;
use crate::tsconfig::resolve_compiler_options;
use crate::{
    extract_procedures_from_class, ClassReference, DecoratorParser, NestedRoute, OutputInference,
    ParsedFile, RouterMetadata, TsParser,
};

/// Points every nested class reference at the file that declares the class,
/// then adds each mounted class without a `@Router` of its own as a
/// non-standalone router, and its file to `parsed_files`.
pub fn load_mounted_providers(
    routers: &mut Vec<RouterMetadata>,
    parsed_files: &mut Vec<ParsedFile>,
    parser: &TsParser,
    base_directory: &Path,
) -> Result<()> {
    if routers.iter().all(|router| router.nested.is_empty()) {
        return Ok(());
    }

    let mut resolver = ImportResolver::new(parser);
    let files_by_path: HashMap<&Path, &ParsedFile> = parsed_files
        .iter()
        .map(|file| (file.file_path.as_path(), file))
        .collect();
    let known_files: HashMap<PathBuf, PathBuf> = parsed_files
        .iter()
        .filter_map(|file| {
            Some((
                fs::canonicalize(&file.file_path).ok()?,
                file.file_path.clone(),
            ))
        })
        .collect();

    for router in routers
        .iter_mut()
        .filter(|router| !router.nested.is_empty())
    {
        let Some(source_file) = files_by_path.get(router.file_path.as_path()) else {
            continue;
        };
        let mut nested = std::mem::take(&mut router.nested);
        let mut context = ResolveContext {
            source_file,
            resolver: &mut resolver,
            base_directory,
            known_files: &known_files,
        };
        let path = vec![router.alias.clone().unwrap_or_else(|| router.name.clone())];
        resolve_routes(&mut nested, &path, &mut context)?;
        router.nested = nested;
    }

    let mounted: Vec<ClassReference> = routers
        .iter()
        .flat_map(|router| collect_references(&router.nested))
        .collect();
    for reference in mounted {
        if routers
            .iter()
            .any(|router| router.is_declared_by(&reference))
        {
            continue;
        }
        routers.push(load_provider(&reference, parsed_files, parser)?);
    }

    Ok(())
}

struct ResolveContext<'a, 'b> {
    source_file: &'a ParsedFile,
    resolver: &'a mut ImportResolver<'b>,
    base_directory: &'a Path,
    /// The scanner's spelling of each parsed file, by canonical path.
    known_files: &'a HashMap<PathBuf, PathBuf>,
}

fn resolve_routes(
    routes: &mut [NestedRoute],
    parent_path: &[String],
    context: &mut ResolveContext,
) -> Result<()> {
    for route in routes {
        let path = [parent_path, std::slice::from_ref(&route.key)].concat();
        if let Some(reference) = route.procedures.as_mut() {
            *reference = find_declaration(reference, context)
                .ok_or_else(|| unresolved_class(reference, &path, context))?;
        }
        resolve_routes(&mut route.children, &path, context)?;
    }
    Ok(())
}

fn unresolved_class(
    reference: &ClassReference,
    path: &[String],
    context: &ResolveContext,
) -> anyhow::Error {
    anyhow!(
        "Could not find the class {} mounted at \"{}\" in {}. Import it with a relative path, a tsconfig path alias or a barrel file.",
        reference.class_name,
        path.join("."),
        context.source_file.file_path.display()
    )
}

/// Follows a class name as written in the router file to the class it names,
/// which may be declared in another file and under another name.
fn find_declaration(
    reference: &ClassReference,
    context: &mut ResolveContext,
) -> Option<ClassReference> {
    let source_file = context.source_file;
    if declares_class(source_file, &reference.class_name).is_some() {
        return Some(reference.clone());
    }

    let (specifier, imported_name) = find_import(source_file, &reference.class_name)?;
    let source_directory = source_file.file_path.parent()?;
    let module_file = resolve_specifier(source_directory, &specifier)?;
    let resolved = context
        .resolver
        .resolve_export(&module_file, &imported_name, context.base_directory)
        .ok()?;

    // Keep the scanner's spelling of a path, so a provider that also has its
    // own `@Router` matches that router.
    let declaring = fs::canonicalize(&resolved.source_file).ok()?;
    let file_path = context
        .known_files
        .get(&declaring)
        .cloned()
        .unwrap_or(declaring);
    Some(ClassReference {
        class_name: resolved.name,
        file_path,
    })
}

/// Returns whether the file declares the class, and whether it exports it by name.
fn declares_class(file: &ParsedFile, class_name: &str) -> Option<bool> {
    file.module.body.iter().find_map(|item| match item {
        ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(export)) => match &export.decl {
            Decl::Class(class) if class.ident.sym == class_name => Some(true),
            _ => None,
        },
        ModuleItem::Stmt(Stmt::Decl(Decl::Class(class))) if class.ident.sym == class_name => {
            Some(false)
        }
        _ => None,
    })
}

fn find_import(file: &ParsedFile, local_name: &str) -> Option<(String, String)> {
    file.module.body.iter().find_map(|item| {
        let ModuleItem::ModuleDecl(ModuleDecl::Import(import)) = item else {
            return None;
        };
        let imported = import
            .specifiers
            .iter()
            .find_map(|specifier| imported_name(specifier, local_name))?;
        Some((import.src.value.to_string_lossy().into_owned(), imported))
    })
}

fn imported_name(specifier: &ImportSpecifier, local_name: &str) -> Option<String> {
    let ImportSpecifier::Named(named) = specifier else {
        return None;
    };
    if named.local.sym != local_name {
        return None;
    }
    Some(match &named.imported {
        None => local_name.to_string(),
        Some(ModuleExportName::Ident(ident)) => ident.sym.to_string(),
        Some(ModuleExportName::Str(s)) => s.value.to_string_lossy().into_owned(),
    })
}

fn resolve_specifier(source_directory: &Path, specifier: &str) -> Option<PathBuf> {
    if specifier.starts_with('.') {
        return resolve_module_path(source_directory, specifier);
    }
    resolve_path_alias(source_directory, specifier)
}

// ponytail: `paths` resolve against the nearest tsconfig.json (or its baseUrl),
// even when they come from a config it extends in another folder.
fn resolve_path_alias(source_directory: &Path, specifier: &str) -> Option<PathBuf> {
    let config_directory = source_directory
        .ancestors()
        .find(|directory| directory.join("tsconfig.json").is_file())?;
    let options = resolve_compiler_options(config_directory)?;
    let base = config_directory.join(
        options
            .get("baseUrl")
            .and_then(|v| v.as_str())
            .unwrap_or("."),
    );
    let paths = options.get("paths")?.as_object()?;

    paths.iter().find_map(|(pattern, targets)| {
        let rest = match pattern.strip_suffix('*') {
            Some(prefix) => specifier.strip_prefix(prefix)?,
            None if pattern == specifier => "",
            None => return None,
        };
        targets
            .as_array()?
            .iter()
            .find_map(|target| resolve_module_path(&base, &target.as_str()?.replace('*', rest)))
    })
}

fn collect_references(routes: &[NestedRoute]) -> Vec<ClassReference> {
    routes
        .iter()
        .flat_map(|route| {
            route
                .procedures
                .iter()
                .cloned()
                .chain(collect_references(&route.children))
        })
        .collect()
}

fn load_provider(
    reference: &ClassReference,
    parsed_files: &mut Vec<ParsedFile>,
    parser: &TsParser,
) -> Result<RouterMetadata> {
    let existing = parsed_files
        .iter()
        .position(|file| file.file_path == reference.file_path);
    let index = if let Some(index) = existing {
        index
    } else {
        parsed_files.push(parser.parse_file(&reference.file_path)?);
        parsed_files.len() - 1
    };
    let file = &parsed_files[index];

    let mut procedures =
        extract_procedures_from_class(file, &reference.class_name, &DecoratorParser::new());
    if declares_class(file, &reference.class_name) == Some(true) {
        for procedure in procedures.iter_mut().filter(|p| p.output_schema.is_none()) {
            procedure.output_inference = Some(OutputInference {
                router_class_name: reference.class_name.clone(),
                router_file_path: reference.file_path.clone(),
                local_name: reference.class_name.clone(),
            });
        }
    }

    Ok(RouterMetadata {
        name: reference.class_name.clone(),
        alias: None,
        file_path: reference.file_path.clone(),
        procedures,
        nested: Vec::new(),
        standalone: false,
    })
}

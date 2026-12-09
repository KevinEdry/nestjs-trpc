use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use swc_ecma_ast::{Decl, ImportSpecifier, ModuleDecl, ModuleExportName, ModuleItem};

use crate::generator::{SchemaLocation, SchemaLocations};
use crate::parser::imports::module_path::resolve_module_path;
use crate::parser::local_function::{declares_unexported_function, specifier_exported_names};
use crate::parser::schema::{identifiers_in_schema, replace_schema_references};
use crate::{
    flatten_zod_schema, GeneratorError, ParsedFile, ProcedureMetadata, RouterMetadata, TsParser,
};

pub(super) fn build_schema_locations(parsed_files: &[ParsedFile]) -> SchemaLocations {
    parsed_files
        .iter()
        .map(|file| (file.file_path.clone(), file_schema_locations(file)))
        .collect()
}

fn file_schema_locations(file: &ParsedFile) -> HashMap<String, SchemaLocation> {
    let mut locations = HashMap::new();
    for name in local_schema_exports(file) {
        locations.insert(
            name.to_owned(),
            SchemaLocation {
                source_file: file.file_path.clone(),
                export_name: name.to_owned(),
            },
        );
    }
    for item in &file.module.body {
        if let ModuleItem::ModuleDecl(ModuleDecl::Import(import)) = item {
            add_schema_imports(&mut locations, file, import);
        }
    }
    locations
}

// Re-import through the same module as the provider. A barrel can intentionally expose a
// declaration under a different name, and two providers can use the same local binding.
fn add_schema_imports(
    locations: &mut HashMap<String, SchemaLocation>,
    file: &ParsedFile,
    declaration: &swc_ecma_ast::ImportDecl,
) {
    if declaration.type_only {
        return;
    }
    let module = declaration.src.value.to_string_lossy();
    let source_file = if module.starts_with('.') || module.starts_with('/') {
        let parent = file.file_path.parent().unwrap_or_else(|| Path::new("."));
        let Some(source) = resolve_module_path(parent, &module) else {
            return;
        };
        source
    } else {
        PathBuf::from(module.as_ref())
    };
    for specifier in &declaration.specifiers {
        let local = specifier.local().sym.to_string();
        let export_name = match specifier {
            ImportSpecifier::Named(named) if named.is_type_only => continue,
            ImportSpecifier::Named(named) => named.imported.as_ref().map_or_else(
                || local.clone(),
                |name| match name {
                    ModuleExportName::Ident(id) => id.sym.to_string(),
                    ModuleExportName::Str(s) => {
                        serde_json::Value::String(s.value.to_string_lossy().into_owned())
                            .to_string()
                    }
                },
            ),
            ImportSpecifier::Default(_) => "default".to_owned(),
            ImportSpecifier::Namespace(_) => "*".to_owned(),
        };
        locations.insert(
            local,
            SchemaLocation {
                source_file: source_file.clone(),
                export_name,
            },
        );
    }
}

fn local_schema_exports(file: &ParsedFile) -> impl Iterator<Item = &str> {
    specifier_exported_names(file).chain(file.module.body.iter().flat_map(|item| {
        let ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(export)) = item else {
            return Vec::new();
        };
        match &export.decl {
            Decl::Var(variables) => variables
                .decls
                .iter()
                .filter_map(|declaration| declaration.name.as_ident())
                .map(|identifier| identifier.id.sym.as_ref())
                .collect(),
            Decl::Fn(function) => vec![function.ident.sym.as_ref()],
            _ => Vec::new(),
        }
    }))
}

pub(super) fn flatten_unimportable_schemas(
    routers: &mut [RouterMetadata],
    schema_locations: &SchemaLocations,
    parser: &TsParser,
    parsed_files: &[ParsedFile],
    base_directory: &Path,
) -> Result<(), GeneratorError> {
    let files: HashMap<_, _> = parsed_files
        .iter()
        .map(|file| (&file.file_path, file))
        .collect();
    for router in routers {
        let Some(file) = files.get(&router.file_path) else {
            continue;
        };
        let importable = schema_locations
            .get(&router.file_path)
            .into_iter()
            .flat_map(HashMap::keys)
            .cloned()
            .collect();
        for procedure in &mut router.procedures {
            flatten_procedure_schemas(procedure, parser, file, base_directory, &importable)?;
        }
    }
    Ok(())
}

fn flatten_procedure_schemas(
    procedure: &mut ProcedureMetadata,
    parser: &TsParser,
    file: &ParsedFile,
    base_directory: &Path,
    importable: &HashSet<String>,
) -> Result<(), GeneratorError> {
    let mut replacements = HashMap::new();
    for name in procedure
        .schema_identifiers
        .iter()
        .filter(|name| !importable.contains(*name))
    {
        if declares_unexported_function(file, name) {
            return Err(GeneratorError::UnexportedParserFunction {
                path: file.file_path.clone(),
                name: name.clone(),
            });
        }
        let Ok(resolved) = flatten_zod_schema(parser, name, file, base_directory, importable)
        else {
            continue;
        };
        if resolved != *name {
            replacements.insert(name.clone(), resolved);
        }
    }
    let input_changed =
        replace_schema_references(parser, &mut procedure.input_schema, &replacements);
    let output_changed =
        replace_schema_references(parser, &mut procedure.output_schema, &replacements);
    if input_changed {
        procedure.input_schema_ref = None;
    }
    if output_changed {
        procedure.output_schema_ref = None;
    }
    if input_changed || output_changed {
        let names: BTreeSet<_> = [&procedure.input_schema, &procedure.output_schema]
            .into_iter()
            .flatten()
            .flat_map(|schema| identifiers_in_schema(parser, schema))
            .collect();
        procedure.schema_identifiers = names.into_iter().collect();
    }
    Ok(())
}

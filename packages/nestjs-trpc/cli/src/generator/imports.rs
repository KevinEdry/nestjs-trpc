use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::parser::schema::replace_schema_references;
use crate::{ProcedureMetadata, RouterMetadata, StaticGenerator, TsParser};

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SchemaLocation {
    pub(crate) source_file: PathBuf,
    pub(crate) export_name: String,
}

pub type SchemaLocations = HashMap<PathBuf, HashMap<String, SchemaLocation>>;

pub(super) struct NamedImport {
    pub(super) source_file: PathBuf,
    pub(super) export_name: String,
    pub(super) local_name: String,
}

#[derive(Default)]
struct NamedImports {
    order: Vec<NamedImport>,
    imports: HashMap<(SchemaLocation, String), String>,
}

impl NamedImports {
    fn bind(
        &mut self,
        location: SchemaLocation,
        preferred: &str,
        used: &mut HashSet<String>,
    ) -> String {
        let key = (location, preferred.to_owned());
        if let Some(name) = self.imports.get(&key) {
            return name.clone();
        }
        let mut name = preferred.to_owned();
        let mut suffix = 2;
        while !used.insert(name.clone()) {
            name = format!("{preferred}_{suffix}");
            suffix += 1;
        }
        self.order.push(NamedImport {
            source_file: key.0.source_file.clone(),
            export_name: key.0.export_name.clone(),
            local_name: name.clone(),
        });
        self.imports.insert(key, name.clone());
        name
    }
}

pub(super) struct ImportBindings {
    pub(super) routers: Vec<RouterMetadata>,
    schemas: NamedImports,
    types: NamedImports,
}

impl ImportBindings {
    pub(super) fn render(&self, generator: &StaticGenerator, output_file: &Path) -> String {
        let mut imports =
            super::render_imports(generator, "import", self.schemas.order.iter(), output_file);
        imports.push_str(&super::render_imports(
            generator,
            "import type",
            self.types.order.iter(),
            output_file,
        ));
        imports
    }
}

pub(super) fn resolve_imports(
    routers: &[RouterMetadata],
    generator: &StaticGenerator,
    find_schema: impl Fn(&Path, &str) -> Option<SchemaLocation>,
) -> ImportBindings {
    let mut routers = routers.to_vec();
    let mut used: HashSet<String> = [
        "initTRPC",
        "z",
        "t",
        "publicProcedure",
        "appRouter",
        "AppRouter",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    if let Some(transformer) = &generator.transformer {
        used.insert(transformer.import_name.clone());
    }
    let mut schemas = NamedImports::default();
    let parser = TsParser::new();
    for router in &mut routers {
        let bind = |name: &str| {
            let location = find_schema(&router.file_path, name)?;
            Some(schemas.bind(location, name, &mut used))
        };
        bind_router_schemas(&mut router.procedures, &parser, bind);
    }

    let mut types = NamedImports::default();
    for inference in routers
        .iter_mut()
        .flat_map(|router| &mut router.procedures)
        .filter_map(|procedure| procedure.output_inference.as_mut())
    {
        let class_name = &inference.router_class_name;
        let location = SchemaLocation {
            source_file: inference.router_file_path.clone(),
            export_name: class_name.clone(),
        };
        inference.router_class_name = types.bind(location, class_name, &mut used);
    }
    ImportBindings {
        routers,
        schemas,
        types,
    }
}

fn bind_router_schemas(
    procedures: &mut [ProcedureMetadata],
    parser: &TsParser,
    mut bind: impl FnMut(&str) -> Option<String>,
) {
    for procedure in procedures {
        let replacements: HashMap<_, _> = extract_schema_refs(procedure)
            .into_iter()
            .filter_map(|name| {
                let local_name = bind(name)?;
                (local_name != name).then(|| (name.to_owned(), local_name))
            })
            .collect();
        replace_schema_references(parser, &mut procedure.input_schema, &replacements);
        replace_schema_references(parser, &mut procedure.output_schema, &replacements);
    }
}

pub(super) fn extract_schema_refs(procedure: &ProcedureMetadata) -> Vec<&str> {
    let schema_refs = [
        procedure.input_schema_ref.as_deref(),
        procedure.output_schema_ref.as_deref(),
    ];
    schema_refs
        .into_iter()
        .flatten()
        .chain(procedure.schema_identifiers.iter().map(String::as_str))
        .collect()
}

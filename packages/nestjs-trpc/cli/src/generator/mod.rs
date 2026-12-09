mod imports;
mod routes;
pub mod server;
pub mod types;

use imports::NamedImport;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};

use crate::parser::module::TransformerInfo;

pub(crate) use imports::{SchemaLocation, SchemaLocations};
pub(crate) use routes::router_key;
pub use server::{generate_server_file, ServerGenerator};
pub use types::{generate_types_file, TypesGenerator};

pub type GeneratorResult<T> = std::result::Result<T, crate::error::GeneratorError>;

#[derive(Debug, Clone)]
pub struct StaticGenerator {
    pub(crate) use_single_quotes: bool,

    pub(crate) use_semicolons: bool,

    pub(crate) import_extension: bool,

    pub(crate) transformer: Option<TransformerInfo>,
}

impl Default for StaticGenerator {
    fn default() -> Self {
        Self::new()
    }
}

impl StaticGenerator {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            use_single_quotes: false,
            use_semicolons: true,
            import_extension: false,
            transformer: None,
        }
    }

    #[must_use]
    pub const fn with_single_quotes(mut self, use_single_quotes: bool) -> Self {
        self.use_single_quotes = use_single_quotes;
        self
    }

    #[must_use]
    pub const fn with_semicolons(mut self, use_semicolons: bool) -> Self {
        self.use_semicolons = use_semicolons;
        self
    }

    #[must_use]
    pub const fn with_import_extension(mut self, import_extension: bool) -> Self {
        self.import_extension = import_extension;
        self
    }

    #[must_use]
    pub fn with_transformer(mut self, transformer: Option<TransformerInfo>) -> Self {
        self.transformer = transformer;
        self
    }

    const fn quote(&self) -> char {
        if self.use_single_quotes {
            '\''
        } else {
            '"'
        }
    }

    const fn terminator(&self) -> &str {
        if self.use_semicolons {
            ";"
        } else {
            ""
        }
    }

    #[must_use]
    pub fn generate_static_declarations(&self) -> String {
        let q = self.quote();
        let term = self.terminator();

        let mut output = String::new();

        let _ = writeln!(
            output,
            "import {{ initTRPC }} from {q}@trpc/server{q}{term}"
        );
        let _ = writeln!(output, "import {{ z }} from {q}zod{q}{term}");

        if let Some(transformer) = &self.transformer {
            let _ = writeln!(output, "{}", self.generate_transformer_import(transformer));
        }

        output.push('\n');

        let _ = writeln!(output, "{}", self.generate_t_declaration());
        let _ = writeln!(output, "const publicProcedure = t.procedure{term}");

        output
    }

    #[must_use]
    pub fn generate_trpc_import(&self) -> String {
        let q = self.quote();
        let term = self.terminator();
        format!("import {{ initTRPC }} from {q}@trpc/server{q}{term}")
    }

    #[must_use]
    pub fn generate_zod_import(&self) -> String {
        let q = self.quote();
        let term = self.terminator();
        format!("import {{ z }} from {q}zod{q}{term}")
    }

    #[must_use]
    pub fn generate_t_declaration(&self) -> String {
        let term = self.terminator();
        self.transformer.as_ref().map_or_else(
            || format!("const t = initTRPC.create(){term}"),
            |transformer| {
                let name = &transformer.import_name;
                format!("const t = initTRPC.create({{ transformer: {name} }}){term}")
            },
        )
    }

    fn generate_transformer_import(&self, transformer: &TransformerInfo) -> String {
        let q = self.quote();
        let term = self.terminator();
        let name = &transformer.import_name;
        let package = &transformer.package_name;

        if transformer.is_default_import {
            format!("import {name} from {q}{package}{q}{term}")
        } else {
            format!("import {{ {name} }} from {q}{package}{q}{term}")
        }
    }

    #[must_use]
    pub fn generate_public_procedure_declaration(&self) -> String {
        let term = self.terminator();
        format!("const publicProcedure = t.procedure{term}")
    }

    pub fn generate_schema_imports<'a, I>(
        &self,
        schema_names: I,
        schema_locations: &std::collections::HashMap<String, std::path::PathBuf>,
        output_file_path: &Path,
    ) -> String
    where
        I: IntoIterator<Item = &'a str>,
    {
        self.render_named_imports("import", schema_names, schema_locations, output_file_path)
    }

    pub fn generate_type_imports<'a, I>(
        &self,
        type_names: I,
        type_locations: &std::collections::HashMap<String, std::path::PathBuf>,
        output_file_path: &Path,
    ) -> String
    where
        I: IntoIterator<Item = &'a str>,
    {
        self.render_named_imports("import type", type_names, type_locations, output_file_path)
    }

    fn render_named_imports<'a, I>(
        &self,
        keyword: &str,
        names: I,
        locations: &HashMap<String, PathBuf>,
        output_file_path: &Path,
    ) -> String
    where
        I: IntoIterator<Item = &'a str>,
    {
        let mut seen = HashSet::new();
        let imports: Vec<_> = names
            .into_iter()
            .filter(|name| seen.insert(*name))
            .filter_map(|name| {
                let source_file = locations.get(name)?.clone();
                Some(NamedImport {
                    source_file,
                    export_name: name.to_owned(),
                    local_name: name.to_owned(),
                })
            })
            .collect();
        render_imports(self, keyword, imports.iter(), output_file_path)
    }

    fn calculate_relative_path(from_dir: &Path, to_file: &Path, import_extension: bool) -> String {
        let relative = pathdiff::diff_paths(to_file, from_dir).map_or_else(
            || to_file.to_string_lossy().to_string(),
            |p| p.to_string_lossy().to_string(),
        );

        // Windows paths use backslashes which aren't valid in ES module import specifiers
        let relative = relative.replace('\\', "/");

        let without_ext = relative
            .strip_suffix(".ts")
            .or_else(|| relative.strip_suffix(".tsx"))
            .unwrap_or(&relative);

        let normalized_path = if import_extension {
            format!("{without_ext}.js")
        } else {
            without_ext.to_string()
        };

        if normalized_path.starts_with('.') || normalized_path.starts_with('/') {
            normalized_path
        } else {
            format!("./{normalized_path}")
        }
    }
}

fn render_imports<'a>(
    generator: &StaticGenerator,
    keyword: &str,
    imports: impl Iterator<Item = &'a NamedImport>,
    output_file_path: &Path,
) -> String {
    let directory = output_file_path.parent().unwrap_or_else(|| Path::new("."));
    let quote = generator.quote();
    let terminator = generator.terminator();
    let mut paths = Vec::new();
    let mut named = HashMap::<String, Vec<String>>::new();
    let mut statements = String::new();
    for import in imports {
        let path = resolve_import_path(directory, &import.source_file, generator.import_extension);
        if import.export_name == "*" {
            let local = &import.local_name;
            let _ = writeln!(
                statements,
                "{keyword} * as {local} from {quote}{path}{quote}{terminator}"
            );
            continue;
        }
        record_named_import(import, path, &mut paths, &mut named);
    }
    for path in paths {
        let specifiers = named[&path].join(", ");
        let _ = writeln!(
            statements,
            "{keyword} {{ {specifiers} }} from {quote}{path}{quote}{terminator}"
        );
    }
    statements
}

fn record_named_import(
    import: &NamedImport,
    path: String,
    paths: &mut Vec<String>,
    names: &mut HashMap<String, Vec<String>>,
) {
    let specifier = if import.export_name == import.local_name {
        import.local_name.clone()
    } else {
        format!("{} as {}", import.export_name, import.local_name)
    };
    names
        .entry(path.clone())
        .or_insert_with(|| {
            paths.push(path);
            Vec::new()
        })
        .push(specifier);
}

fn resolve_import_path(output_dir: &Path, source_path: &Path, import_extension: bool) -> String {
    let is_external_package = output_dir.is_absolute() && !source_path.is_absolute();
    if is_external_package {
        // Windows paths use backslashes which aren't valid in ES module import specifiers
        source_path.to_string_lossy().replace('\\', "/")
    } else {
        StaticGenerator::calculate_relative_path(output_dir, source_path, import_extension)
    }
}

#[must_use]
pub fn generate_static_section() -> String {
    StaticGenerator::new().generate_static_declarations()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn test_static_generator_creation() {
        let generator = StaticGenerator::new();
        assert!(!generator.use_single_quotes);
        assert!(generator.use_semicolons);
    }

    #[test]
    fn test_static_generator_default() {
        let generator = StaticGenerator::default();
        assert!(!generator.use_single_quotes);
        assert!(generator.use_semicolons);
    }

    #[test]
    fn test_generate_static_declarations() {
        let generator = StaticGenerator::new();
        let output = generator.generate_static_declarations();

        // Verify import declarations
        assert!(output.contains("import { initTRPC } from \"@trpc/server\";"));
        assert!(output.contains("import { z } from \"zod\";"));

        // Verify variable declarations
        assert!(output.contains("const t = initTRPC.create();"));
        assert!(output.contains("const publicProcedure = t.procedure;"));
    }

    #[test]
    fn test_generate_static_declarations_with_single_quotes() {
        let generator = StaticGenerator::new().with_single_quotes(true);
        let output = generator.generate_static_declarations();

        assert!(output.contains("import { initTRPC } from '@trpc/server';"));
        assert!(output.contains("import { z } from 'zod';"));
    }

    #[test]
    fn test_generate_static_declarations_without_semicolons() {
        let generator = StaticGenerator::new().with_semicolons(false);
        let output = generator.generate_static_declarations();

        assert!(output.contains("import { initTRPC } from \"@trpc/server\"\n"));
        assert!(output.contains("import { z } from \"zod\"\n"));
        assert!(output.contains("const t = initTRPC.create()\n"));
        assert!(output.contains("const publicProcedure = t.procedure\n"));
        // Verify no semicolons
        assert!(!output.contains(';'));
    }

    #[test]
    fn test_generate_trpc_import() {
        let generator = StaticGenerator::new();
        let output = generator.generate_trpc_import();
        assert_eq!(output, "import { initTRPC } from \"@trpc/server\";");
    }

    #[test]
    fn test_generate_zod_import() {
        let generator = StaticGenerator::new();
        let output = generator.generate_zod_import();
        assert_eq!(output, "import { z } from \"zod\";");
    }

    #[test]
    fn test_generate_t_declaration() {
        let generator = StaticGenerator::new();
        let output = generator.generate_t_declaration();
        assert_eq!(output, "const t = initTRPC.create();");
    }

    #[test]
    fn test_generate_public_procedure_declaration() {
        let generator = StaticGenerator::new();
        let output = generator.generate_public_procedure_declaration();
        assert_eq!(output, "const publicProcedure = t.procedure;");
    }

    #[test]
    fn test_generate_schema_imports() {
        let generator = StaticGenerator::new();

        let mut schema_locations: HashMap<String, std::path::PathBuf> = HashMap::new();
        schema_locations.insert(
            "userSchema".to_string(),
            std::path::PathBuf::from("src/schemas/user.schema.ts"),
        );
        schema_locations.insert(
            "postSchema".to_string(),
            std::path::PathBuf::from("src/schemas/post.schema.ts"),
        );

        let output_path = Path::new("src/@generated/server.ts");
        let schema_names = vec!["userSchema", "postSchema"];

        let output =
            generator.generate_schema_imports(schema_names, &schema_locations, output_path);

        // Verify imports are generated with relative paths
        assert!(output.contains("import { userSchema }"));
        assert!(output.contains("import { postSchema }"));
        // Path should be relative from @generated to schemas
        assert!(output.contains("../schemas/user.schema"));
        assert!(output.contains("../schemas/post.schema"));
    }

    #[test]
    fn test_generate_schema_imports_empty() {
        let generator = StaticGenerator::new();
        let schema_locations: HashMap<String, std::path::PathBuf> = HashMap::new();
        let output_path = Path::new("src/@generated/server.ts");

        let output = generator.generate_schema_imports(
            std::iter::empty::<&str>(),
            &schema_locations,
            output_path,
        );

        assert_eq!(output, "");
    }

    #[test]
    fn test_calculate_relative_path() {
        // Same directory
        let result = StaticGenerator::calculate_relative_path(
            Path::new("src/@generated"),
            Path::new("src/@generated/types.ts"),
            false,
        );
        assert_eq!(result, "./types");

        // Parent directory
        let result = StaticGenerator::calculate_relative_path(
            Path::new("src/@generated"),
            Path::new("src/schemas/user.ts"),
            false,
        );
        assert_eq!(result, "../schemas/user");
    }

    #[test]
    fn test_calculate_relative_path_with_js_extension() {
        let result = StaticGenerator::calculate_relative_path(
            Path::new("src/@generated"),
            Path::new("src/app.router.ts"),
            true,
        );
        assert_eq!(result, "../app.router.js");

        let result = StaticGenerator::calculate_relative_path(
            Path::new("src/@generated"),
            Path::new("src/folder.router.tsx"),
            true,
        );
        assert_eq!(result, "../folder.router.js");
    }

    #[test]
    fn test_resolve_import_path_normalizes_backslashes() {
        // On Unix, backslash is a valid filename char so this creates a single component.
        // On Windows, it creates a two-component path. Either way, the output must use
        // forward slashes since backslashes aren't valid in ES module import specifiers.
        // We need a platform-appropriate absolute path so is_external_package works correctly.
        #[cfg(unix)]
        let output_directory = Path::new("/absolute/path");
        #[cfg(windows)]
        let output_directory = Path::new("C:\\absolute\\path");

        let source_path = Path::new("schemas\\user.schema");

        let result = resolve_import_path(output_directory, source_path, false);

        assert!(
            !result.contains('\\'),
            "Import path must not contain backslashes, got: {result}"
        );
        assert_eq!(result, "schemas/user.schema");
    }

    #[test]
    fn test_static_declarations_format() {
        let generator = StaticGenerator::new();
        let output = generator.generate_static_declarations();

        // Verify proper formatting with blank line between imports and declarations
        let lines: Vec<&str> = output.lines().collect();
        assert_eq!(lines.len(), 5); // 2 imports + 1 blank + 2 declarations

        // First two lines are imports
        assert!(lines[0].starts_with("import"));
        assert!(lines[1].starts_with("import"));

        // Third line is blank
        assert_eq!(lines[2], "");

        // Last two lines are declarations
        assert!(lines[3].starts_with("const t"));
        assert!(lines[4].starts_with("const publicProcedure"));
    }

    #[test]
    fn test_convenience_function() {
        let output = generate_static_section();

        // Verify it produces the same output as the method
        let generator = StaticGenerator::new();
        let expected = generator.generate_static_declarations();

        assert_eq!(output, expected);
    }

    #[test]
    fn test_builder_pattern_chaining() {
        let generator = StaticGenerator::new()
            .with_single_quotes(true)
            .with_semicolons(false);

        assert!(generator.use_single_quotes);
        assert!(!generator.use_semicolons);
    }

    #[test]
    fn test_output_matches_expected_format() {
        let generator = StaticGenerator::new();
        let output = generator.generate_static_declarations();

        // This matches the format from the spec and examples
        let expected = r#"import { initTRPC } from "@trpc/server";
import { z } from "zod";

const t = initTRPC.create();
const publicProcedure = t.procedure;
"#;

        assert_eq!(output, expected);
    }

    // ========================================================================
    // Transformer output tests
    // ========================================================================

    #[test]
    fn test_generate_static_declarations_with_default_transformer() {
        let transformer = TransformerInfo {
            package_name: "superjson".to_string(),
            import_name: "superjson".to_string(),
            is_default_import: true,
        };
        let generator = StaticGenerator::new().with_transformer(Some(transformer));
        let output = generator.generate_static_declarations();

        assert!(output.contains("import superjson from \"superjson\";"));
        assert!(output.contains("const t = initTRPC.create({ transformer: superjson });"));
        assert!(output.contains("const publicProcedure = t.procedure;"));
    }

    #[test]
    fn test_generate_static_declarations_with_named_transformer() {
        let transformer = TransformerInfo {
            package_name: "custom-transformer".to_string(),
            import_name: "myTransformer".to_string(),
            is_default_import: false,
        };
        let generator = StaticGenerator::new().with_transformer(Some(transformer));
        let output = generator.generate_static_declarations();

        assert!(output.contains("import { myTransformer } from \"custom-transformer\";"));
        assert!(output.contains("const t = initTRPC.create({ transformer: myTransformer });"));
    }

    #[test]
    fn test_generate_static_declarations_transformer_with_single_quotes() {
        let transformer = TransformerInfo {
            package_name: "superjson".to_string(),
            import_name: "superjson".to_string(),
            is_default_import: true,
        };
        let generator = StaticGenerator::new()
            .with_single_quotes(true)
            .with_transformer(Some(transformer));
        let output = generator.generate_static_declarations();

        assert!(output.contains("import superjson from 'superjson';"));
        assert!(output.contains("import { initTRPC } from '@trpc/server';"));
    }

    #[test]
    fn test_generate_static_declarations_transformer_without_semicolons() {
        let transformer = TransformerInfo {
            package_name: "superjson".to_string(),
            import_name: "superjson".to_string(),
            is_default_import: true,
        };
        let generator = StaticGenerator::new()
            .with_semicolons(false)
            .with_transformer(Some(transformer));
        let output = generator.generate_static_declarations();

        assert!(output.contains("import superjson from \"superjson\"\n"));
        assert!(output.contains("const t = initTRPC.create({ transformer: superjson })\n"));
        assert!(!output.contains(';'));
    }

    #[test]
    fn test_generate_t_declaration_with_transformer() {
        let transformer = TransformerInfo {
            package_name: "superjson".to_string(),
            import_name: "superjson".to_string(),
            is_default_import: true,
        };
        let generator = StaticGenerator::new().with_transformer(Some(transformer));
        let output = generator.generate_t_declaration();

        assert_eq!(
            output,
            "const t = initTRPC.create({ transformer: superjson });"
        );
    }

    #[test]
    fn test_generate_t_declaration_without_transformer() {
        let generator = StaticGenerator::new();
        let output = generator.generate_t_declaration();
        assert_eq!(output, "const t = initTRPC.create();");
    }

    #[test]
    fn test_with_transformer_builder() {
        let transformer = TransformerInfo {
            package_name: "superjson".to_string(),
            import_name: "superjson".to_string(),
            is_default_import: true,
        };
        let generator = StaticGenerator::new().with_transformer(Some(transformer.clone()));
        assert!(generator.transformer.is_some());
        assert_eq!(generator.transformer.unwrap(), transformer);
    }

    #[test]
    fn test_with_transformer_none() {
        let generator = StaticGenerator::new().with_transformer(None);
        assert!(generator.transformer.is_none());
    }

    #[test]
    fn test_transformer_output_format() {
        let transformer = TransformerInfo {
            package_name: "superjson".to_string(),
            import_name: "superjson".to_string(),
            is_default_import: true,
        };
        let generator = StaticGenerator::new().with_transformer(Some(transformer));
        let output = generator.generate_static_declarations();

        let expected = r#"import { initTRPC } from "@trpc/server";
import { z } from "zod";
import superjson from "superjson";

const t = initTRPC.create({ transformer: superjson });
const publicProcedure = t.procedure;
"#;

        assert_eq!(output, expected);
    }
}

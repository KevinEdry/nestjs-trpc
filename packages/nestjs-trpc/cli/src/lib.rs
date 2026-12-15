// False positives from thiserror/miette derive macros - struct fields are used
// via string interpolation in #[error(...)] and diagnostic attributes
#![allow(unused_assignments)]

pub mod config;
pub mod diagnostic;
pub mod discovery;
pub mod error;
pub mod generation;
pub mod generator;
mod nested_mounts;
pub mod parser;
pub mod scanner;
pub mod tsconfig;
pub mod validation;
pub mod watcher;

pub use anyhow::Result;
pub use config::{Config, GenerationConfig, ParsingConfig};
pub use diagnostic::{
    DecoratorDiagnostic, ImportDiagnostic, NoRoutersDiagnostic, SchemaDiagnostic, SourceContext,
    SyntaxDiagnostic,
};
pub use discovery::discover_root_module;
pub use error::{CliError, ConfigError, GeneratorError, ImportError, ParserError, ScannerError};
pub use generation::{run_generation, GenerationResult};
pub use generator::{
    generate_server_file, generate_static_section, generate_types_file, ServerGenerator,
    StaticGenerator, TypesGenerator,
};
pub use parser::imports::{build_imports_map, DeclarationType, ImportResolver, ResolvedImport};
pub use parser::procedure::extract_procedures_from_class;
pub use parser::{
    extract_context, extract_middleware, extract_middleware_names_from_class, extract_routers,
    extract_trpc_options, flatten_zod_schema, is_procedure_decorator, parse_typescript_file,
    parse_typescript_source, resolve_context_file, resolve_transformer_import, ContextInfo,
    ContextParser, ContextProperty, DecoratorParser, MiddlewareInfo, MiddlewareParser,
    ModuleParser, ParsedFile, ProcedureDecoratorInfo, RouterExportKind, RouterInfo, RouterParser,
    TransformerInfo, TrpcModuleOptions, TsParser, ZodFlattener, ZodResult,
};
pub use scanner::{scan_for_routers, FileScanner};
pub use validation::{
    compute_diff, find_tsc, run_tsc_validation, DiffResult, TscError, TscResult, TscSeverity,
};
pub use watcher::{WatchConfig, WatchSession};

#[derive(Debug, Clone)]
pub struct RouterMetadata {
    pub name: String,
    pub alias: Option<String>,
    pub file_path: std::path::PathBuf,
    pub procedures: Vec<ProcedureMetadata>,
    pub nested: Vec<NestedRoute>,
    /// False for a provider that is only mounted through `nested` and has no
    /// `@Router` of its own, so it is not served at the root.
    pub standalone: bool,
}

/// One key of a router's `nested` map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NestedRoute {
    pub key: String,
    pub procedures: Option<ClassReference>,
    pub children: Vec<Self>,
}

/// A class as written in a file: before resolution `file_path` is the file that
/// mentions the name, afterwards it is the file that declares the class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassReference {
    pub class_name: String,
    pub file_path: std::path::PathBuf,
}

impl RouterMetadata {
    #[must_use]
    pub fn is_declared_by(&self, reference: &ClassReference) -> bool {
        (self.name.as_str(), self.file_path.as_path())
            == (reference.class_name.as_str(), reference.file_path.as_path())
    }
}

#[derive(Debug, Clone)]
pub struct ProcedureMetadata {
    pub name: String,
    pub procedure_type: ProcedureType,
    pub input_schema: Option<String>,
    pub output_schema: Option<String>,
    pub input_schema_ref: Option<String>,
    pub output_schema_ref: Option<String>,
    pub schema_identifiers: Vec<String>,

    /// When no explicit `output` schema is provided, the procedure output type is
    /// inferred from the resolver method's return type via `ReturnType<>` in the
    /// generated file. This is only populated for routers that can be imported by
    /// name; it stays `None` for non-exported or default-exported routers.
    pub output_inference: Option<OutputInference>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputInference {
    pub router_class_name: String,
    pub router_file_path: std::path::PathBuf,
    /// Name the generated file imports the class under. It differs from
    /// `router_class_name` when classes of the same name from other files are
    /// also imported.
    pub local_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcedureType {
    Query,
    Mutation,
    Subscription,
}

impl std::fmt::Display for ProcedureType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Query => write!(f, "query"),
            Self::Mutation => write!(f, "mutation"),
            Self::Subscription => write!(f, "subscription"),
        }
    }
}

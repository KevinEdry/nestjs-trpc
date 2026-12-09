mod schemas;

use self::schemas::{build_schema_locations, flatten_unimportable_schemas};
use crate::generator::SchemaLocations;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use tracing::{debug, info, warn};

use crate::discovery::discover_routers;
use crate::parser::module::TransformerInfo;
use crate::{
    FileScanner, ParserError, RouterMetadata, ServerGenerator, StaticGenerator, SyntaxDiagnostic,
    TsParser,
};

/// Result of a generation operation
#[derive(Debug, Clone)]
pub struct GenerationResult {
    pub router_count: usize,
    pub procedure_count: usize,
    pub duration_milliseconds: u64,
}

/// Core generation logic that can be called from both CLI and watch mode.
/// Returns router count, procedure count, and duration in milliseconds.
pub fn run_generation(
    base_directory: &Path,
    output_path: &Path,
    router_pattern: &str,
    transformer: Option<&TransformerInfo>,
    import_extension: bool,
) -> Result<GenerationResult> {
    run_generation_with_entrypoint(
        base_directory,
        output_path,
        router_pattern,
        transformer,
        import_extension,
        None,
        false,
    )
}

pub fn run_generation_with_entrypoint(
    base_directory: &Path,
    output_path: &Path,
    router_pattern: &str,
    transformer: Option<&TransformerInfo>,
    import_extension: bool,
    entrypoint: Option<&Path>,
    filter_registered: bool,
) -> Result<GenerationResult> {
    let start_time = Instant::now();

    let router_files = scan_router_files(base_directory, router_pattern)?;
    if router_files.is_empty() && entrypoint.is_none() {
        anyhow::bail!(
            "No router files found matching pattern '{router_pattern}' in '{}'",
            base_directory.display()
        );
    }
    let typescript_parser = TsParser::new();
    let (mut routers, parsed_files) = discover_routers(
        &typescript_parser,
        &router_files,
        entrypoint,
        filter_registered,
    )?;
    let schema_locations = build_schema_locations(&parsed_files);
    flatten_unimportable_schemas(
        &mut routers,
        &schema_locations,
        &typescript_parser,
        &parsed_files,
        base_directory,
    )?;
    write_server_file(
        output_path,
        &routers,
        &schema_locations,
        transformer,
        import_extension,
    )?;

    let router_count = routers
        .iter()
        .filter(|router| router.mount_path.is_empty())
        .count();
    let procedure_count = routers.iter().map(|r| r.procedures.len()).sum();
    // u128 millis won't overflow u64 for any realistic program lifetime (584 million years)
    #[allow(clippy::cast_possible_truncation)]
    let duration_milliseconds = start_time.elapsed().as_millis() as u64;

    Ok(GenerationResult {
        router_count,
        procedure_count,
        duration_milliseconds,
    })
}

fn scan_router_files(base_directory: &Path, pattern: &str) -> Result<Vec<PathBuf>> {
    let scanner = FileScanner::new(base_directory).with_context(|| {
        format!(
            "Failed to initialize scanner for '{}'",
            base_directory.display()
        )
    })?;

    let router_files = scanner
        .scan(pattern)
        .with_context(|| format!("Failed to scan for router files with pattern '{pattern}'"))?;

    info!(
        count = router_files.len(),
        pattern = %pattern,
        "Found router files"
    );

    for file in &router_files {
        debug!(file = ?file, "Found router file");
    }

    Ok(router_files)
}

pub(crate) fn print_parse_error(error: &ParserError) {
    if let ParserError::SyntaxError {
        path,
        line,
        column,
        message,
    } = error
    {
        if let Ok(content) = fs::read_to_string(path) {
            let diagnostic = SyntaxDiagnostic::new(path, &content, *line, *column, message.clone());
            let report = miette::Report::new(diagnostic);
            eprintln!("{report:?}");
            return;
        }
    }

    warn!("Parse error: {}", error);
}

fn write_server_file(
    output_path: &Path,
    routers: &[RouterMetadata],
    schema_locations: &SchemaLocations,
    transformer: Option<&TransformerInfo>,
    import_extension: bool,
) -> Result<PathBuf> {
    let static_generator = StaticGenerator::new()
        .with_transformer(transformer.cloned())
        .with_import_extension(import_extension);
    let server_generator = ServerGenerator::new().with_static_generator(static_generator);

    let server_file_path = if output_path
        .extension()
        .is_some_and(|ext| ext == "ts" || ext == "tsx")
    {
        output_path.to_path_buf()
    } else {
        output_path.join("server.ts")
    };
    let server_content = server_generator.generate_with_file_imports(
        routers,
        schema_locations,
        &server_file_path,
    )?;

    debug!(
        content_length = server_content.len(),
        "Generated server.ts content"
    );

    if let Some(parent) = server_file_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create output directory '{}'", parent.display()))?;
    }

    fs::write(&server_file_path, &server_content).with_context(|| {
        format!(
            "Failed to write generated file to '{}'",
            server_file_path.display()
        )
    })?;

    info!(output = %server_file_path.display(), "Generated server.ts");

    Ok(server_file_path)
}

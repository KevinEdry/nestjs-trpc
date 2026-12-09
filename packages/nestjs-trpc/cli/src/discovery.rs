mod app;
mod module_paths;
mod router_options;
mod routers;
mod sources;

use self::app::{discover_registered_providers, RegisteredName, RegisteredRoot};
use self::sources::{ClassLocation, SourceFiles};
use crate::error::ConfigError;
use crate::parser::class::classes;
use crate::parser::{extract_trpc_options, TsParser};
use crate::{ParsedFile, RouterMetadata};
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use tracing::{debug, info, trace};

const PACKAGE_JSON: &str = "package.json";

const DEFAULT_CANDIDATE_PATHS: &[&str] = &[
    "src/main.ts",
    "src/app.module.ts",
    "lib/main.ts",
    "lib/app.module.ts",
    "app.module.ts",
];

pub(crate) fn discover_routers(
    parser: &TsParser,
    router_files: &[PathBuf],
    entrypoint: Option<&Path>,
    filter_registered: bool,
) -> anyhow::Result<(Vec<RouterMetadata>, Vec<ParsedFile>)> {
    let directory = entrypoint
        .or_else(|| router_files.first().map(PathBuf::as_path))
        .and_then(Path::parent);
    let mut sources = SourceFiles::new(parser, directory);
    let registered = if let Some(entrypoint) = entrypoint {
        let file = sources.load(entrypoint)?;
        discover_registered_providers(&mut sources, &file)?
    } else {
        None
    };
    let allows_empty = registered
        .as_ref()
        .is_some_and(|providers| providers.complete);
    let mut mount_counts = None;
    let mut roots = Vec::new();
    if let Some(registered) = registered {
        roots = registered.roots;
        if filter_registered {
            let matches: HashSet<_> = router_files
                .iter()
                .filter_map(|path| path.canonicalize().ok())
                .collect();
            roots.retain(|root| matches.contains(&root.location.file_path));
        }
        if registered.complete {
            mount_counts = Some(registered.mount_counts);
        }
    }
    if !allows_empty {
        let mut seen: HashSet<_> = roots.iter().filter_map(direct_location).cloned().collect();
        roots.extend(
            scan_roots(&mut sources, router_files)?
                .into_iter()
                .filter(|location| seen.insert(location.clone()))
                .map(|location| RegisteredRoot {
                    location,
                    name: RegisteredName::Class,
                }),
        );
    }

    let (routers, files) = routers::expand_roots(sources, &roots, mount_counts)?;
    if routers.is_empty() && !allows_empty {
        anyhow::bail!(
            "No @Router decorated classes found in {} parsed files.\n\
            Ensure your router classes are decorated with @Router from 'nestjs-trpc'.",
            router_files.len()
        );
    }
    Ok((routers, files))
}

fn direct_location(root: &RegisteredRoot) -> Option<&ClassLocation> {
    matches!(root.name, RegisteredName::Class).then_some(&root.location)
}

fn scan_roots(
    sources: &mut SourceFiles<'_>,
    router_files: &[PathBuf],
) -> anyhow::Result<Vec<ClassLocation>> {
    let mut roots = Vec::new();
    let mut error_count = 0;
    for path in router_files {
        match sources.load(path) {
            Ok(file) => roots.extend(classes(&file).map(|class| ClassLocation::new(&file, &class))),
            Err(error) => {
                error_count += 1;
                crate::generation::print_parse_error(&error);
            }
        }
    }
    if error_count > 0 && error_count == router_files.len() {
        anyhow::bail!("Failed to parse any router files. {error_count} files had syntax errors.");
    }
    info!(
        parsed = router_files.len() - error_count,
        errors = error_count,
        "Parsed TypeScript files"
    );
    Ok(roots)
}

pub fn discover_root_module(base_directory: &Path) -> Result<PathBuf, ConfigError> {
    debug!("Starting root module discovery");

    if let Some(entry_point) = find_entry_point_from_package_json(base_directory)? {
        debug!(entry_point = ?entry_point, "Found entry point from package.json");

        if let Some(module) = find_trpc_module_near(&entry_point) {
            debug!(module = ?module, "Found TRPCModule near package.json entry point");
            return Ok(module);
        }
    }

    for candidate in DEFAULT_CANDIDATE_PATHS {
        let candidate_path = base_directory.join(candidate);
        trace!(candidate = ?candidate_path, "Checking candidate path");

        if !candidate_path.exists() {
            continue;
        }

        if let Some(module) = check_file_for_trpc_module(&candidate_path) {
            debug!(module = ?module, "Found TRPCModule in candidate");
            return Ok(module);
        }
    }

    Err(ConfigError::ModuleNotFound {
        searched_paths: DEFAULT_CANDIDATE_PATHS
            .iter()
            .map(|p| base_directory.join(p))
            .collect(),
    })
}

fn find_entry_point_from_package_json(
    base_directory: &Path,
) -> Result<Option<PathBuf>, ConfigError> {
    let package_json_path = base_directory.join(PACKAGE_JSON);

    if !package_json_path.exists() {
        debug!("No package.json found");
        return Ok(None);
    }

    let contents =
        fs::read_to_string(&package_json_path).map_err(|source| ConfigError::ReadFailed {
            path: package_json_path.clone(),
            source,
        })?;

    let package_json: Value =
        serde_json::from_str(&contents).map_err(|source| ConfigError::InvalidSyntax {
            path: package_json_path.clone(),
            message: format!("Invalid JSON in package.json: {source}"),
        })?;

    if let Some(source_field) = package_json.get("source").and_then(|v| v.as_str()) {
        let source_path = base_directory.join(source_field);
        if source_path.exists() {
            trace!(source = ?source_path, "Found 'source' field in package.json");
            return Ok(Some(source_path));
        }
    }

    if let Some(main_field) = package_json.get("main").and_then(|v| v.as_str()) {
        let main_path = base_directory.join(main_field);

        let typescript_equivalent = main_path.with_extension("").with_extension("ts");

        if typescript_equivalent.exists() {
            trace!(main = ?typescript_equivalent, "Found TypeScript equivalent of 'main' field");
            return Ok(Some(typescript_equivalent));
        }

        if main_path.exists() {
            trace!(main = ?main_path, "Found 'main' field in package.json");
            return Ok(Some(main_path));
        }
    }

    debug!("No valid entry point found in package.json");
    Ok(None)
}

fn find_trpc_module_near(entry_point: &Path) -> Option<PathBuf> {
    if check_file_for_trpc_module(entry_point).is_some() {
        return Some(entry_point.to_path_buf());
    }

    let parent_directory = entry_point.parent()?;

    for candidate in &["app.module.ts", "main.module.ts"] {
        let candidate_path = parent_directory.join(candidate);
        if let Some(module) = check_file_for_trpc_module(&candidate_path) {
            return Some(module);
        }
    }

    None
}

fn check_file_for_trpc_module(file_path: &Path) -> Option<PathBuf> {
    if !file_path.exists() {
        return None;
    }

    let parser = TsParser::new();
    let parsed = parser.parse_file(file_path).ok()?;

    if extract_trpc_options(&parsed).is_some() {
        Some(file_path.to_path_buf())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn create_package_json(directory: &Path, main: Option<&str>, source: Option<&str>) {
        let mut package_json = serde_json::json!({
            "name": "test-package",
            "version": "1.0.0"
        });

        if let Some(main_value) = main {
            package_json["main"] = serde_json::json!(main_value);
        }

        if let Some(source_value) = source {
            package_json["source"] = serde_json::json!(source_value);
        }

        fs::write(
            directory.join("package.json"),
            serde_json::to_string_pretty(&package_json).unwrap(),
        )
        .unwrap();
    }

    fn create_module_file(directory: &Path, path: &str, has_trpc: bool) {
        let file_path = directory.join(path);
        if let Some(parent) = file_path.parent() {
            fs::create_dir_all(parent).unwrap();
        }

        let content = if has_trpc {
            r"
            import { Module } from '@nestjs/common';
            import { TRPCModule } from 'nestjs-trpc';

            @Module({
                imports: [
                    TRPCModule.forRoot({
                        autoSchemaFile: './generated',
                    }),
                ],
            })
            export class AppModule {}
            "
        } else {
            r"
            import { Module } from '@nestjs/common';

            @Module({})
            export class AppModule {}
            "
        };

        fs::write(file_path, content).unwrap();
    }

    #[test]
    fn test_discover_from_package_json_source() {
        let temp_directory = TempDir::new().unwrap();
        let base = temp_directory.path();

        create_package_json(base, None, Some("src/main.ts"));
        create_module_file(base, "src/main.ts", true);

        let result = discover_root_module(base).unwrap();
        assert!(result.ends_with("src/main.ts"));
    }

    #[test]
    fn test_discover_from_package_json_main() {
        let temp_directory = TempDir::new().unwrap();
        let base = temp_directory.path();

        create_package_json(base, Some("dist/main.js"), None);
        create_module_file(base, "dist/main.ts", true);

        let result = discover_root_module(base).unwrap();
        assert!(result.ends_with("dist/main.ts"));
    }

    #[test]
    fn test_discover_from_default_candidates() {
        let temp_directory = TempDir::new().unwrap();
        let base = temp_directory.path();

        create_module_file(base, "src/app.module.ts", true);

        let result = discover_root_module(base).unwrap();
        assert!(result.ends_with("src/app.module.ts"));
    }

    #[test]
    fn test_discover_lib_directory() {
        let temp_directory = TempDir::new().unwrap();
        let base = temp_directory.path();

        create_module_file(base, "lib/app.module.ts", true);

        let result = discover_root_module(base).unwrap();
        assert!(result.ends_with("lib/app.module.ts"));
    }

    #[test]
    fn test_discover_current_directory() {
        let temp_directory = TempDir::new().unwrap();
        let base = temp_directory.path();

        create_module_file(base, "app.module.ts", true);

        let result = discover_root_module(base).unwrap();
        assert!(result.ends_with("app.module.ts"));
    }

    #[test]
    fn test_discover_not_found() {
        let temp_directory = TempDir::new().unwrap();
        let base = temp_directory.path();

        create_module_file(base, "src/app.module.ts", false);

        let result = discover_root_module(base);
        assert!(result.is_err());
    }

    #[test]
    fn test_find_trpc_module_near_entry_point() {
        let temp_directory = TempDir::new().unwrap();
        let base = temp_directory.path();

        create_module_file(base, "src/main.ts", false);
        create_module_file(base, "src/app.module.ts", true);

        let entry_point = base.join("src/main.ts");
        let result = find_trpc_module_near(&entry_point);
        assert!(result.is_some());
        assert!(result.unwrap().ends_with("src/app.module.ts"));
    }
}

#![allow(clippy::unwrap_used, clippy::expect_used)]

use insta::assert_snapshot;
use nestjs_trpc::{
    extract_trpc_options, resolve_transformer_import, run_generation, TransformerInfo, TsParser,
};
use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;

fn fixtures_directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn run_generation_on_fixture(fixture_name: &str) -> String {
    let fixture_path = fixtures_directory().join(fixture_name);

    let temporary_directory = TempDir::new().expect("Failed to create temp directory");
    let output_path = temporary_directory.path();

    run_generation(&fixture_path, output_path, "**/*.router.ts", None, false)
        .expect("Generation failed");

    let server_file = output_path.join("server.ts");
    let content = fs::read_to_string(&server_file).expect("Failed to read generated server.ts");

    // Normalize absolute paths to make snapshots portable across machines
    normalize_paths(&content)
}

fn normalize_paths(content: &str) -> String {
    use regex::Regex;

    let fixtures_dir = fixtures_directory()
        .canonicalize()
        .expect("Failed to canonicalize fixtures directory");
    let fixtures_str = fixtures_dir.to_string_lossy();

    // Replace absolute fixture paths with a placeholder
    let content = content.replace(&*fixtures_str, "<FIXTURES>");

    // Strip the relative path prefix (../../../..) before <FIXTURES> to make snapshots
    // portable across platforms with different temp directory depths
    let relative_path_pattern = Regex::new(r"(\.\./?)+<FIXTURES>").expect("Invalid regex pattern");
    relative_path_pattern
        .replace_all(&content, "<FIXTURES>")
        .to_string()
}

#[test]
fn snapshot_simple_router() {
    let output = run_generation_on_fixture("valid/simple-router");
    assert_snapshot!("simple_router", output);
}

#[test]
fn snapshot_nested_routers() {
    let output = run_generation_on_fixture("nested");
    assert_snapshot!("nested_routers", output);
}

#[test]
fn snapshot_middleware_router() {
    let output = run_generation_on_fixture("middleware");
    assert_snapshot!("middleware_router", output);
}

#[test]
fn snapshot_complex_router() {
    let output = run_generation_on_fixture("complex");
    assert_snapshot!("complex_router", output);
}

#[test]
fn snapshot_enum_literals() {
    let output = run_generation_on_fixture("enum-literals");
    assert_snapshot!("enum_literals", output);
}

#[test]
fn snapshot_subscription() {
    let output = run_generation_on_fixture("subscription");
    assert_snapshot!("subscription", output);
}

#[test]
fn snapshot_output_inference() {
    let output = run_generation_on_fixture("output-inference");
    assert_snapshot!("output_inference", output);
}

#[test]
fn non_exported_router_falls_back_to_any() {
    let output = run_generation_on_fixture("non-exported-router");

    assert!(
        output.contains(".query(async () => \"PLACEHOLDER_DO_NOT_REMOVE\" as any)"),
        "Non-exported routers cannot be imported by name, so output inference must fall back to `any`:\n{output}"
    );
    assert!(
        !output.contains("import type"),
        "Non-exported routers must not produce a router type import:\n{output}"
    );
    assert!(
        !output.contains("ReturnType"),
        "Non-exported routers must not emit a ReturnType inference:\n{output}"
    );
}

#[test]
fn snapshot_nested_mounts() {
    let output = run_generation_on_fixture("nested-mounts");
    assert_snapshot!("nested_mounts", output);
}

#[test]
fn nested_mount_removed_from_its_router_disappears_from_the_output() {
    let project = TempDir::new().expect("Failed to create temp directory");
    copy_directory(&fixtures_directory().join("nested-mounts"), project.path());
    let admin_router = project.path().join("src/admin.router.ts");
    let output_path = project.path().join("generated");

    let generate = || {
        run_generation(project.path(), &output_path, "**/*.router.ts", None, false)
            .expect("Generation failed");
        fs::read_to_string(output_path.join("server.ts")).expect("Failed to read server.ts")
    };

    assert!(generate().contains("paid: t.router("));

    let source = fs::read_to_string(&admin_router).unwrap();
    fs::write(
        &admin_router,
        source.replace(", nested: { paid: PaidUsersProcedures }", ""),
    )
    .unwrap();

    let output = generate();
    assert!(!output.contains("paid: t.router("));
    assert!(output.contains("users: t.router("));
}

#[test]
fn nested_mounts_resolve_local_renamed_and_exact_alias_imports() {
    let project = TempDir::new().expect("Failed to create temp directory");
    let write = |name: &str, content: &str| fs::write(project.path().join(name), content).unwrap();
    write(
        "tsconfig.json",
        r##"{ "compilerOptions": { "paths": { "#billing": ["./billing.procedures"] } } }"##,
    );
    write(
        "users.procedures.ts",
        "import { Query } from 'nestjs-trpc';\nexport class UsersProcedures {\n  @Query()\n  list() {\n    return [];\n  }\n}\n",
    );
    write(
        "billing.procedures.ts",
        "import { Query } from 'nestjs-trpc';\nexport class BillingProcedures {\n  @Query()\n  total() {\n    return 0;\n  }\n}\n",
    );
    write(
        "admin.router.ts",
        "import { Query, Router } from 'nestjs-trpc';\nimport { UsersProcedures as Users } from './users.procedures';\nimport { BillingProcedures } from '#billing';\n\nclass AuditProcedures {\n  @Query()\n  log() {\n    return [];\n  }\n}\n\n@Router({ alias: 'admin', nested: { users: Users, billing: BillingProcedures, audit: AuditProcedures } })\nexport class AdminRouter {}\n",
    );

    let output_path = project.path().join("generated");
    run_generation(project.path(), &output_path, "**/*.router.ts", None, false)
        .expect("Generation failed");
    let output = fs::read_to_string(output_path.join("server.ts")).unwrap();

    for mount in [
        "users: t.router({\n      list:",
        "billing: t.router({\n      total:",
        "audit: t.router({\n      log:",
    ] {
        assert!(output.contains(mount), "missing {mount:?} in:\n{output}");
    }
}

#[test]
fn nested_mount_of_an_unresolvable_class_names_its_path() {
    let project = TempDir::new().expect("Failed to create temp directory");
    fs::write(
        project.path().join("admin.router.ts"),
        "import { Router } from 'nestjs-trpc';\nimport { UsersProcedures } from 'users-package';\n\n@Router({ alias: 'admin', nested: { users: UsersProcedures } })\nexport class AdminRouter {}\n",
    )
    .unwrap();

    let error = run_generation(
        project.path(),
        &project.path().join("generated"),
        "**/*.router.ts",
        None,
        false,
    )
    .unwrap_err();

    assert!(error
        .to_string()
        .contains("Could not find the class UsersProcedures mounted at \"admin.users\""));
}

#[test]
fn nested_map_the_cli_cannot_read_fails_generation_with_the_expression() {
    for (nested, expression) in [
        ("mounts", "mounts"),
        ("{ users: mounts.users }", "mounts.users"),
        ("{ ...mounts }", "...mounts"),
        (
            "{ users: { procedures: UsersProcedures, nested: mounts } }",
            "mounts",
        ),
    ] {
        let project = TempDir::new().expect("Failed to create temp directory");
        fs::write(
            project.path().join("admin.router.ts"),
            format!(
                "import {{ Router }} from 'nestjs-trpc';\nimport {{ UsersProcedures }} from './users';\n\nconst mounts = {{ users: UsersProcedures }};\n\n@Router({{ alias: 'admin', nested: {nested} }})\nexport class AdminRouter {{}}\n"
            ),
        )
        .unwrap();

        let error = run_generation(
            project.path(),
            &project.path().join("generated"),
            "**/*.router.ts",
            None,
            false,
        )
        .unwrap_err()
        .to_string();

        assert!(error.contains("admin.router.ts"), "{error}");
        assert!(
            error.contains(&format!("AdminRouter uses `{expression}`")),
            "{error}"
        );
    }
}

fn copy_directory(source: &std::path::Path, target: &std::path::Path) {
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let destination = target.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            fs::create_dir_all(&destination).unwrap();
            copy_directory(&entry.path(), &destination);
        } else {
            fs::copy(entry.path(), destination).unwrap();
        }
    }
}

#[test]
fn snapshot_path_aliases() {
    let output = run_generation_on_fixture("path-aliases");
    assert_snapshot!("path_aliases", output);
}

#[test]
fn snapshot_external_imports() {
    let output = run_generation_on_fixture("external-imports");
    assert_snapshot!("external_imports", output);
}

#[test]
fn snapshot_merged_alias() {
    let output = run_generation_on_fixture("merged-alias");
    assert_snapshot!("merged_alias", output);
}

#[test]
fn snapshot_with_default_transformer() {
    let fixture_path = fixtures_directory().join("valid/simple-router");

    let temporary_directory = TempDir::new().expect("Failed to create temp directory");
    let output_path = temporary_directory.path();

    let transformer = TransformerInfo {
        package_name: "superjson".to_string(),
        import_name: "superjson".to_string(),
        is_default_import: true,
    };

    run_generation(
        &fixture_path,
        output_path,
        "**/*.router.ts",
        Some(&transformer),
        false,
    )
    .expect("Generation failed");

    let server_file = output_path.join("server.ts");
    let content = fs::read_to_string(&server_file).expect("Failed to read generated server.ts");
    let normalized = normalize_paths(&content);

    assert_snapshot!("with_default_transformer", normalized);
}

#[test]
fn snapshot_with_named_transformer() {
    let fixture_path = fixtures_directory().join("valid/simple-router");

    let temporary_directory = TempDir::new().expect("Failed to create temp directory");
    let output_path = temporary_directory.path();

    let transformer = TransformerInfo {
        package_name: "custom-transformer".to_string(),
        import_name: "myTransformer".to_string(),
        is_default_import: false,
    };

    run_generation(
        &fixture_path,
        output_path,
        "**/*.router.ts",
        Some(&transformer),
        false,
    )
    .expect("Generation failed");

    let server_file = output_path.join("server.ts");
    let content = fs::read_to_string(&server_file).expect("Failed to read generated server.ts");
    let normalized = normalize_paths(&content);

    assert_snapshot!("with_named_transformer", normalized);
}

// ========================================================================
// Full pipeline e2e: module parsing -> transformer extraction -> generation
// ========================================================================

fn extract_transformer_from_fixture_module(fixture_name: &str) -> Option<TransformerInfo> {
    let module_path = fixtures_directory()
        .join(fixture_name)
        .join("app.module.ts");
    let parser = TsParser::new();
    let parsed = parser.parse_file(&module_path).ok()?;
    let options = extract_trpc_options(&parsed)?;
    let identifier = options.transformer_identifier?;
    resolve_transformer_import(&parsed, &identifier)
}

fn run_generation_with_module_transformer(fixture_name: &str) -> String {
    let fixture_path = fixtures_directory().join(fixture_name);
    let temporary_directory = TempDir::new().expect("Failed to create temp directory");
    let output_path = temporary_directory.path();

    let transformer = extract_transformer_from_fixture_module(fixture_name);

    run_generation(
        &fixture_path,
        output_path,
        "**/*.router.ts",
        transformer.as_ref(),
        false,
    )
    .expect("Generation failed");

    let server_file = output_path.join("server.ts");
    let content = fs::read_to_string(&server_file).expect("Failed to read generated server.ts");
    normalize_paths(&content)
}

#[test]
fn snapshot_transformer_from_library() {
    let output = run_generation_with_module_transformer("transformer-library");
    assert_snapshot!("transformer_from_library", output);
}

#[test]
fn snapshot_transformer_from_local_file() {
    let output = run_generation_with_module_transformer("transformer-local");
    assert_snapshot!("transformer_from_local_file", output);
}

#[test]
fn transformer_extraction_from_library_module() {
    let transformer = extract_transformer_from_fixture_module("transformer-library");
    assert!(transformer.is_some(), "Should resolve library transformer");

    let info = transformer.unwrap();
    assert_eq!(info.package_name, "superjson");
    assert_eq!(info.import_name, "superjson");
    assert!(info.is_default_import);
}

#[test]
fn transformer_extraction_from_local_module() {
    let transformer = extract_transformer_from_fixture_module("transformer-local");
    assert!(transformer.is_some(), "Should resolve local transformer");

    let info = transformer.unwrap();
    assert_eq!(info.package_name, "./my-transformer");
    assert_eq!(info.import_name, "customTransformer");
    assert!(!info.is_default_import);
}

#[test]
fn inline_transformer_not_importable_falls_back_to_none() {
    let temp_directory = TempDir::new().expect("Failed to create temp directory");
    let module_path = temp_directory.path().join("app.module.ts");

    fs::write(
        &module_path,
        r"
        import { Module } from '@nestjs/common';
        import { TRPCModule } from 'nestjs-trpc';

        const inlineTransformer = {
            serialize: (v: any) => JSON.stringify(v),
            deserialize: (v: string) => JSON.parse(v),
        };

        @Module({
            imports: [
                TRPCModule.forRoot({
                    autoSchemaFile: './src/@generated',
                    transformer: inlineTransformer,
                }),
            ],
        })
        export class AppModule {}
    ",
    )
    .unwrap();

    let parser = TsParser::new();
    let parsed = parser.parse_file(&module_path).expect("Failed to parse");
    let options = extract_trpc_options(&parsed).expect("Should extract options");

    assert_eq!(
        options.transformer_identifier,
        Some("inlineTransformer".to_string()),
        "Should extract the identifier even if not imported"
    );

    let transformer = resolve_transformer_import(&parsed, "inlineTransformer");
    assert!(
        transformer.is_none(),
        "In-file transformer has no import declaration, should return None"
    );
}

#[test]
fn generation_without_transformer_has_plain_create() {
    let output = run_generation_on_fixture("valid/simple-router");
    assert!(
        output.contains("const t = initTRPC.create();"),
        "Without transformer, should use plain initTRPC.create()"
    );
    assert!(
        !output.contains("transformer"),
        "Without transformer, output should not mention 'transformer'"
    );
}

fn generation_error_for_fixture(fixture_name: &str) -> (String, bool) {
    let fixture_path = fixtures_directory().join(fixture_name);
    let temporary_directory = TempDir::new().expect("Failed to create temp directory");
    let output_path = temporary_directory.path();

    let error = run_generation(&fixture_path, output_path, "**/*.router.ts", None, false)
        .expect_err("Generation should fail");

    let server_file_written = output_path.join("server.ts").exists();
    (format!("{error:#}"), server_file_written)
}

fn is_imported(output: &str, name: &str) -> bool {
    let imported_name =
        regex::Regex::new(&format!(r"^import \{{[^}}]*\b{name}\b")).expect("Invalid regex pattern");
    output.lines().any(|line| imported_name.is_match(line))
}

#[test]
fn snapshot_function_parsers() {
    let output = run_generation_on_fixture("function-parsers");
    assert_snapshot!("function_parsers", output);
}

#[test]
fn function_parsers_are_copied_and_imported() {
    let output = run_generation_on_fixture("function-parsers");

    assert!(output.contains(".input(syncParse(itemInputSchema))"));
    assert!(output.contains(".input(parseId)"));
    assert!(output.contains(".input(looseParse)"));
    assert!(output.contains(".output(syncParseArrow(itemSchema))"));
    assert!(output.contains(".input(strictParse(z.object({ name: z.string() })))"));
    for name in [
        "syncParse",
        "syncParseArrow",
        "strictParse",
        "looseParse",
        "itemInputSchema",
    ] {
        assert!(
            is_imported(&output, name),
            "'{name}' should be imported:\n{output}"
        );
    }
}

#[test]
fn local_arrow_function_parser_fails_generation() {
    let (message, server_file_written) = generation_error_for_fixture("invalid/local-arrow-parser");

    assert!(message.contains("'localParser'"), "{message}");
    assert!(message.contains("export"), "{message}");
    assert!(!server_file_written, "No server.ts should be written");
}

#[test]
fn local_function_declaration_parser_fails_generation() {
    let (message, server_file_written) =
        generation_error_for_fixture("invalid/local-function-parser");

    assert!(message.contains("'localParser'"), "{message}");
    assert!(message.contains("export"), "{message}");
    assert!(!server_file_written, "No server.ts should be written");
}

#[test]
fn local_function_parser_shadowing_another_files_export_fails_generation() {
    let (message, server_file_written) = generation_error_for_fixture("invalid/shadowed-parser");

    assert!(message.contains("'localParser'"), "{message}");
    assert!(!server_file_written, "No server.ts should be written");
}

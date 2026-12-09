#![allow(clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use nestjs_trpc::{run_generation, TsParser};
use tempfile::TempDir;

fn project(files: &[(&str, &str)]) -> TempDir {
    let project = TempDir::new().expect("Create generation fixture");
    for (path, source) in files {
        let path = project.path().join(path);
        fs::create_dir_all(path.parent().expect("Fixture parent"))
            .expect("Create fixture directory");
        fs::write(path, source).expect("Write fixture source");
    }
    project
}

fn cli(project: &Path, subcommand: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_nestjs-trpc"));
    command.current_dir(project).args([
        subcommand,
        "--entrypoint",
        "app.module.ts",
        "--output",
        "generated",
    ]);
    command
}

fn generate(project: &Path) -> String {
    let output = cli(project, "generate").output().expect("Run generation");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    fs::read_to_string(project.join("generated/server.ts")).expect("Read generated router")
}

#[test]
fn cli_follows_module_registrations_and_removes_unmounted_routes() {
    let project = project(&[
        (
            "tsconfig.json",
            r#"{"compilerOptions":{"paths":{"@routes/*":["./routes/*"],"@feature":["./feature"]}}}"#,
        ),
        (
            "app.module.ts",
            r"
            import { Module } from '@nestjs/common';
            import { Composite } from '@routes/index';
            import { FeatureModule } from '@feature';
            import { Extension } from './extension.router';
                const providers = [Composite, Extension];
                @Module({ imports: [FeatureModule], providers })
            export class AppModule {}
        ",
        ),
        (
            "routes/index.ts",
            "export { Root as Composite } from './root.router';",
        ),
        (
            "routes/root.router.ts",
            r"
            import { Router } from 'nestjs-trpc';
            import * as feature from '@feature';
            const nested = {
                teams: { users: { procedures: feature.Mounted, nested: { premium: feature.Premium } } },
            } as const;
            const alias = 'admin';
            const options = { alias, nested };
            @Router(options)
            export class Root {}
        ",
        ),
        (
            "feature/index.ts",
            r"
            export { FeatureModule } from './feature.module';
            export { Standalone as Mounted, Premium } from './providers';
        ",
        ),
        (
            "feature/feature.module.ts",
            r"
            import { Module } from '@nestjs/common';
            import { Standalone, Premium } from './providers';
            @Module({ providers: [Standalone, Premium] })
            export class FeatureModule {}
        ",
        ),
        (
            "feature/providers.ts",
            r"
            import { Router, Query } from 'nestjs-trpc';
            @Router({ alias: 'standalone' })
            export class Standalone {
                @Query() list() { return ['user']; }
            }
            export class Premium {
                @Query() upgrade() { return true; }
            }
        ",
        ),
        (
            "extension.router.ts",
            r"
            import { Router, Query } from 'nestjs-trpc';
            @Router({ alias: 'admin', nested: { teams: { audit: {} } } })
            export class Extension {
                @Query() health() { return true; }
            }
        ",
        ),
        (
            "unregistered.router.ts",
            r"
            import { Router } from 'nestjs-trpc';
            @Router() export class Unregistered {}
        ",
        ),
    ]);
    let initial = generate(project.path());
    for fragment in [
        "admin: t.router",
        "teams: t.router",
        "users: t.router",
        "premium: t.router",
        "audit: t.router",
        "standalone: t.router",
        "health: publicProcedure",
        "upgrade: publicProcedure",
        "Awaited<ReturnType<Standalone[\"list\"]>>",
    ] {
        assert!(
            initial.contains(fragment),
            "{fragment} missing from {initial}"
        );
    }
    assert_eq!(initial.matches("teams: t.router").count(), 1);
    assert_eq!(initial.matches("list: publicProcedure").count(), 2);
    assert!(!initial.contains("unregistered: t.router"), "{initial}");

    fs::write(
        project.path().join("routes/root.router.ts"),
        r"
        import { Router } from 'nestjs-trpc';
        @Router({ alias: 'admin' }) export class Root {}
    ",
    )
    .expect("Remove mount");
    let unmounted = generate(project.path());
    assert!(!unmounted.contains("users: t.router"), "{unmounted}");
    assert!(!unmounted.contains("premium: t.router"), "{unmounted}");
    assert!(unmounted.contains("standalone: t.router"), "{unmounted}");
    assert_eq!(unmounted.matches("list: publicProcedure").count(), 1);

    fs::write(
        project.path().join("app.module.ts"),
        r"
        import { Module } from '@nestjs/common';
        @Module({}) export class AppModule {}
    ",
    )
    .expect("Remove router registrations");
    let empty = generate(project.path());
    assert!(empty.contains("const appRouter = t.router({});"), "{empty}");
}

#[test]
fn dynamic_router_options_report_an_error() {
    let project = project(&[(
        "root.router.ts",
        r"
        import { Router } from 'nestjs-trpc';
        import { options } from './options';
        @Router({ ...options }) export class Root {}
    ",
    )]);
    let output = project.path().join("server.ts");
    let error = run_generation(project.path(), &output, "**/*.router.ts", None, false)
        .expect_err("Dynamic options cannot be statically inspected");
    assert!(error
        .to_string()
        .contains("Expected static @Router options for 'Root'"));
    assert!(!output.exists());
}

#[test]
fn cli_preserves_use_existing_router_paths() {
    let project = project(&[(
        "app.module.ts",
        r"
        import { Module } from '@nestjs/common';
        import { Query, Router } from 'nestjs-trpc';
        @Router() class Unreachable { @Query() hidden() { return true; } }
        @Module({ providers: [Unreachable] }) class UnusedModule {}
        @Router() class Accounts { @Query() get() { return true; } }
        @Router({ alias: 'status' }) class Status { @Query() health() { return true; } }
        @Router() class Reports { @Query() list() { return []; } }
        @Module({
            providers: [
                Accounts, Status,
                { provide: 'accountAlias', useExisting: Accounts },
                { provide: 'Accounts', useExisting: Accounts },
                { provide: 'statusAlias', useExisting: Status },
                { provide: 'reportsToken', useClass: Reports },
            ],
        })
        export class AppModule {}
        ",
    )]);
    let generated = generate(project.path());
    assert!(generated.contains("accounts: t.router"), "{generated}");
    assert!(generated.contains("accountAlias: t.router"), "{generated}");
    assert!(generated.contains("status: t.router"), "{generated}");
    assert!(generated.contains("reports: t.router"), "{generated}");
    assert_eq!(generated.matches("get: publicProcedure").count(), 2);
    assert_eq!(generated.matches("health: publicProcedure").count(), 1);
    assert!(!generated.contains("statusAlias: t.router"), "{generated}");
    assert!(!generated.contains("reportsToken: t.router"), "{generated}");
    assert!(!generated.contains("unreachable: t.router"), "{generated}");
}

fn wait_for_output(output: &Path, fragment: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if fs::read_to_string(output).is_ok_and(|source| source.contains(fragment)) {
            return true;
        }
        thread::sleep(Duration::from_millis(25));
    }
    false
}

#[test]
fn watch_regenerates_when_provider_and_module_sources_change() {
    let app = r"
        import { Module } from '@nestjs/common';
        import { Router } from 'nestjs-trpc';
        import { Actions } from './actions';
        @Router({ alias: 'api', nested: { actions: Actions } }) class Root {}
        @Module({ providers: [Root, Actions] }) export class AppModule {}
    ";
    let project = project(&[
        ("app.module.ts", app),
        (
            "actions.ts",
            r"
            import { Query } from 'nestjs-trpc';
            export class Actions {
                @Query() before() { return true; }
            }
        ",
        ),
    ]);
    let mut watcher = cli(project.path(), "watch")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("Start watch");
    let output = project.path().join("generated/server.ts");
    let check_updates = || -> std::io::Result<bool> {
        if !wait_for_output(&output, "before: publicProcedure") {
            return Ok(false);
        }
        fs::write(
            project.path().join("actions.ts"),
            r"
            import { Query } from 'nestjs-trpc';
            export class Actions {
                @Query() after() { return 'updated'; }
            }
        ",
        )?;
        if !wait_for_output(&output, "after: publicProcedure") {
            return Ok(false);
        }
        fs::write(
            project.path().join("app.module.ts"),
            r"
            import { Module } from '@nestjs/common';
            @Module({}) export class AppModule {}
        ",
        )?;
        Ok(wait_for_output(&output, "const appRouter = t.router({});"))
    };
    let updated = check_updates();
    let _ = watcher.kill();
    watcher.wait().expect("Reap watch process");
    assert!(
        updated.expect("Update watched files"),
        "{}",
        fs::read_to_string(&output).unwrap_or_default()
    );
}

#[test]
fn nested_procedures_keep_their_own_schema_and_router_type_bindings() {
    let project = project(&[
        (
            "root.router.ts",
            r"
            import { Router } from 'nestjs-trpc';
            import { Actions as First } from './first';
            import { Actions as Second } from './second';
            import { Hidden } from './third';
            @Router({ alias: 'admin-tools', nested: {
                'event-log': { First, Second, Hidden },
                repeated: First,
            } })
            export class Root {}
        ",
        ),
        (
            "first.ts",
            r"
            import { Query } from 'nestjs-trpc';
            import { firstSchema as shape } from './schemas';
            export class Actions {
                @Query({ input: shape })
                execute() { return 'ok'; }
            }
        ",
        ),
        (
            "second.ts",
            r"
            import { Query } from 'nestjs-trpc';
            import { z } from 'zod';
            export const shape = z.number();
            export class Actions {
                @Query({ input: z.object({ shape, label: z.literal('shape') }) })
                execute() { return 42; }
            }
        ",
        ),
        (
            "third.ts",
            r"
            import { Query } from 'nestjs-trpc';
            import { z } from 'zod';
            import parser from './schema-entry';
            import * as fields from './schemas';
            const shape = z.boolean();
            export class Hidden {
                @Query({ input: shape })
                execute() { return true; }
                @Query({ input: parser, output: fields.firstSchema })
                check() {}
            }
        ",
        ),
        (
            "schemas.ts",
            r"
            import { z } from 'zod';
            export const firstSchema = z.string();
        ",
        ),
        (
            "schema-entry.ts",
            "export { firstSchema as default } from './schemas';",
        ),
    ]);

    let output = project.path().join("server.ts");
    run_generation(project.path(), &output, "**/*.router.ts", None, false)
        .expect("Generate nested router");
    let source = fs::read_to_string(&output).expect("Read generated nested router");
    TsParser::new()
        .parse_file(&output)
        .expect("Generated TypeScript parses");

    assert!(source.contains("adminTools: t.router({"));
    assert!(source.contains("\"event-log\": t.router({"));
    assert!(source.contains("import { firstSchema as shape } from \"./schemas\";"));
    assert!(source.contains("import { shape as shape_2 } from \"./second\";"));
    assert!(source.contains(".input(z.object({ shape: shape_2, label: z.literal('shape') }))"));
    assert!(source.contains(".input(z.boolean())"));
    assert!(source.contains(r#"import { default as parser } from "./schema-entry";"#));
    assert!(source.contains(r#"import * as fields from "./schemas";"#));
    assert!(source.contains(".output(fields.firstSchema)"));
    assert_eq!(
        source
            .matches("import type { Actions } from \"./first\";")
            .count(),
        1
    );
    assert_eq!(
        source
            .matches("Awaited<ReturnType<Actions[\"execute\"]>>")
            .count(),
        2
    );
    assert!(source.contains("import type { Actions as Actions_2 } from \"./second\";"));
    assert!(source.contains("Awaited<ReturnType<Actions_2[\"execute\"]>>"));
}

#[test]
fn collision_diagnostics_name_the_full_nested_path() {
    let mounts = [
        (
            "{ procedures: Actions, nested: { execute: {} } }",
            "a procedure and a child router",
        ),
        ("Actions", "multiple procedures"),
    ];
    for (mount, reason) in mounts {
        let router = format!(
            r"
            import {{ Router, Query }} from 'nestjs-trpc';
            class Actions {{ @Query() execute() {{ return true; }} }}
            @Router({{ alias: 'api', nested: {{ users: {{ admin: {mount} }} }} }})
            export class Root {{}}
            @Router({{ alias: 'API', nested: {{ users: {{ admin: Actions }} }} }})
            export class Extension {{}}
        "
        );
        let project = project(&[("root.router.ts", &router)]);
        let output = project.path().join("server.ts");
        let error = run_generation(project.path(), &output, "**/*.router.ts", None, false)
            .expect_err("Route paths collide");
        let message = error.to_string();
        assert!(message.contains("api.users.admin.execute"), "{message}");
        assert!(message.contains(reason), "{message}");
        assert!(!output.exists());
    }
}

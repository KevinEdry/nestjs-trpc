use super::class::{class_decorator, classes, decorator_options, object_value};
use super::ParsedFile;
use std::path::PathBuf;
use swc_ecma_ast::{Expr, Lit};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouterExportKind {
    Named,
    Default,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouterInfo {
    pub class_name: String,
    pub alias: Option<String>,
    pub file_path: PathBuf,
    pub export_kind: RouterExportKind,
}

#[derive(Debug, Clone, Default)]
pub struct RouterParser;

impl RouterParser {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    #[must_use]
    pub fn extract_routers(&self, parsed_file: &ParsedFile) -> Vec<RouterInfo> {
        classes(parsed_file)
            .filter_map(|class| {
                let decorator = class_decorator(class.body, "Router")?;
                Some(RouterInfo {
                    class_name: class.name.to_string(),
                    alias: router_alias(decorator),
                    file_path: parsed_file.file_path.clone(),
                    export_kind: class.export_kind,
                })
            })
            .collect()
    }
}

pub(crate) fn router_alias(decorator: &Expr) -> Option<String> {
    router_alias_value(object_value(decorator_options(decorator)?, "alias")?)
}

pub(crate) fn router_alias_value(expression: &Expr) -> Option<String> {
    match expression {
        Expr::Lit(Lit::Str(alias)) => Some(alias.value.to_string_lossy().into_owned()),
        Expr::Tpl(template) if template.exprs.is_empty() && template.quasis.len() == 1 => {
            Some(template.quasis[0].raw.to_string())
        }
        _ => None,
    }
}

#[must_use]
pub fn extract_routers(parsed_file: &ParsedFile) -> Vec<RouterInfo> {
    RouterParser::new().extract_routers(parsed_file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::TsParser;
    use std::fs;
    use tempfile::TempDir;

    fn create_temp_file(content: &str) -> (TempDir, PathBuf) {
        let temp_dir = TempDir::new().expect("Failed to create temp dir");
        let file_path = temp_dir.path().join("test.router.ts");
        fs::write(&file_path, content).expect("Failed to write test file");
        (temp_dir, file_path)
    }

    fn parse_and_extract(source: &str) -> Vec<RouterInfo> {
        let (_temp, path) = create_temp_file(source);
        let parser = TsParser::new();
        let parsed = parser.parse_file(&path).expect("Failed to parse");
        RouterParser::new().extract_routers(&parsed)
    }

    #[test]
    fn test_router_parser_creation() {
        let parser = RouterParser::new();
        assert_eq!(std::mem::size_of_val(&parser), 0);
    }

    #[test]
    fn test_router_parser_default() {
        let parser = RouterParser;
        assert_eq!(std::mem::size_of_val(&parser), 0);
    }

    #[test]
    fn test_extract_router_with_alias() {
        let source = r"
            function Router(opts?: { alias?: string }): ClassDecorator {
                return (target) => target;
            }

            @Router({ alias: 'users' })
            export class UserRouter {
                constructor() {}
            }
        ";

        let routers = parse_and_extract(source);

        assert_eq!(routers.len(), 1);
        assert_eq!(routers[0].class_name, "UserRouter");
        assert_eq!(routers[0].alias, Some("users".to_string()));
    }

    #[test]
    fn test_extract_router_without_alias() {
        let source = r"
            function Router(opts?: { alias?: string }): ClassDecorator {
                return (target) => target;
            }

            @Router()
            export class UserRouter {
                constructor() {}
            }
        ";

        let routers = parse_and_extract(source);

        assert_eq!(routers.len(), 1);
        assert_eq!(routers[0].class_name, "UserRouter");
        assert_eq!(routers[0].alias, None);
        assert_eq!(routers[0].export_kind, RouterExportKind::Named);
    }

    #[test]
    fn test_extract_router_no_parentheses() {
        let source = r"
            function Router(target: any): any {
                return target;
            }

            @Router
            export class UserRouter {
                constructor() {}
            }
        ";

        let routers = parse_and_extract(source);

        assert_eq!(routers.len(), 1);
        assert_eq!(routers[0].class_name, "UserRouter");
        assert_eq!(routers[0].alias, None);
    }

    #[test]
    fn test_extract_router_non_exported() {
        let source = r"
            function Router(opts?: { alias?: string }): ClassDecorator {
                return (target) => target;
            }

            @Router({ alias: 'internal' })
            class InternalRouter {
                constructor() {}
            }
        ";

        let routers = parse_and_extract(source);

        assert_eq!(routers.len(), 1);
        assert_eq!(routers[0].class_name, "InternalRouter");
        assert_eq!(routers[0].alias, Some("internal".to_string()));
        assert_eq!(routers[0].export_kind, RouterExportKind::None);
    }

    #[test]
    fn test_extract_multiple_routers() {
        let source = r"
            function Router(opts?: { alias?: string }): ClassDecorator {
                return (target) => target;
            }

            @Router({ alias: 'users' })
            export class UserRouter {}

            @Router({ alias: 'posts' })
            export class PostRouter {}

            @Router()
            export class CommentRouter {}
        ";

        let routers = parse_and_extract(source);

        assert_eq!(routers.len(), 3);

        let user_router = routers.iter().find(|r| r.class_name == "UserRouter");
        assert!(user_router.is_some());
        assert_eq!(user_router.unwrap().alias, Some("users".to_string()));

        let post_router = routers.iter().find(|r| r.class_name == "PostRouter");
        assert!(post_router.is_some());
        assert_eq!(post_router.unwrap().alias, Some("posts".to_string()));

        let comment_router = routers.iter().find(|r| r.class_name == "CommentRouter");
        assert!(comment_router.is_some());
        assert_eq!(comment_router.unwrap().alias, None);
    }

    #[test]
    fn test_ignore_non_router_decorators() {
        let source = r"
            function Injectable(): ClassDecorator {
                return (target) => target;
            }

            function Controller(path: string): ClassDecorator {
                return (target) => target;
            }

            @Injectable()
            @Controller('/users')
            export class UserController {}
        ";

        let routers = parse_and_extract(source);

        assert_eq!(routers.len(), 0);
    }

    #[test]
    fn test_no_routers_in_file() {
        let source = r"
            export class PlainClass {
                constructor() {}
            }

            export const value = 42;

            export function helper() {}
        ";

        let routers = parse_and_extract(source);

        assert_eq!(routers.len(), 0);
    }

    #[test]
    fn test_router_with_other_decorators() {
        let source = r"
            function Router(opts?: { alias?: string }): ClassDecorator {
                return (target) => target;
            }

            function Injectable(): ClassDecorator {
                return (target) => target;
            }

            @Injectable()
            @Router({ alias: 'users' })
            export class UserRouter {}
        ";

        let routers = parse_and_extract(source);

        assert_eq!(routers.len(), 1);
        assert_eq!(routers[0].class_name, "UserRouter");
        assert_eq!(routers[0].alias, Some("users".to_string()));
    }

    #[test]
    fn test_router_with_empty_object() {
        let source = r"
            function Router(opts?: { alias?: string }): ClassDecorator {
                return (target) => target;
            }

            @Router({})
            export class UserRouter {}
        ";

        let routers = parse_and_extract(source);

        assert_eq!(routers.len(), 1);
        assert_eq!(routers[0].class_name, "UserRouter");
        assert_eq!(routers[0].alias, None);
    }

    #[test]
    fn test_router_with_string_key() {
        let source = r"
            function Router(opts?: { alias?: string }): ClassDecorator {
                return (target) => target;
            }

            @Router({ 'alias': 'quoted' })
            export class UserRouter {}
        ";

        let routers = parse_and_extract(source);

        assert_eq!(routers.len(), 1);
        assert_eq!(routers[0].alias, Some("quoted".to_string()));
    }

    #[test]
    fn test_extract_routers_convenience_function() {
        let source = r"
            function Router(opts?: { alias?: string }): ClassDecorator {
                return (target) => target;
            }

            @Router({ alias: 'test' })
            export class TestRouter {}
        ";

        let (_temp, path) = create_temp_file(source);
        let parser = TsParser::new();
        let parsed = parser.parse_file(&path).expect("Failed to parse");

        let routers = extract_routers(&parsed);

        assert_eq!(routers.len(), 1);
        assert_eq!(routers[0].class_name, "TestRouter");
    }

    #[test]
    fn test_router_info_equality() {
        let info1 = RouterInfo {
            class_name: "Test".to_string(),
            alias: Some("test".to_string()),
            file_path: PathBuf::from("test.ts"),
            export_kind: RouterExportKind::Named,
        };
        let info2 = RouterInfo {
            class_name: "Test".to_string(),
            alias: Some("test".to_string()),
            file_path: PathBuf::from("test.ts"),
            export_kind: RouterExportKind::Named,
        };
        assert_eq!(info1, info2);
    }

    #[test]
    fn test_router_info_clone() {
        let info = RouterInfo {
            class_name: "Test".to_string(),
            alias: Some("test".to_string()),
            file_path: PathBuf::from("test.ts"),
            export_kind: RouterExportKind::Named,
        };
        let cloned = info.clone();
        assert_eq!(info, cloned);
    }

    #[test]
    fn test_router_info_debug() {
        let info = RouterInfo {
            class_name: "Test".to_string(),
            alias: Some("test".to_string()),
            file_path: PathBuf::from("test.ts"),
            export_kind: RouterExportKind::Named,
        };
        let debug_str = format!("{info:?}");
        assert!(debug_str.contains("Test"));
        assert!(debug_str.contains("test"));
    }

    #[test]
    fn test_complex_router_file() {
        let source = r"
            import { Inject } from '@nestjs/common';
            import { Router, Query, Mutation } from 'nestjs-trpc';
            import { z } from 'zod';

            @Router({ alias: 'users' })
            export class UserRouter {
                constructor(
                    @Inject('UserService') private readonly userService: any
                ) {}

                @Query({
                    input: z.object({ userId: z.string() }),
                    output: z.object({ name: z.string() }),
                })
                async getUserById(userId: string): Promise<any> {
                    return this.userService.getUser(userId);
                }

                @Mutation({
                    input: z.object({ name: z.string() }),
                })
                async createUser(input: any): Promise<any> {
                    return this.userService.createUser(input);
                }
            }
        ";

        let routers = parse_and_extract(source);

        assert_eq!(routers.len(), 1);
        assert_eq!(routers[0].class_name, "UserRouter");
        assert_eq!(routers[0].alias, Some("users".to_string()));
    }

    #[test]
    fn test_router_with_other_properties() {
        let source = r"
            function Router(opts?: { alias?: string; version?: number }): ClassDecorator {
                return (target) => target;
            }

            @Router({ alias: 'users', version: 2 })
            export class UserRouter {}
        ";

        let routers = parse_and_extract(source);

        assert_eq!(routers.len(), 1);
        assert_eq!(routers[0].alias, Some("users".to_string()));
    }

    #[test]
    fn test_export_default_class_with_router() {
        let source = r"
            function Router(opts?: { alias?: string }): ClassDecorator {
                return (target) => target;
            }

            @Router({ alias: 'default' })
            export default class DefaultRouter {}
        ";

        let routers = parse_and_extract(source);

        assert_eq!(routers.len(), 1);
        assert_eq!(routers[0].class_name, "DefaultRouter");
        assert_eq!(routers[0].alias, Some("default".to_string()));
        assert_eq!(routers[0].export_kind, RouterExportKind::Default);
    }
}

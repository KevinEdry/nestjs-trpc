use super::module_paths::ModulePaths;
use crate::parser::class::{classes, ClassDefinition};
use crate::parser::imports::barrel::{
    find_export_with_resolver, get_module_export_name, BarrelExportMatch,
};
use crate::{ParsedFile, ParserError, RouterExportKind, TsParser};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use swc_ecma_ast::{
    Decl, ExportSpecifier, Expr, ImportSpecifier, ModuleDecl, ModuleItem, Stmt, VarDeclKind,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct ClassLocation {
    pub file_path: PathBuf,
    pub name: String,
}

impl ClassLocation {
    pub fn new(file: &ParsedFile, class: &ClassDefinition<'_>) -> Self {
        Self {
            file_path: file.file_path.clone(),
            name: class.name.to_string(),
        }
    }
}

pub(super) struct SourceFiles<'a> {
    parser: &'a TsParser,
    files: BTreeMap<PathBuf, Rc<ParsedFile>>,
    module_paths: ModulePaths,
}

impl<'a> SourceFiles<'a> {
    pub fn new(parser: &'a TsParser, directory: Option<&Path>) -> Self {
        Self {
            parser,
            files: BTreeMap::new(),
            module_paths: ModulePaths::from_directory(directory),
        }
    }

    pub fn load(&mut self, path: &Path) -> Result<Rc<ParsedFile>, ParserError> {
        let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        if let Some(file) = self.files.get(&path) {
            return Ok(Rc::clone(file));
        }
        let file = Rc::new(self.parser.parse_file(&path)?);
        self.files.insert(path, Rc::clone(&file));
        Ok(file)
    }

    pub fn into_parsed_files(self) -> Vec<ParsedFile> {
        self.files
            .into_values()
            .map(|file| Rc::try_unwrap(file).unwrap_or_else(|file| (*file).clone()))
            .collect()
    }

    pub fn resolve_class(
        &mut self,
        file: &ParsedFile,
        expression: &Expr,
    ) -> Result<Option<ClassLocation>, ParserError> {
        let mut visited = HashSet::new();
        let expression = unwrap_expression(expression);
        if let Some(identifier) = expression.as_ident() {
            return self.resolve_local(file, &identifier.sym, &mut visited);
        }
        let Some((namespace, property)) = namespace_binding(expression) else {
            return Ok(None);
        };
        self.resolve_import(file, namespace, Some(property), &mut visited)
    }

    fn resolve_local(
        &mut self,
        file: &ParsedFile,
        name: &str,
        visited: &mut HashSet<(PathBuf, String)>,
    ) -> Result<Option<ClassLocation>, ParserError> {
        if let Some(class) = classes(file).find(|class| class.name == name) {
            return Ok(Some(ClassLocation::new(file, &class)));
        }
        self.resolve_import(file, name, None, visited)
    }

    fn resolve_import(
        &mut self,
        file: &ParsedFile,
        local_name: &str,
        member: Option<&str>,
        visited: &mut HashSet<(PathBuf, String)>,
    ) -> Result<Option<ClassLocation>, ParserError> {
        let Some((specifier, imported_name)) = import_binding(file, local_name, member) else {
            return Ok(None);
        };
        let Some(directory) = file.file_path.parent() else {
            return Ok(None);
        };
        let Some(path) = self.module_paths.resolve(directory, &specifier) else {
            return Ok(None);
        };
        self.resolve_export(&path, &imported_name, visited)
    }

    fn resolve_export(
        &mut self,
        path: &Path,
        name: &str,
        visited: &mut HashSet<(PathBuf, String)>,
    ) -> Result<Option<ClassLocation>, ParserError> {
        let file = self.load(path)?;
        if !visited.insert((file.file_path.clone(), name.to_string())) {
            return Ok(None);
        }
        if let Some(class) = classes(&file).find(|class| is_exported_as(class, name)) {
            return Ok(Some(ClassLocation::new(&file, &class)));
        }
        if let Some(local_name) = local_export_name(&file, name) {
            return self.resolve_local(&file, &local_name, visited);
        }
        self.resolve_reexport(&file, name, visited)
    }

    fn resolve_reexport(
        &mut self,
        file: &ParsedFile,
        name: &str,
        visited: &mut HashSet<(PathBuf, String)>,
    ) -> Result<Option<ClassLocation>, ParserError> {
        let Some(directory) = file.file_path.parent() else {
            return Ok(None);
        };
        let resolve = |specifier: &str| self.module_paths.resolve(directory, specifier);
        let mut star_exports = Vec::new();
        let named_export = file
            .module
            .body
            .iter()
            .map(|item| find_export_with_resolver(item, name, resolve))
            .find_map(|export| record_export(export, &mut star_exports));
        if let Some(export) = named_export {
            return self.resolve_export(&export.source_path, &export.original_name, visited);
        }
        if name == "default" {
            return Ok(None);
        }
        self.resolve_star_exports(star_exports, name, visited)
    }

    fn resolve_star_exports(
        &mut self,
        paths: Vec<PathBuf>,
        name: &str,
        visited: &mut HashSet<(PathBuf, String)>,
    ) -> Result<Option<ClassLocation>, ParserError> {
        paths
            .into_iter()
            .find_map(|path| self.resolve_export(&path, name, visited).transpose())
            .transpose()
    }

    pub fn is_external_import(&self, file: &ParsedFile, reference: &Expr) -> bool {
        let reference = unwrap_expression(reference);
        let (name, member) = match reference.as_ident() {
            Some(identifier) => (identifier.sym.as_ref(), None),
            None => match namespace_binding(reference) {
                Some((namespace, member)) => (namespace, Some(member)),
                None => return false,
            },
        };
        import_binding(file, name, member)
            .is_some_and(|(specifier, _)| self.module_paths.is_external(&specifier))
    }
}

fn namespace_binding(expression: &Expr) -> Option<(&str, &str)> {
    let member = expression.as_member()?;
    Some((
        member.obj.as_ident()?.sym.as_ref(),
        member.prop.as_ident()?.sym.as_ref(),
    ))
}

fn record_export(
    export: BarrelExportMatch,
    star_exports: &mut Vec<PathBuf>,
) -> Option<crate::parser::imports::barrel::BarrelExport> {
    match export {
        BarrelExportMatch::Named(export) => Some(export),
        BarrelExportMatch::Star(export) => {
            star_exports.push(export.source_path);
            None
        }
        BarrelExportMatch::None => None,
    }
}

fn import_binding(
    file: &ParsedFile,
    local_name: &str,
    member: Option<&str>,
) -> Option<(String, String)> {
    file.module.body.iter().find_map(|item| {
        let ModuleItem::ModuleDecl(ModuleDecl::Import(import)) = item else {
            return None;
        };
        let specifier = import.src.value.to_string_lossy();
        if import.type_only {
            return None;
        }
        let imported_name = import
            .specifiers
            .iter()
            .find_map(|import| imported_name(import, local_name, member))?;
        Some((specifier.into_owned(), imported_name))
    })
}

fn imported_name(
    import: &ImportSpecifier,
    local_name: &str,
    member: Option<&str>,
) -> Option<String> {
    if import.local().sym != local_name {
        return None;
    }
    match (import, member) {
        (ImportSpecifier::Named(named), None) if !named.is_type_only => Some(
            named
                .imported
                .as_ref()
                .map_or_else(|| local_name.to_string(), get_module_export_name),
        ),
        (ImportSpecifier::Default(_), None) => Some("default".to_string()),
        (ImportSpecifier::Namespace(_), Some(member)) => Some(member.to_string()),
        _ => None,
    }
}

fn is_exported_as(class: &ClassDefinition<'_>, name: &str) -> bool {
    match class.export_kind {
        RouterExportKind::Named => class.name == name,
        RouterExportKind::Default => name == "default",
        RouterExportKind::None => false,
    }
}

pub(super) fn local_export_name(file: &ParsedFile, name: &str) -> Option<String> {
    file.module.body.iter().find_map(|item| {
        if let ModuleItem::ModuleDecl(ModuleDecl::ExportDefaultExpr(export)) = item {
            return (name == "default")
                .then(|| export.expr.as_ident())
                .flatten()
                .map(|identifier| identifier.sym.to_string());
        }
        let ModuleItem::ModuleDecl(ModuleDecl::ExportNamed(export)) = item else {
            return None;
        };
        if export.src.is_some() || export.type_only {
            return None;
        }
        export
            .specifiers
            .iter()
            .find_map(|specifier| named_local_export(specifier, name))
    })
}

fn named_local_export(specifier: &ExportSpecifier, name: &str) -> Option<String> {
    let ExportSpecifier::Named(specifier) = specifier else {
        return None;
    };
    let original_name = get_module_export_name(&specifier.orig);
    let export_name = specifier.exported.as_ref().map(get_module_export_name);
    (!specifier.is_type_only && export_name.as_deref().unwrap_or(&original_name) == name)
        .then_some(original_name)
}

pub(super) fn local_const_initializer<'a>(file: &'a ParsedFile, name: &str) -> Option<&'a Expr> {
    file.module
        .body
        .iter()
        .filter_map(|item| match item {
            ModuleItem::Stmt(Stmt::Decl(Decl::Var(variables))) => Some(variables),
            ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(export)) => export.decl.as_var(),
            _ => None,
        })
        .filter(|variables| variables.kind == VarDeclKind::Const)
        .flat_map(|variables| &variables.decls)
        .find_map(|declaration| {
            let identifier = declaration.name.as_ident()?;
            (identifier.id.sym == name)
                .then_some(declaration.init.as_deref())
                .flatten()
        })
}

pub(super) fn unwrap_expression(mut expression: &Expr) -> &Expr {
    loop {
        expression = match expression {
            Expr::Paren(parenthesized) => &parenthesized.expr,
            Expr::TsAs(assertion) => &assertion.expr,
            Expr::TsSatisfies(assertion) => &assertion.expr,
            Expr::TsConstAssertion(assertion) => &assertion.expr,
            _ => return expression,
        };
    }
}

use super::{ParsedFile, RouterExportKind};
use swc_ecma_ast::{
    Class, Decl, DefaultDecl, ExportDecl, Expr, Lit, ModuleDecl, ModuleItem, ObjectLit, Prop,
    PropName, PropOrSpread, Stmt,
};

pub struct ClassDefinition<'a> {
    pub name: &'a str,
    pub body: &'a Class,
    pub export_kind: RouterExportKind,
}

pub fn classes(file: &ParsedFile) -> impl Iterator<Item = ClassDefinition<'_>> {
    file.module.body.iter().filter_map(|item| match item {
        ModuleItem::Stmt(Stmt::Decl(Decl::Class(declaration))) => Some(ClassDefinition {
            name: &declaration.ident.sym,
            body: &declaration.class,
            export_kind: RouterExportKind::None,
        }),
        ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(ExportDecl {
            decl: Decl::Class(declaration),
            ..
        })) => Some(ClassDefinition {
            name: &declaration.ident.sym,
            body: &declaration.class,
            export_kind: RouterExportKind::Named,
        }),
        ModuleItem::ModuleDecl(ModuleDecl::ExportDefaultDecl(export)) => {
            let DefaultDecl::Class(declaration) = &export.decl else {
                return None;
            };
            Some(ClassDefinition {
                name: declaration
                    .ident
                    .as_ref()
                    .map_or("default", |name| &name.sym),
                body: &declaration.class,
                export_kind: RouterExportKind::Default,
            })
        }
        _ => None,
    })
}

pub fn class_decorator<'a>(class: &'a Class, name: &str) -> Option<&'a Expr> {
    class.decorators.iter().find_map(|decorator| {
        let expression = &*decorator.expr;
        let identifier = match expression {
            Expr::Ident(identifier) => Some(identifier),
            Expr::Call(call) => call.callee.as_expr()?.as_ident(),
            _ => None,
        }?;
        (identifier.sym == name).then_some(expression)
    })
}

pub fn decorator_options(expression: &Expr) -> Option<&ObjectLit> {
    let Expr::Call(call) = expression else {
        return None;
    };
    call.args.first()?.expr.as_object()
}

pub fn object_value<'a>(object: &'a ObjectLit, name: &str) -> Option<&'a Expr> {
    object.props.iter().rev().find_map(|property| {
        let PropOrSpread::Prop(property) = property else {
            return None;
        };
        let Prop::KeyValue(property) = &**property else {
            return None;
        };
        (property_name(&property.key)? == name).then_some(&*property.value)
    })
}

pub fn property_name(property: &PropName) -> Option<String> {
    match property {
        PropName::Ident(identifier) => Some(identifier.sym.to_string()),
        PropName::Str(string) => Some(string.value.to_string_lossy().into_owned()),
        PropName::Num(number) => Some(number.value.to_string()),
        PropName::Computed(key) => match &*key.expr {
            Expr::Lit(Lit::Str(string)) => Some(string.value.to_string_lossy().into_owned()),
            Expr::Lit(Lit::Num(number)) => Some(number.value.to_string()),
            _ => None,
        },
        PropName::BigInt(_) => None,
    }
}

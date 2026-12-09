use super::app::{RegisteredName, RegisteredRoot};
use super::router_options::{
    expanded_procedures, group_entry, is_undefined, named_entry, router_options, static_alias,
    static_object,
};
use super::sources::{local_export_name, ClassLocation, SourceFiles};
use crate::generator::router_key;
use crate::parser::class::{class_decorator, classes};
use crate::{
    extract_procedures_from_class, DecoratorParser, OutputInference, ParsedFile, RouterExportKind,
    RouterMetadata,
};
use anyhow::{bail, Context, Result};
use std::collections::{HashMap, HashSet};
use swc_common::Span;
use swc_ecma_ast::{Expr, ObjectLit};

pub(super) fn expand_roots(
    sources: SourceFiles<'_>,
    roots: &[RegisteredRoot],
    mount_counts: Option<HashMap<ClassLocation, usize>>,
) -> Result<(Vec<RouterMetadata>, Vec<ParsedFile>)> {
    let mut discovery = RouterDiscovery {
        sources,
        class_metadata: HashMap::new(),
        routers: Vec::new(),
        mount_counts,
        active_maps: HashSet::new(),
    };
    let direct: HashSet<_> = roots.iter().filter_map(super::direct_location).collect();
    for root in roots {
        discovery.add_root(root, direct.contains(&root.location))?;
    }
    Ok((discovery.routers, discovery.sources.into_parsed_files()))
}

struct RouterDiscovery<'a> {
    sources: SourceFiles<'a>,
    class_metadata: HashMap<ClassLocation, RouterMetadata>,
    routers: Vec<RouterMetadata>,
    mount_counts: Option<HashMap<ClassLocation, usize>>,
    active_maps: HashSet<Span>,
}

impl RouterDiscovery<'_> {
    fn add_root(&mut self, root: &RegisteredRoot, has_direct_root: bool) -> Result<()> {
        let location = &root.location;
        let file = self.sources.load(&location.file_path)?;
        let class = classes(&file)
            .find(|class| class.name == location.name)
            .context("Could not find router class in its defining file")?;
        let Some(decorator) = class_decorator(class.body, "Router") else {
            return Ok(());
        };
        let mut metadata = self.class_metadata(location)?;
        let options = router_options(decorator, &file, &metadata.name)?;
        metadata.alias = options.and_then(|options| static_alias(&file, options));
        if !apply_registered_name(&mut metadata, &root.name, has_direct_root) {
            return Ok(());
        }
        let root_alias = metadata
            .alias
            .clone()
            .unwrap_or_else(|| metadata.name.clone());
        self.routers.push(metadata);
        let Some(nested) = options.and_then(|options| named_entry(options, "nested")) else {
            return Ok(());
        };
        self.add_nested_map(&file, &root_alias, &mut Vec::new(), &nested)
    }

    fn add_nested_map(
        &mut self,
        file: &ParsedFile,
        root_key: &str,
        path: &mut Vec<String>,
        expression: &Expr,
    ) -> Result<()> {
        if is_undefined(expression) {
            return Ok(());
        }
        let map = static_object(file, expression).with_context(|| {
            format!(
                "Expected a nested router map at '{}' in '{}'",
                path_display(root_key, path),
                file.file_path.display()
            )
        })?;
        self.add_groups(file, root_key, path, map)
    }

    fn add_groups(
        &mut self,
        file: &ParsedFile,
        root_key: &str,
        path: &mut Vec<String>,
        map: &ObjectLit,
    ) -> Result<()> {
        anyhow::ensure!(
            self.active_maps.insert(map.span),
            "Circular nested router map at '{}'",
            path_display(root_key, path)
        );
        for property in &map.props {
            let (key, value) =
                group_entry(property).ok_or_else(|| invalid_group_entry(root_key, path))?;
            path.push(key);
            let result = self.add_node(file, root_key, path, &value);
            path.pop();
            result?;
        }
        self.active_maps.remove(&map.span);
        Ok(())
    }

    fn add_node(
        &mut self,
        file: &ParsedFile,
        root_key: &str,
        path: &mut Vec<String>,
        expression: &Expr,
    ) -> Result<()> {
        let key = path.last().context("Missing nested router key")?;
        if key.is_empty() || key.contains('.') || matches!(key.as_str(), "then" | "call" | "apply")
        {
            bail!(
                "Invalid nested router key at '{}'",
                path_display(root_key, path)
            );
        }
        let Some(map) = static_object(file, expression) else {
            return self.mount_class(file, root_key, path, expression);
        };
        anyhow::ensure!(
            map.props
                .iter()
                .all(|property| group_entry(property).is_some()),
            invalid_group_entry(root_key, path)
        );
        if let Some(procedures) = expanded_procedures(map) {
            self.mount_class(file, root_key, path, &procedures)?;
            return self.add_expanded_children(file, root_key, path, map);
        }
        if map.props.is_empty() {
            self.routers.push(RouterMetadata {
                name: root_key.to_string(),
                alias: None,
                file_path: file.file_path.clone(),
                mount_path: path.clone(),
                procedures: Vec::new(),
            });
        }
        self.add_groups(file, root_key, path, map)
    }

    fn add_expanded_children(
        &mut self,
        file: &ParsedFile,
        root_key: &str,
        path: &mut Vec<String>,
        map: &ObjectLit,
    ) -> Result<()> {
        let Some(children) = named_entry(map, "nested") else {
            return Ok(());
        };
        self.add_nested_map(file, root_key, path, &children)
    }

    fn mount_class(
        &mut self,
        file: &ParsedFile,
        root_key: &str,
        path: &[String],
        expression: &Expr,
    ) -> Result<()> {
        let location = self
            .sources
            .resolve_class(file, expression)?
            .with_context(|| {
                format!(
                    "Could not resolve procedure class '{}' for nested router '{}' in '{}'",
                    file.get_source_text(swc_common::Spanned::span(expression)),
                    path_display(root_key, path),
                    file.file_path.display(),
                )
            })?;
        self.validate_mount(&location, root_key, path)?;
        let mut metadata = self.class_metadata(&location)?;
        metadata.alias = Some(root_key.to_string());
        metadata.mount_path = path.to_vec();
        self.routers.push(metadata);
        Ok(())
    }

    fn validate_mount(
        &self,
        location: &ClassLocation,
        root_key: &str,
        path: &[String],
    ) -> Result<()> {
        let Some(counts) = &self.mount_counts else {
            return Ok(());
        };
        match counts.get(location).copied().unwrap_or(0) {
            1 => Ok(()),
            0 => bail!("Procedure class '{}' for nested router '{}' is missing a Nest provider registration", location.name, path_display(root_key, path)),
            _ => bail!("Procedure class '{}' for nested router '{}' is registered in multiple Nest modules", location.name, path_display(root_key, path)),
        }
    }

    fn class_metadata(&mut self, location: &ClassLocation) -> Result<RouterMetadata> {
        if let Some(metadata) = self.class_metadata.get(location) {
            return Ok(metadata.clone());
        }
        let file = self.sources.load(&location.file_path)?;
        let class = classes(&file)
            .find(|class| class.name == location.name)
            .context("Could not find procedure class in its defining file")?;
        let mut procedures =
            extract_procedures_from_class(&file, class.name, &DecoratorParser::new());
        let named_export = class.export_kind == RouterExportKind::Named
            || local_export_name(&file, class.name).as_deref() == Some(class.name);
        for procedure in procedures
            .iter_mut()
            .filter(|procedure| named_export && procedure.output_schema.is_none())
        {
            procedure.output_inference = Some(OutputInference {
                router_class_name: class.name.to_string(),
                router_file_path: file.file_path.clone(),
            });
        }
        let metadata = RouterMetadata {
            name: class.name.to_string(),
            alias: None,
            file_path: file.file_path.clone(),
            mount_path: Vec::new(),
            procedures,
        };
        self.class_metadata
            .insert(location.clone(), metadata.clone());
        Ok(metadata)
    }
}

fn apply_registered_name(
    metadata: &mut RouterMetadata,
    name: &RegisteredName,
    has_direct_root: bool,
) -> bool {
    let RegisteredName::Alias(token_name) = name else {
        return true;
    };
    let Some(alias) = metadata.alias.as_ref().or(token_name.as_ref()) else {
        return false;
    };
    let direct_key = router_key(&metadata.name, metadata.alias.as_deref());
    if has_direct_root && router_key(alias, None) == direct_key {
        return false;
    }
    metadata.alias = Some(alias.clone());
    true
}

fn invalid_group_entry(root_key: &str, path: &[String]) -> anyhow::Error {
    anyhow::anyhow!(
        "Expected a static nested router key at '{}'",
        path_display(root_key, path)
    )
}

fn path_display(root_key: &str, path: &[String]) -> String {
    let root_key = router_key(root_key, None);
    std::iter::once(root_key.as_str())
        .chain(path.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join(".")
}

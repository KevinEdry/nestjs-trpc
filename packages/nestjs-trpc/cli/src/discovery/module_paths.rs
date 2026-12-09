use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::parser::imports::module_path::resolve_module_path;
use crate::tsconfig::resolve_compiler_options;

#[derive(Default)]
pub(super) struct ModulePaths {
    paths: Map<String, Value>,
    config_directory: PathBuf,
    base_url: Option<PathBuf>,
}

impl ModulePaths {
    pub(super) fn from_directory(directory: Option<&Path>) -> Self {
        let Some(directory) = directory.and_then(|directory| {
            directory
                .ancestors()
                .find(|parent| parent.join("tsconfig.json").is_file())
        }) else {
            return Self::default();
        };
        let Some(mut options) = resolve_compiler_options(directory) else {
            return Self::default();
        };
        let paths = options
            .remove("paths")
            .and_then(|paths| paths.as_object().cloned())
            .unwrap_or_default();
        let base_url = options
            .get("baseUrl")
            .and_then(Value::as_str)
            .map(|base| directory.join(base));
        Self {
            paths,
            config_directory: directory.to_path_buf(),
            base_url,
        }
    }

    pub(super) fn resolve(&self, directory: &Path, specifier: &str) -> Option<PathBuf> {
        if Self::is_relative(specifier) {
            return resolve_module_path(directory, specifier);
        }
        self.resolve_alias(specifier)
            .or_else(|| resolve_module_path(self.base_url.as_deref()?, specifier))
    }

    pub(super) fn is_external(&self, specifier: &str) -> bool {
        !Self::is_relative(specifier) && self.alias(specifier).is_none()
    }

    fn is_relative(specifier: &str) -> bool {
        specifier.starts_with('.') || Path::new(specifier).is_absolute()
    }

    fn resolve_alias(&self, specifier: &str) -> Option<PathBuf> {
        let (substitution, targets) = self.alias(specifier)?;
        let alias_base = self.base_url.as_deref().unwrap_or(&self.config_directory);
        targets
            .as_array()?
            .iter()
            .filter_map(Value::as_str)
            .find_map(|target| resolve_module_path(alias_base, &target.replace('*', substitution)))
    }

    fn alias<'a>(&'a self, specifier: &'a str) -> Option<(&'a str, &'a Value)> {
        if let Some(targets) = self.paths.get(specifier) {
            return Some(("", targets));
        }
        self.paths
            .iter()
            .filter_map(|(pattern, targets)| {
                let (prefix, suffix) = pattern.split_once('*')?;
                let substitution = specifier.strip_prefix(prefix)?.strip_suffix(suffix)?;
                Some((prefix.len(), substitution, targets))
            })
            .max_by_key(|(prefix_length, _, _)| *prefix_length)
            .map(|(_, substitution, targets)| (substitution, targets))
    }
}

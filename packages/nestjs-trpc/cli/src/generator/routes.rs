use std::collections::{HashMap, HashSet};

use crate::{GeneratorError, ProcedureMetadata, RouterMetadata};

#[derive(Default)]
pub(super) struct RouteTree<'a> {
    pub(super) entries: Vec<(String, Route<'a>)>,
    groups: HashMap<String, usize>,
}

pub(super) enum Route<'a> {
    Group(RouteTree<'a>),
    Procedure(&'a ProcedureMetadata),
}

impl<'a> RouteTree<'a> {
    pub(super) fn new(routers: &'a [RouterMetadata]) -> Self {
        let mut tree = Self::default();
        for router in routers {
            let key = router_key(&router.name, router.alias.as_deref());
            let group = router
                .mount_path
                .iter()
                .fold(tree.group(&key), |group, segment| group.group(segment));
            group.entries.extend(
                router
                    .procedures
                    .iter()
                    .map(|procedure| (procedure.name.clone(), Route::Procedure(procedure))),
            );
        }
        tree
    }

    fn group(&mut self, key: &str) -> &mut Self {
        let index = *self.groups.entry(key.to_owned()).or_insert_with(|| {
            let index = self.entries.len();
            self.entries
                .push((key.to_owned(), Route::Group(Self::default())));
            index
        });
        let Route::Group(group) = &mut self.entries[index].1 else {
            unreachable!();
        };
        group
    }

    pub(super) fn validate(&self) -> Result<(), GeneratorError> {
        validate_entries(self, &mut Vec::new())
    }
}

fn validate_entries<'tree>(
    tree: &'tree RouteTree<'_>,
    prefix: &mut Vec<&'tree str>,
) -> Result<(), GeneratorError> {
    let mut procedures = HashSet::new();
    for (key, route) in &tree.entries {
        prefix.push(key);
        if let Route::Group(group) = route {
            validate_entries(group, prefix)?;
        } else if tree.groups.contains_key(key) {
            return Err(GeneratorError::RouteCollision {
                path: prefix.join("."),
                reason: "a procedure and a child router use this path",
            });
        } else if !procedures.insert(key) {
            return Err(GeneratorError::RouteCollision {
                path: prefix.join("."),
                reason: "multiple procedures use this path",
            });
        }
        prefix.pop();
    }
    Ok(())
}

pub fn router_key(name: &str, alias: Option<&str>) -> String {
    to_camel_case(alias.unwrap_or(name))
}

pub(super) fn to_camel_case(name: &str) -> String {
    let name = deburr(name);
    let mut result = String::new();
    let mut characters = name.chars();
    let mut previous: Option<char> = None;
    while let Some(current) = characters.next() {
        if let Some(suffix) = ordinal_suffix(current, characters.as_str()) {
            result.push(current);
            result.push_str(suffix);
            characters.next();
            characters.next();
            previous = Some(current);
            continue;
        }
        if matches!(current, '\u{2700}'..='\u{27bf}' | '\u{10000}'..='\u{10ffff}' | '\u{200d}' | '\u{fe0f}')
        {
            result.push(current);
            previous = None;
            continue;
        }
        if !current.is_alphanumeric() {
            previous = None;
            continue;
        }
        let new_word = previous.map_or(true, |previous| {
            let starts_acronym_suffix = current.is_uppercase()
                && (previous.is_lowercase()
                    || characters.clone().next().is_some_and(char::is_lowercase));
            starts_acronym_suffix || previous.is_ascii_digit() != current.is_ascii_digit()
        });
        if new_word && !result.is_empty() {
            result.extend(current.to_uppercase());
        } else {
            result.extend(current.to_lowercase());
        }
        previous = Some(current);
    }
    result
}

// Lodash keeps an ordinal with its number when the suffix ends at a word boundary.
fn ordinal_suffix(last_digit: char, rest: &str) -> Option<&'static str> {
    let suffix = match last_digit {
        '1' => "st",
        '2' => "nd",
        '3' => "rd",
        '0' | '4'..='9' => "th",
        _ => return None,
    };
    let (candidate, tail) = (rest.get(..2)?, rest.get(2..)?);
    let uppercase = candidate.as_bytes()[0].is_ascii_uppercase();
    if candidate != suffix && candidate != suffix.to_ascii_uppercase() {
        return None;
    }
    let boundary = tail.chars().next().map_or(true, |next| {
        !next.is_ascii_alphanumeric()
            || (next.is_ascii_alphabetic() && next.is_uppercase() != uppercase)
    });
    boundary.then_some(suffix)
}

// Match the runtime's lodash deburr for Latin-1 and Latin Extended-A. Other scripts
// retain their spelling. These ligatures and stroked letters have no NFKD base letter.
fn deburr(name: &str) -> String {
    use icu_normalizer::DecomposingNormalizer;

    let mut output = String::with_capacity(name.len());
    let normalizer = DecomposingNormalizer::new_nfkd();
    for ch in name.chars() {
        match ch {
            '\''
            | '’'
            | '\u{0300}'..='\u{036f}'
            | '\u{20d0}'..='\u{20ff}'
            | '\u{fe20}'..='\u{fe2f}' => {}
            'Æ' => output.push_str("Ae"),
            'æ' => output.push_str("ae"),
            'Œ' => output.push_str("Oe"),
            'œ' => output.push_str("oe"),
            'Þ' => output.push_str("Th"),
            'þ' => output.push_str("th"),
            'ß' => output.push_str("ss"),
            'Ð' | 'Đ' => output.push('D'),
            'ð' | 'đ' => output.push('d'),
            'Ø' => output.push('O'),
            'ø' => output.push('o'),
            'Ł' | 'Ŀ' => output.push('L'),
            'ł' | 'ŀ' => output.push('l'),
            'Ħ' => output.push('H'),
            'ħ' => output.push('h'),
            'ı' => output.push('i'),
            'ĸ' => output.push('k'),
            'Ŋ' => output.push('N'),
            'ŋ' | 'ŉ' => output.push('n'),
            'Ŧ' => output.push('T'),
            'ŧ' => output.push('t'),
            '×' | '÷' => output.push(ch),
            '\u{00c0}'..='\u{017f}' => output.extend(
                normalizer
                    .normalize_iter(std::iter::once(ch))
                    .filter(char::is_ascii_alphabetic),
            ),
            _ => output.push(ch),
        }
    }
    output
}

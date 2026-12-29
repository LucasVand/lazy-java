use std::{collections::HashSet, sync::LazyLock};

use regex::Regex;

use crate::build::graph::package::Package;

static FQN_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[a-z][a-z0-9_]*(?:\.[a-zA-Z_$][a-zA-Z0-9_$]*)+").unwrap());

pub(super) fn extract_fqn_dependencies(
    contents: &str,
    imports: &HashSet<Package>,
) -> HashSet<Package> {
    let code = strip_comments_and_literals(contents);
    let code: String = code
        .lines()
        .map(|line| {
            let trimmed = line.trim_start();
            if trimmed.starts_with("import ")
                || trimmed.starts_with("import\t")
                || trimmed.starts_with("package ")
                || trimmed.starts_with("package\t")
            {
                ""
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n");

    let mut dependencies = HashSet::new();
    for mat in FQN_REGEX.find_iter(&code) {
        if code[..mat.start()]
            .chars()
            .next_back()
            .is_some_and(|c| is_java_identifier_char(c) || c == '.')
        {
            continue;
        }

        let segments: Vec<&str> = mat.as_str().split('.').collect();
        let first_uppercase = segments
            .iter()
            .enumerate()
            .skip(1)
            .find_map(|(index, segment)| {
                segment
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_uppercase())
                    .then_some(index)
            });

        let mut insert_prefix = |index: usize| {
            let dependency = Package::from_string(segments[..=index].join("."), false);
            if !is_covered_by_import(&dependency, imports) {
                dependencies.insert(dependency);
            }
        };

        if let Some(index) = first_uppercase {
            insert_prefix(index);
        } else {
            // Fully lowercase chains can still name packages and classes
            // (Java allows lowercase class names). Add every prefix and let
            // graph resolution match it against actual project packages.
            for index in 1..segments.len() {
                insert_prefix(index);
            }
        }
    }
    dependencies
}

fn is_covered_by_import(dependency: &Package, imports: &HashSet<Package>) -> bool {
    imports.iter().any(|import| {
        let mut import_path = import.clone();
        if import_path.is_static() {
            import_path.remove_static();
        }
        import_path == *dependency
            || (import_path.is_wildcard() && import_path.includes(dependency))
            || import_path.starts_with(dependency)
    })
}

fn is_java_identifier_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '$'
}

/// Replace comments and string/char literals with spaces (preserving newlines)
/// so fully-qualified-name detection only sees executable Java code.
fn strip_comments_and_literals(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut stripped = String::with_capacity(source.len());
    let mut i = 0;

    let push_blank = |out: &mut String, c: char| {
        if c == '\n' {
            out.push('\n');
        } else {
            out.push(' ');
        }
    };

    while i < chars.len() {
        let c = chars[i];
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            stripped.push_str("  ");
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                stripped.push(' ');
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            stripped.push_str("  ");
            i += 2;
            while i < chars.len() {
                if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                    stripped.push_str("  ");
                    i += 2;
                    break;
                }
                push_blank(&mut stripped, chars[i]);
                i += 1;
            }
            continue;
        }
        if c == '"' {
            if i + 2 < chars.len() && chars[i + 1] == '"' && chars[i + 2] == '"' {
                stripped.push_str("   ");
                i += 3;
                while i < chars.len() {
                    if chars[i] == '"'
                        && i + 2 < chars.len()
                        && chars[i + 1] == '"'
                        && chars[i + 2] == '"'
                    {
                        stripped.push_str("   ");
                        i += 3;
                        break;
                    }
                    push_blank(&mut stripped, chars[i]);
                    i += 1;
                }
                continue;
            }
            stripped.push(' ');
            i += 1;
            let mut escaped = false;
            while i < chars.len() {
                let n = chars[i];
                i += 1;
                if escaped {
                    escaped = false;
                    push_blank(&mut stripped, n);
                } else if n == '\\' {
                    escaped = true;
                    stripped.push(' ');
                } else if n == '"' {
                    stripped.push(' ');
                    break;
                } else {
                    push_blank(&mut stripped, n);
                }
            }
            continue;
        }
        if c == '\'' {
            stripped.push(' ');
            i += 1;
            let mut escaped = false;
            while i < chars.len() {
                let n = chars[i];
                i += 1;
                if escaped {
                    escaped = false;
                    push_blank(&mut stripped, n);
                } else if n == '\\' {
                    escaped = true;
                    stripped.push(' ');
                } else if n == '\'' {
                    stripped.push(' ');
                    break;
                } else {
                    push_blank(&mut stripped, n);
                }
            }
            continue;
        }
        stripped.push(c);
        i += 1;
    }
    stripped
}

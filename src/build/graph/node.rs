use std::{
    collections::HashSet,
    ffi::OsStr,
    fs::Metadata,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

use globset::GlobSet;

use crate::{FQN_REGEX, IMPORT_REGEX, PACKAGE_REGEX, build::graph::package::Package, utils::fs};

#[derive(Debug)]
pub struct NodeFile {
    pub name: String,
    pub package: Package,
    pub path: PathBuf,
    pub dependencies: HashSet<Package>,
    pub meta: Metadata,
}

#[derive(Debug)]
pub enum Node {
    File(NodeFile),
    Directory {
        name: String,
        files: Vec<Node>,
        package: Package,
    },
}

impl Node {
    pub fn from_path(path: &Path, excluded: &GlobSet) -> Result<Node, io::Error> {
        if path.is_dir() {
            let Some(p) = path.file_name() else {
                return Err(io::Error::new(ErrorKind::Other, "No name"));
            };
            let mut files = Vec::new();
            for dir in fs::read_dir(&path)? {
                let dir = dir?;
                let dir_path = dir.path();
                let ex = excluded.is_match(&dir_path) || excluded.is_match(dir.file_name());
                let is_java = dir_path.extension() == Some(OsStr::new("java")) || dir_path.is_dir();

                if !ex && is_java {
                    files.push(Node::from_path(&dir_path, excluded)?);
                }
            }
            let package =
                if let Some(Node::File(file)) = files.iter().find(|f| matches!(f, Node::File(_))) {
                    let mut p = file.package.clone();
                    p.pop();
                    p.join("*")
                } else {
                    Package::empty()
                };

            // resolving the interpackage dependencies
            // ISSUE: this should become more comprehensive but to ensure its the same as before
            // this is how it is for now
            let list: HashSet<Package> = files
                .iter()
                .filter_map(|f| match f {
                    Node::File(file) => Some(file.package.clone()),
                    Node::Directory { .. } => None,
                })
                .collect();

            for file in files.iter_mut() {
                match file {
                    Node::Directory { .. } => continue,
                    Node::File(file) => {
                        file.dependencies.extend(list.clone());
                        file.dependencies.remove(&file.package);
                    }
                }
            }

            Ok(Node::Directory {
                name: p.to_string_lossy().to_string(),
                files: files,
                package,
            })
        } else {
            let Some(file_name) = path.file_name() else {
                return Err(io::Error::new(ErrorKind::Other, "No name"));
            };
            let Some(stem) = path.file_stem() else {
                return Err(io::Error::new(ErrorKind::Other, "No stem"));
            };

            let meta = path.metadata()?;
            let contents = fs::read_to_string(&path)?;

            let package_str = if let Some(p) = PACKAGE_REGEX.captures(&contents)
                && let Some(name) = p.name("package")
            {
                name.as_str()
            } else {
                ""
            };

            let imports: HashSet<Package> = IMPORT_REGEX
                .captures_iter(&contents)
                .filter_map(|cap| {
                    if let Some(import) = cap.name("import") {
                        let stat = cap.name("static");
                        let package = Package::from_string(import.as_str(), stat.is_some());

                        return Some(package);
                    }
                    None
                })
                .collect();

            let mut dependencies = imports.clone();
            for dependency in extract_fqn_dependencies(&contents) {
                if !is_covered_by_import(&dependency, &imports) {
                    dependencies.insert(dependency);
                }
            }

            let mut package = Package::from_string(package_str, false);
            package.push(stem.to_string_lossy());
            dependencies.remove(&package);

            let name = file_name.to_string_lossy().to_string();

            log::trace!(
                "Creating node name: {}, dependencies: {:?}, path: {}",
                &name,
                &dependencies,
                &path.display(),
            );
            Ok(Node::File(NodeFile {
                name,
                package,
                path: path.to_path_buf(),
                dependencies,
                meta,
            }))
        }
    }

    /// Returns a depth-first iterator over all nodes in the tree,
    /// visiting a directory before its children.
    pub fn iter(&self) -> NodeIter<'_> {
        NodeIter { stack: vec![self] }
    }

    /// Returns a depth-first iterator over the file nodes only,
    /// yielding the extracted file data and skipping directories.
    pub fn files(&self) -> NodeFileIter<'_> {
        NodeFileIter { stack: vec![self] }
    }

    /// Returns the file node whose path matches `path`.
    pub fn find_path(&self, path: &Path) -> Option<&NodeFile> {
        self.files().find(|file| file.path == path)
    }

    /// Returns the file node whose path matches `path`.
    pub fn find_package(&self, search_package: &Package) -> Option<&Node> {
        self.iter().find(|file| match file {
            Node::File(file) => file.package == *search_package,
            Node::Directory { package, .. } => search_package == package,
        })
    }
}

pub struct NodeIter<'a> {
    stack: Vec<&'a Node>,
}

impl<'a> Iterator for NodeIter<'a> {
    type Item = &'a Node;

    fn next(&mut self) -> Option<&'a Node> {
        let node = self.stack.pop()?;
        if let Node::Directory { files, .. } = node {
            self.stack.extend(files.iter().map(|f| f));
        }
        Some(node)
    }
}

pub struct NodeFileIter<'a> {
    stack: Vec<&'a Node>,
}

impl<'a> Iterator for NodeFileIter<'a> {
    type Item = &'a NodeFile;

    fn next(&mut self) -> Option<&'a NodeFile> {
        while let Some(node) = self.stack.pop() {
            match node {
                Node::File(file) => return Some(file),
                Node::Directory { files, .. } => {
                    self.stack.extend(files.iter().map(|f| f));
                }
            }
        }
        None
    }
}

impl<'a> IntoIterator for &'a Node {
    type Item = &'a Node;
    type IntoIter = NodeIter<'a>;

    fn into_iter(self) -> NodeIter<'a> {
        self.iter()
    }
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

fn extract_fqn_dependencies(contents: &str) -> HashSet<Package> {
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
        for (index, segment) in segments.iter().enumerate().skip(1) {
            if segment
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_uppercase())
            {
                dependencies.insert(Package::from_string(segments[..=index].join("."), false));
                break;
            }
        }
    }
    dependencies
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

#[cfg(test)]
mod tests {
    use super::*;

    fn fqn_names(source: &str) -> HashSet<String> {
        extract_fqn_dependencies(source)
            .into_iter()
            .map(|package| package.to_string())
            .collect()
    }

    #[test]
    fn extracts_fqn_type_reference_before_method_call() {
        let deps = fqn_names(
            r#"
            package com.example;
            public class Main {
                public static void main(String[] args) {
                    System.out.println(com.example.util.Strings.capitalize("hello"));
                }
            }
            "#,
        );
        assert!(deps.contains("com.example.util.Strings"));
        assert!(!deps.iter().any(|dep| dep.ends_with("capitalize")));
        assert!(!deps.iter().any(|dep| dep.starts_with("System.")));
    }

    #[test]
    fn ignores_import_package_comments_and_literals() {
        let deps = fqn_names(
            r#"
            package com.example;
            import com.example.util.Imported;
            import static com.example.util.StaticThing.MEMBER;
            // com.example.comment.Ignored
            /* com.example.block.Ignored */
            public class Main {
                String s = "com.example.string.Ignored";
                char c = '"';
            }
            "#,
        );
        assert!(deps.is_empty(), "unexpected dependencies: {deps:?}");
    }

    #[test]
    fn ignores_lowercase_method_chains() {
        let deps = fqn_names("class X { void f() { foo.bar.baz(); } }");
        assert!(deps.is_empty());
    }

    #[test]
    fn extracts_static_field_access_as_class_dependency() {
        let deps = fqn_names("class X { Object f = com.example.util.Strings.PREFIX; }");
        assert_eq!(
            deps,
            HashSet::from(["com.example.util.Strings".to_string()])
        );
    }
}

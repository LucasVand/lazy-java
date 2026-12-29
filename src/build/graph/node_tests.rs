use std::collections::HashSet;

use super::fqn::extract_fqn_dependencies;

fn fqn_names(source: &str) -> HashSet<String> {
    extract_fqn_dependencies(source, &HashSet::new())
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
fn extracts_lowercase_fully_qualified_chains() {
    let deps = fqn_names("class X { void f() { foo.bar.baz(); } }");
    assert_eq!(
        deps,
        HashSet::from(["foo.bar".to_string(), "foo.bar.baz".to_string()])
    );
}

#[test]
fn extracts_static_field_access_as_class_dependency() {
    let deps = fqn_names("class X { Object f = com.example.util.Strings.PREFIX; }");
    assert_eq!(
        deps,
        HashSet::from(["com.example.util.Strings".to_string()])
    );
}

use predicates::prelude::predicate;

use crate::support::{Project, lazy_java, normalize_output, run};

#[test]
fn fqn_reference_marks_dependents_stale_and_rebuilds() -> Result<(), Box<dyn std::error::Error>> {
    let p = Project::from_fixture("fqn-imports")?;
    let dest = &p.dir;

    lazy_java(dest)?.args(["build"]).assert().success();
    lazy_java(dest)?
        .args(["run", "--no-build", "com.example.Main"])
        .assert()
        .success()
        .stdout(predicate::str::contains("HELLO"));

    let dependencies = normalize_output(&run(dest, &["build", "dependencies"])?, dest);
    assert!(
        dependencies.contains("  - Strings.java (util/Strings.java)"),
        "dependency graph should include the inline FQN edge:\n{dependencies}"
    );

    std::fs::write(
        dest.join("src/util/Strings.java"),
        r#"package com.example.util;

public class Strings {
    public static String capitalize(String value) {
        return value.toUpperCase() + "!";
    }
}
"#,
    )?;

    let stale = normalize_output(&run(dest, &["build", "stale"])?, dest);
    assert!(
        stale.contains("Main.java"),
        "Main.java should be stale after its FQN dependency changes:\n{stale}"
    );
    assert!(
        stale.contains("Strings.java"),
        "Strings.java should be stale after being edited:\n{stale}"
    );

    let compiled = normalize_output(&run(dest, &["build", "--show-compiled"])?, dest);
    assert!(
        compiled.contains("Main.java"),
        "incremental build should recompile Main.java:\n{compiled}"
    );
    assert!(
        compiled.contains("Strings.java"),
        "incremental build should recompile Strings.java:\n{compiled}"
    );

    lazy_java(dest)?
        .args(["run", "--no-build", "com.example.Main"])
        .assert()
        .success()
        .stdout(predicate::str::contains("HELLO!"));

    Ok(())
}

#[test]
fn lowercase_fqn_reference_marks_dependents_stale() -> Result<(), Box<dyn std::error::Error>> {
    let p = Project::from_fixture("fqn-imports")?;
    let dest = &p.dir;

    lazy_java(dest)?.args(["build"]).assert().success();

    let dependencies = normalize_output(&run(dest, &["build", "dependencies"])?, dest);
    assert!(
        dependencies.contains("  - helper.java (lower/helper.java)"),
        "dependency graph should include the lowercase FQN edge:\n{dependencies}"
    );

    std::fs::write(
        dest.join("src/lower/helper.java"),
        r#"package com.example.lower;

public class helper {
    public static String shout(String value) {
        return value.toUpperCase() + "!";
    }
}
"#,
    )?;

    let stale = normalize_output(&run(dest, &["build", "stale"])?, dest);
    assert!(
        stale.contains("Main.java"),
        "Main.java should be stale after its lowercase FQN dependency changes:\n{stale}"
    );
    assert!(
        stale.contains("helper.java"),
        "helper.java should be stale after being edited:\n{stale}"
    );

    Ok(())
}

use std::fs;
use std::path::{Path, PathBuf};

const FORBIDDEN_PATTERNS: &[&str] = &[
    "crate::infrastructure",
    "super::infrastructure",
    "use axum",
    "axum::",
    "use sqlx",
    "sqlx::",
];

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).expect("failed to read domain directory");
    for entry in entries {
        let path = entry.expect("failed to read directory entry").path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

fn find_violations(source: &str) -> Vec<(usize, &'static str)> {
    let mut violations = Vec::new();
    for (idx, raw_line) in source.lines().enumerate() {
        let code_part = raw_line.split("//").next().unwrap_or("");
        for &pattern in FORBIDDEN_PATTERNS {
            if code_part.contains(pattern) {
                violations.push((idx + 1, pattern));
            }
        }
    }
    violations
}

#[test]
fn domain_layer_has_no_infrastructure_or_framework_imports() {
    let domain_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/domain");
    let mut rs_files = Vec::new();
    collect_rs_files(&domain_dir, &mut rs_files);
    assert!(
        !rs_files.is_empty(),
        "expected at least one Rust file under {}",
        domain_dir.display()
    );

    let mut violations = Vec::new();
    for file in rs_files {
        let content = fs::read_to_string(&file).expect("failed to read domain source file");
        for (line_num, pattern) in find_violations(&content) {
            violations.push(format!(
                "{}:{}: forbidden dependency `{}`",
                file.display(),
                line_num,
                pattern
            ));
        }
    }

    assert!(
        violations.is_empty(),
        "Hexagonal boundary violation(s) in domain layer:\n{}",
        violations.join("\n")
    );
}

//! Parity with the kit on the real demo configs: every `templates/demo/**/*.json` build config resolves against its
//! template with no issues, as `ludix_templates.validate()` does. The templates are private (the ludix repo), so
//! this runs only on request: `LUDIX_PARITY_DIR=<ludix>/templates cargo test -p ludix-spec --test parity -- --ignored`.

use ludix_spec::template::resolve;
use std::path::{Path, PathBuf};

fn configs(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            configs(&p, out);
        } else if p.extension().is_some_and(|x| x == "json") {
            out.push(p);
        }
    }
}

#[test]
#[ignore = "needs the private templates: set LUDIX_PARITY_DIR"]
fn demo_configs_resolve() {
    let root = PathBuf::from(std::env::var("LUDIX_PARITY_DIR").expect("LUDIX_PARITY_DIR"));
    let mut files = Vec::new();
    configs(&root.join("demo"), &mut files);
    files.sort();
    let mut n = 0;
    for f in files {
        let c: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
        let Some(id) = c["template"]["id"].as_str() else {
            continue;
        };
        match resolve(&root.join(id), &f) {
            Ok(r) => println!(
                "{} ok {} {:?}",
                f.display(),
                r.product_name,
                r.image_paths.keys().collect::<Vec<_>>()
            ),
            Err(issues) => panic!("{}: {issues:#?}", f.display()),
        }
        n += 1;
    }
    assert!(n > 0, "no demo configs under {}", root.display());
    println!("{n} configs");
}

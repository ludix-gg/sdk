//! `spec/vectors/builds.json`: what `ldx` says about a build. The console runs the same cases.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;

use ludix_cli::game_build::{self, Input};
use ludix_cli::programs::{self, Mac, Program};
use serde::Deserialize;
use zip::write::SimpleFileOptions;

#[derive(Deserialize)]
struct Doc {
    programs: BTreeMap<String, Sample>,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Sample {
    parts: Vec<(usize, String)>,
    is: Is,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Is {
    None,
    Script,
    Windows,
    Linux {
        x86: bool,
    },
    Mac {
        arm64: bool,
        x64: bool,
        starts: bool,
        unsigned_arm64: bool,
    },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    Program(String),
    Text { text: String },
}

#[derive(Deserialize)]
struct Case {
    name: String,
    system: String,
    files: BTreeMap<String, Content>,
    #[serde(default)]
    links: BTreeMap<String, String>,
    problems: Option<BTreeSet<String>>,
    #[serde(default)]
    warnings: BTreeSet<String>,
    #[serde(default)]
    runs: BTreeSet<String>,
}

/// A part of the message for each code.
const PROBLEMS: &[(&str, &str)] = &[
    ("inside-of-app", "this is the inside of a Mac app"),
    ("other-system", "this looks like a"),
    ("arm-only", "only programs for ARM computers"),
    ("old-macs", "for very old Macs"),
    ("apple-silicon-only", "runs only on Apple silicon Macs"),
    ("intel-only", "runs only on Intel Macs"),
    ("unsigned", "don't start programs without a signature"),
    ("lost-links", "these frameworks lost their links"),
    ("preserve-in-app", "can't be under `preserve`"),
    ("signed-file-missing", "the app was signed with these files"),
];
const WARNINGS: &[(&str, &str)] = &[
    ("no-program", "no program for"),
    ("other-system", ": this looks like a"),
    ("looks-like-mac", "this looks like a Mac build, but"),
    ("looks-like-linux", "this looks like a Linux build, but"),
    ("intel-only", "this build is for Intel Macs only"),
    ("unsigned-library", "these files have no signature"),
    ("no-ticket", "has no notarization ticket"),
];

fn codes(text: &str, of: &[(&str, &str)]) -> BTreeSet<String> {
    (of.iter())
        .filter(|(_, part)| text.contains(part))
        .map(|(code, _)| code.to_string())
        .collect()
}

fn bytes(sample: &Sample) -> Vec<u8> {
    let mut out = Vec::new();
    for (offset, hex) in &sample.parts {
        out.resize(*offset, 0);
        out.extend(hex::decode(hex).unwrap());
    }
    out
}

fn doc() -> Doc {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/vectors/builds.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn programs_by_their_first_bytes() {
    for (name, sample) in doc().programs {
        let want = match sample.is {
            Is::None => Program::None,
            Is::Script => Program::Script,
            Is::Windows => Program::Windows,
            Is::Linux { x86 } => Program::Linux { x86 },
            Is::Mac {
                arm64,
                x64,
                starts,
                unsigned_arm64,
            } => Program::Mac(Mac {
                arm64,
                x64,
                starts,
                unsigned_arm64,
            }),
        };
        assert_eq!(
            programs::read(bytes(&sample).as_slice()).unwrap(),
            want,
            "{name}"
        );
    }
}

#[test]
fn builds() {
    let doc = doc();
    let dir = tempfile::tempdir().unwrap();
    for (i, case) in doc.cases.iter().enumerate() {
        let name = &case.name;
        let path = dir.path().join(format!("{i}.zip"));
        let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        for (path, content) in &case.files {
            z.start_file(path, SimpleFileOptions::default()).unwrap();
            z.write_all(&match content {
                Content::Program(p) => bytes(&doc.programs[p]),
                Content::Text { text } => text.clone().into_bytes(),
            })
            .unwrap();
        }
        for (path, target) in &case.links {
            z.add_symlink(path, target, SimpleFileOptions::default())
                .unwrap();
        }
        z.finish().unwrap();
        let input = match case.system.as_str() {
            "windows" => Input::Plain(path),
            s => {
                let system = ["macos", "macos-arm64", "macos-x64", "linux"];
                let system = system.into_iter().find(|k| *k == s).unwrap();
                Input::Systems {
                    builds: vec![(system, path)],
                    common: None,
                }
            }
        };
        match (game_build::scan(&input, None, None, false), &case.problems) {
            (Err(e), Some(want)) => {
                assert_eq!(codes(&format!("{e:#}"), PROBLEMS), *want, "{name}: {e:#}")
            }
            (Err(e), None) => panic!("{name}: {e:#}"),
            (Ok(_), Some(want)) => panic!("{name}: accepted, not {want:?}"),
            (Ok(scanned), None) => {
                let said = scanned.warnings.join("\n");
                assert_eq!(codes(&said, WARNINGS), case.warnings, "{name}: {said}");
                let runs = (scanned.contents.builds()[0].files.iter())
                    .filter(|f| f.exec)
                    .map(|f| f.path.clone())
                    .collect::<BTreeSet<_>>();
                assert_eq!(runs, case.runs, "{name}");
            }
        }
    }
}

// Embed the reviewed text files so that a standalone binary can install the skills offline.
use std::{env, fmt::Write, fs, path::Path};
fn collect(path: &Path, files: &mut Vec<String>) {
    for e in fs::read_dir(path).unwrap() {
        let file = e.unwrap().path();
        let info = file.symlink_metadata().unwrap();
        assert!(!info.is_symlink(), "skill symlink");
        if info.is_dir() {
            collect(&file, files);
        } else if matches!(
            file.extension().and_then(|x| x.to_str()),
            Some("md" | "json")
        ) {
            files.push(
                file.strip_prefix("skills")
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .replace('\\', "/"),
            );
        }
    }
}
fn main() {
    println!("cargo:rerun-if-changed=skills");
    let mut files = vec![];
    collect(Path::new("skills"), &mut files);
    files.sort();
    let mut out = String::from("&[\n");
    for f in files {
        writeln!(
            out,
            r#"({f:?},include_str!(concat!(env!("CARGO_MANIFEST_DIR"),"/skills/",{f:?}))),"#
        )
        .unwrap();
    }
    out.push(']');
    fs::write(
        Path::new(&env::var_os("OUT_DIR").unwrap()).join("bundle.rs"),
        out,
    )
    .unwrap();
}

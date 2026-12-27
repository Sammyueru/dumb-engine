use std::path::{Path, PathBuf};

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap().to_path_buf();
    let out = std::env::args().nth(1).map_or(root.join("dist/docs"), PathBuf::from);
    match dumb_docs::build(&root, &out) {
        Ok(n) => println!("{n} pages in {}", out.join("index.html").display()),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1)
        }
    }
}

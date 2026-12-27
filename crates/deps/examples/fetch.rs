//! Downloads every library with one URL only, to check that a fallback host really works:
//! `cargo run -p dumb_deps --example fetch -- <folder> [text in the URL]`
fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("usage: fetch <folder> [text in the URL]");
    let only = args.next().unwrap_or_default();
    let mut ok = true;
    for mut d in dumb_deps::parse_lock(dumb_deps::LOCK) {
        d.urls.retain(|u| u.contains(&only));
        match dumb_deps::ensure_in(&d, dir.as_ref(), None) {
            Ok(p) => println!("{}", p.display()),
            Err(e) => (ok, _) = (false, eprintln!("{e}")),
        }
    }
    std::process::exit(!ok as i32)
}

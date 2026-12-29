//! Downloads the C libraries (and a font) pinned in `deps.lock`, once, trying each URL in turn.
//!
//! Only needs commands that developers already have: `git`, or else `curl` and `tar` (part of
//! Windows 10+, macOS and Linux). What git and Software Heritage deliver is checked against the commit
//! id, which is a hash of the content. Plain archives and jsDelivr are trusted like any HTTPS download.
//!
//! - `DUMB_THIRD_PARTY`: where the libraries are kept, instead of `third_party/` in the repository.
//! - `DUMB_DEPS_MIRROR`: a URL to try before all others, in any form that `deps.lock` accepts.
//!   `{name}` and `{commit}` are filled in, and a path to a `.tar.gz` works too.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    thread::sleep,
    time::{Duration, Instant},
};

mod notices;
pub use notices::{TREE_ARGS, notices};

pub const LOCK: &str = include_str!("../deps.lock");
/// The only parts of a repository that are downloaded and kept.
fn parts(name: &str) -> &'static [&'static str] {
    match name {
        "nasin-nanpa" => &["versions/nasin-nanpa-4.0.2-UCSUR.otf", "LICENSE"],
        _ => &["src", "include", "LICENSE"],
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dep {
    pub name: String,
    pub commit: String,
    /// The main URL, then the fallbacks.
    pub urls: Vec<String>,
}

impl Dep {
    /// Whether games need it; the font is for the editor.
    pub fn in_games(&self) -> bool {
        self.name.starts_with("box")
    }
}

pub fn parse_lock(text: &str) -> Vec<Dep> {
    let mut deps: Vec<Dep> = vec![];
    for l in text.lines().map(str::trim).filter(|l| !l.starts_with('#') && !l.is_empty()) {
        if let Some(n) = l.strip_prefix('[') {
            deps.push(Dep { name: n.trim_end_matches(']').into(), ..Default::default() });
            continue;
        }
        let (k, v) = l.split_once('=').unwrap_or_else(|| panic!("deps.lock: cannot read {l:?}"));
        let v = v.trim().trim_matches('"').to_string();
        let d = deps.last_mut().expect("deps.lock: line before the first [name]");
        match k.trim() {
            "commit" => d.commit = v,
            "url" => d.urls.insert(0, v),
            "fallback" => d.urls.push(v),
            _ => panic!("deps.lock: unknown key in {l:?}"),
        }
    }
    deps
}

pub fn root() -> PathBuf {
    env::var_os("DUMB_THIRD_PARTY")
        .map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap().join("third_party"), PathBuf::from)
}

/// Makes sure a library is present and returns its folder.
pub fn ensure(name: &str) -> Result<PathBuf, String> {
    let dep = parse_lock(LOCK).into_iter().find(|d| d.name == name).ok_or_else(|| format!("{name} is not in deps.lock"))?;
    ensure_in(&dep, &root(), env::var("DUMB_DEPS_MIRROR").ok().filter(|m| !m.is_empty()))
}

pub fn ensure_in(dep: &Dep, root: &Path, mirror: Option<String>) -> Result<PathBuf, String> {
    let dir = root.join(format!("{}-{}", dep.name, dep.commit.get(..8).unwrap_or(&dep.commit)));
    if dir.exists() {
        return Ok(dir); // it only gets this name once complete
    }
    let tmp = root.join(format!(".tmp-{}-{}", dep.name, std::process::id()));
    let want = parts(&dep.name);
    let mut errors = String::new();
    for url in mirror.iter().chain(&dep.urls) {
        let url = url.replace("{commit}", &dep.commit).replace("{name}", &dep.name);
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("get")).map_err(|e| format!("{}: {e}", tmp.display()))?;
        let r = download(&url, &dep.commit, want, &tmp.join("get")).and_then(|()| keep(want, &tmp.join("get"), &tmp.join("out")));
        match r {
            Ok(()) => {
                // If another build got here first, its copy is as good as ours.
                let r = fs::rename(tmp.join("out"), &dir).or_else(|e| if dir.exists() { Ok(()) } else { Err(e.to_string()) });
                let _ = fs::remove_dir_all(&tmp);
                return r.map(|()| dir);
            }
            Err(e) => errors += &format!("\n  {url}\n    {}", e.trim().replace('\n', "\n    ")),
        }
    }
    let _ = fs::remove_dir_all(&tmp);
    Err(format!("could not download {} {}:{errors}\nSet DUMB_DEPS_MIRROR to another URL or a local .tar.gz to get it elsewhere.", dep.name, dep.commit))
}

fn download(url: &str, commit: &str, want: &[&str], to: &Path) -> Result<(), String> {
    if url.ends_with(".tar.gz") {
        archive(url, to)
    } else if url.contains("//cdn.jsdelivr.net/") {
        jsdelivr(url, commit, want, to)
    } else if url.contains("//archive.softwareheritage.org") {
        software_heritage(url, commit, want, to)
    } else {
        // Without git, use the archive that GitHub, Codeberg and Gitea-like hosts offer.
        git_checkout(url, commit, want, to).or_else(|e| {
            let r = if url.contains("://") { archive(&format!("{url}/archive/{commit}.tar.gz"), to) } else { Err(String::new()) };
            r.map_err(|e2| format!("{}\n{e2}", e.trim()))
        })
    }
}

/// Moves the wanted files out of the download, which may have one folder around everything.
fn keep(want: &[&str], from: &Path, to: &Path) -> Result<(), String> {
    let mut base = from.to_path_buf();
    if !base.join(want[0]).exists() {
        base = fs::read_dir(from).into_iter().flatten().flatten().map(|e| e.path()).find(|p| p.join(want[0]).exists()).ok_or_else(|| format!("the download has no {}", want[0]))?;
    }
    fs::create_dir_all(to).map_err(|e| e.to_string())?;
    want.iter().try_for_each(|k| {
        fs::create_dir_all(to.join(k).parent().unwrap()).and_then(|()| fs::rename(base.join(k), to.join(k))).map_err(|e| format!("{k}: {e}"))
    })
}

fn run(c: &mut Command) -> Result<String, String> {
    let o = c.output().map_err(|e| format!("cannot run {:?}: {e}", c.get_program()))?;
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    if o.status.success() { Ok(out) } else { Err(format!("{out}{}", String::from_utf8_lossy(&o.stderr))) }
}

fn curl() -> Command {
    let mut c = Command::new("curl");
    c.args(["--fail", "--silent", "--show-error", "--location", "--connect-timeout", "15", "--max-time", "300", "--retry", "1"]);
    c
}

fn single_files(want: &[&str]) -> bool {
    want.iter().all(|w| w.contains('.') || *w == "LICENSE")
}

/// Fetching by commit id means git itself verifies the content.
fn git_checkout(url: &str, commit: &str, want: &[&str], to: &Path) -> Result<(), String> {
    let git = |args: &[&str]| {
        let mut c = Command::new("git");
        // Ignore the repository we may be running inside of, and never wait for a password.
        c.env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").env("GIT_TERMINAL_PROMPT", "0");
        run(c.arg("-C").arg(to).args(["-c", "core.autocrlf=false", "-c", "advice.detachedHead=false"]).args(args)).map(drop)
    };
    // For single files, leave the rest of the files on the server until checkout asks for some.
    let filter = if single_files(want) { "--filter=blob:none" } else { "--no-tags" };
    git(&["init", "--quiet"])?;
    git(&["remote", "add", "origin", url])?;
    git(&["-c", "http.lowSpeedLimit=1000", "-c", "http.lowSpeedTime=30", "fetch", "--quiet", "--depth", "1", filter, "origin", commit])?;
    git(&[&["checkout", "--quiet", commit, "--"], want].concat())
}

fn archive(url: &str, to: &Path) -> Result<(), String> {
    let mut file = to.with_extension("tar.gz");
    if url.contains("://") {
        run(curl().arg("--output").arg(&file).arg(url))?;
    } else {
        file = url.into();
    }
    run(Command::new("tar").arg("-xzf").arg(&file).arg("-C").arg(to)).map(drop)
}

/// jsDelivr mirrors GitHub file by file, and has a listing.
fn jsdelivr(url: &str, commit: &str, want: &[&str], to: &Path) -> Result<(), String> {
    let api = url.replace("//cdn.jsdelivr.net/", "//data.jsdelivr.com/v1/packages/");
    // There is no listing of very large repositories, and none is needed for single files.
    let list = if single_files(want) {
        want.iter().map(|w| format!("\"name\":\"/{w}\"")).collect()
    } else {
        run(curl().arg(format!("{api}@{commit}?structure=flat")))?
    };
    let mut cfg = String::new();
    for path in list.split("\"name\"").skip(1).filter_map(|s| s.split('"').nth(1)?.strip_prefix('/')) {
        let plain = path.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+".contains(c)) && !path.contains("..");
        if plain && want.iter().any(|k| path.strip_prefix(k).is_some_and(|r| r.is_empty() || r.starts_with('/'))) {
            let out = to.join(path).to_string_lossy().replace('\\', "/").replace('"', "\\\"");
            cfg += &format!("url = \"{url}@{commit}/{path}\"\noutput = \"{out}\"\n");
        }
    }
    if cfg.is_empty() {
        return Err("the file listing is empty".into());
    }
    let file = to.with_extension("curl");
    fs::write(&file, cfg).map_err(|e| e.to_string())?;
    run(curl().args(["--parallel", "--parallel-max", "16", "--create-dirs", "--config"]).arg(&file)).map(drop)
}

/// Software Heritage packs the commit as a bare git repository on request, which can take minutes.
fn software_heritage(url: &str, commit: &str, want: &[&str], to: &Path) -> Result<(), String> {
    let api = format!("{url}/api/1/vault/git-bare/swh:1:rev:{commit}/");
    let start = Instant::now();
    let mut reply = run(curl().args(["--request", "POST"]).arg(&api))?;
    while !reply.contains("\"status\":\"done\"") {
        if reply.contains("\"status\":\"failed\"") || start.elapsed() > Duration::from_secs(600) {
            return Err(format!("not packed in time; trying again later may work: {reply}"));
        }
        sleep(Duration::from_secs(10));
        reply = run(curl().arg(&api))?;
    }
    let bare = to.with_extension("bare");
    fs::create_dir_all(&bare).map_err(|e| e.to_string())?;
    archive(&format!("{api}raw/"), &bare)?;
    let repo = fs::read_dir(&bare).into_iter().flatten().flatten().map(|e| e.path()).find(|p| p.join("objects").exists()).ok_or("no git repository in the archive")?;
    git_checkout(&repo.to_string_lossy(), commit, want, to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_and_downloads_once() {
        let t = env::temp_dir().join(format!("dumb-deps-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        let repo = t.join("repo");
        for f in ["src/a.c", "include/a.h", "LICENSE", "docs/big.txt"] {
            fs::create_dir_all(repo.join(f).parent().unwrap()).unwrap();
            fs::write(repo.join(f), "hello\n").unwrap();
        }
        let git = |a: &[&str]| run(Command::new("git").arg("-C").arg(&repo).args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"]).args(a)).unwrap();
        git(&["init", "-q"]);
        git(&["add", "."]);
        git(&["commit", "-qm", "x"]);
        let commit = git(&["rev-parse", "HEAD"]).trim().to_string();
        let gone = t.join("gone").to_string_lossy().into_owned();
        let mut d = Dep { name: "x".into(), commit, urls: vec![gone.clone()] };

        let e = ensure_in(&d, &t.join("tp"), None).unwrap_err();
        assert!(e.contains("gone") && e.contains("DUMB_DEPS_MIRROR"), "{e}");
        assert_eq!(fs::read_dir(t.join("tp")).unwrap().count(), 0, "failures leave nothing behind");

        d.urls.push(repo.to_string_lossy().into_owned());
        let dir = ensure_in(&d, &t.join("tp"), None).unwrap();
        assert_eq!(fs::read(dir.join("src/a.c")).unwrap(), b"hello\n");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3, "only what is needed is kept");
        // Once there, no source is needed any more.
        d.urls = vec![gone];
        assert_eq!(ensure_in(&d, &t.join("tp"), None).unwrap(), dir);

        // A mirror goes first, and may be an archive with a folder around it.
        run(Command::new("tar").current_dir(&t).args(["-czf", "x.tar.gz", "repo"])).unwrap();
        ensure_in(&d, &t.join("tp2"), Some(t.join("{name}.tar.gz").to_string_lossy().into_owned())).unwrap();
        fs::remove_dir_all(t).unwrap();
    }

    #[test]
    fn lock_is_valid_and_every_library_has_fallbacks() {
        let deps = parse_lock(LOCK);
        assert_eq!(deps.len(), 3);
        for d in deps {
            assert!(d.commit.len() == 40 && d.urls.len() > 1 && d.urls[0].contains("github.com"), "{d:?}");
        }
    }
}

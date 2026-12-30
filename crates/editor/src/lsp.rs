//! Talks to language servers, which know what code means: suggestions, explanations, mistakes, and where
//! things are defined. They run only while a file in their language is open, since they need a lot of
//! memory. The threads here do all of the waiting.

use crate::{code_ui::CodeDoc, core::Editor, tr::*, ui::Issue};
use dumb_engine::Level;
use dumb_export::Project;
use dumb_syntax::{Kind, Lang};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    io::{BufRead, BufReader, Error, Read, Write},
    ops::Range,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, Sender, TryRecvError, channel},
    time::Duration,
};

const LANGS: [Lang; 2] = [Lang::Rust, Lang::Swift];
/// Longer messages end the connection.
const MAX_MESSAGE: usize = 64 << 20;

/// Something that could be inserted.
pub struct Item {
    pub label: String,
    pub detail: String,
    pub insert: String,
    /// What the typed word is compared with.
    pub filter: String,
    pub sort: String,
    pub kind: Kind,
    /// The first character that it replaces, from there to the cursor.
    pub start: usize,
}
/// Suggestions for the word that begins at a character of a file.
pub struct List {
    pub path: String,
    pub start: usize,
    pub items: Vec<Item>,
    /// The one that is selected, of those that fit what was typed.
    pub at: usize,
}
/// What is known about a word, once the answer is there. In Markdown.
pub struct Hover {
    pub path: String,
    pub word: Range<usize>,
    pub text: Option<String>,
}

pub struct Lsp {
    /// Whether the user wants any of this.
    pub wanted: bool,
    /// Another interface has the servers now.
    pub paused: bool,
    servers: [Option<Server>; 2],
    /// Those whose absence was reported.
    told: [bool; 2],
    pub list: Option<List>,
    pub hover: Option<Hover>,
    /// The file and line that a definition was found in.
    pub go_to: Option<(String, usize)>,
}
impl Default for Lsp {
    fn default() -> Self {
        let wanted = setting("assistance").is_none_or(|v| v == "true");
        Lsp { wanted, paused: false, servers: [None, None], told: [false; 2], list: None, hover: None, go_to: None }
    }
}

impl Lsp {
    /// Once per frame, with all open files: starts and stops servers, tells them what changed, and reads
    /// what they say.
    pub fn update<'a>(&mut self, ed: &mut Editor, docs: impl Iterator<Item = &'a CodeDoc> + Clone) {
        for (i, lang) in LANGS.into_iter().enumerate() {
            let mine = docs.clone().filter(|d| d.lang == lang);
            if !dumb_export::CAN_BUILD || !self.wanted || self.paused || !ed.live || mine.clone().next().is_none() {
                self.servers[i] = None;
                continue;
            }
            if self.servers[i].is_none() {
                // The first build downloads what the server needs too, and should not have to share the processor.
                if !ed.code_loaded {
                    continue;
                }
                self.servers[i] = Some(Server::start(lang, &ed.project, ed.wake()));
            }
            let mut s = self.servers[i].take().unwrap();
            while !s.dead {
                match s.inbox.try_recv() {
                    Ok(m) => self.handle(&mut s, m),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        s.end();
                        if !std::mem::replace(&mut self.told[i], true) {
                            let (program, how) = [("rust-analyzer", "rustup component add rust-analyzer"), ("sourcekit-lsp", "https://www.swift.org/install")][i];
                            ed.log(Level::Warn, &tf("{program} is missing or has stopped, so the code editor cannot help with this language. To install it: {how}", &[("program", &program), ("how", &how)]));
                        }
                    }
                }
            }
            let closed: Vec<String> = s.open.keys().filter(|p| !mine.clone().any(|d| d.path == **p)).cloned().collect();
            for path in closed {
                s.open.remove(&path);
                s.issues.remove(&path);
                s.notify("textDocument/didClose", json!({ "textDocument": { "uri": s.uri(&path) } }));
            }
            mine.for_each(|d| s.sync(d));
            self.servers[i] = Some(s);
        }
    }

    fn server(&mut self, d: &CodeDoc) -> Option<&mut Server> {
        let i = LANGS.iter().position(|l| *l == d.lang)?;
        self.servers[i].as_mut().filter(|s| s.ready)
    }
    /// Passes on what was typed. Has to happen before asking about it.
    pub fn sync(&mut self, d: &CodeDoc) {
        if let Some(s) = self.server(d) {
            s.sync(d);
        }
    }
    pub fn changed_on_disk(&mut self, file: &Path) {
        let kind = if file.exists() { 2 } else { 3 };
        for s in self.servers.iter_mut().flatten().filter(|s| s.ready) {
            s.notify("workspace/didChangeWatchedFiles", json!({ "changes": [{ "uri": to_uri(file), "type": kind }] }));
        }
    }
    pub fn issues(&self) -> impl Iterator<Item = &Issue> {
        self.servers.iter().flatten().flat_map(|s| s.issues.values().flatten())
    }
    /// Still reading the project. Answers are incomplete until that is done.
    pub fn busy(&self) -> bool {
        self.servers.iter().flatten().any(|s| !s.dead && (!s.ready || !s.busy.is_empty()))
    }

    /// Whether suggestions should appear after this character, which is not part of a word.
    pub fn is_trigger(&mut self, d: &CodeDoc, c: char) -> bool {
        self.server(d).is_some_and(|s| s.triggers.contains(&c))
    }
    /// Asks what could be at `at`, where a word begins at `start`. Arrives in `list`.
    pub fn suggest(&mut self, d: &CodeDoc, start: usize, at: usize) {
        let Some(s) = self.server(d) else { return };
        let before = d.text.chars().take(at).collect::<String>().rsplit('\n').next().unwrap_or("").to_string();
        s.ask("textDocument/completion", d, at, Ask::List { path: d.path.clone(), start, at, before });
    }
    /// Asks about a word. Arrives in `hover`.
    pub fn explain(&mut self, d: &CodeDoc, word: Range<usize>) {
        let path = d.path.clone();
        self.hover = Some(Hover { path: path.clone(), word: word.clone(), text: None });
        if let Some(s) = self.server(d) {
            s.ask("textDocument/hover", d, word.start, Ask::Hover { path, word });
        }
    }
    /// Looks for the definition of what is at `at`. Arrives in `go_to`.
    pub fn find_definition(&mut self, d: &CodeDoc, at: usize) {
        if let Some(s) = self.server(d) {
            s.ask("textDocument/definition", d, at, Ask::Definition);
        }
    }

    fn handle(&mut self, s: &mut Server, m: Value) {
        let id = m.get("id").filter(|i| !i.is_null());
        let Some(method) = m["method"].as_str() else {
            let Some(i) = id.and_then(Value::as_i64).and_then(|id| s.asked.iter().position(|a| a.0 == id)) else { return };
            let (_, ask) = s.asked.swap_remove(i);
            // Without a result it failed, for example because the text has changed since.
            let result = &m["result"];
            match ask {
                Ask::Start if m.get("error").is_some() => s.end(),
                Ask::Start => {
                    let c = &result["capabilities"]["completionProvider"]["triggerCharacters"];
                    s.triggers = c.as_array().into_iter().flatten().filter_map(|c| c.as_str()?.chars().next()).filter(|c| !c.is_whitespace()).collect();
                    s.ready = true;
                    s.notify("initialized", json!({}));
                }
                Ask::List { path, start, at, before } => {
                    let items = items(result, at, &before);
                    self.list = (!items.is_empty()).then_some(List { path, start, items, at: 0 });
                }
                Ask::Hover { path, word } => {
                    if let Some(h) = self.hover.as_mut().filter(|h| h.path == path && h.word == word) {
                        h.text = Some(markdown(&result["contents"])).filter(|t| !t.trim().is_empty());
                    }
                }
                Ask::Definition => {
                    let l = if result.is_array() { &result[0] } else { result };
                    // `Location`, or `LocationLink`.
                    let (uri, range) = if l["uri"].is_string() { (&l["uri"], &l["range"]) } else { (&l["targetUri"], &l["targetSelectionRange"]) };
                    if let (Some(path), Some(line)) = (uri.as_str().and_then(|u| s.path(u)), range["start"]["line"].as_u64()) {
                        self.go_to = Some((path, line as usize + 1));
                    }
                }
            }
            return;
        };
        let p = &m["params"];
        match method {
            "textDocument/publishDiagnostics" => {
                let Some(file) = p["uri"].as_str().and_then(|u| s.path(u)).filter(|f| s.open.contains_key(f) && !Path::new(f).is_absolute()) else { return };
                let issue = |d: &Value| {
                    // 1 and 2 are errors and warnings. The others are only hints.
                    let severity = d["severity"].as_u64().unwrap_or(1);
                    let message = d["message"].as_str()?.lines().next().unwrap_or("").to_string();
                    // rust-analyzer does not always understand the `offset_of!` that `behavior!` uses. What it
                    // says about types that it does not know is not to be trusted.
                    (severity <= 2 && !message.contains("{unknown}")).then_some(Issue { file: file.clone(), line: d["range"]["start"]["line"].as_u64()? as usize + 1, message, error: severity == 1, live: true })
                };
                let all = p["diagnostics"].as_array().into_iter().flatten().filter_map(issue).collect();
                s.issues.insert(file, all);
            }
            "$/progress" => match p["value"]["kind"].as_str() {
                Some("begin") => drop(s.busy.insert(p["token"].to_string())),
                Some("end") => drop(s.busy.remove(&p["token"].to_string())),
                _ => {}
            },
            _ => {}
        }
        // Servers wait for an answer to what they ask, even if there is none.
        if let Some(id) = id {
            s.send(json!({ "id": id, "result": null }));
        }
    }
}

enum Ask {
    Start,
    List { path: String, start: usize, at: usize, before: String },
    Hover { path: String, word: Range<usize> },
    Definition,
}

struct Server {
    root: PathBuf,
    /// Without it, the server ends.
    out: Option<Sender<Value>>,
    inbox: Receiver<Value>,
    dead: bool,
    ready: bool,
    triggers: Vec<char>,
    count: i64,
    /// Never more than one question of each kind.
    asked: Vec<(i64, Ask)>,
    /// The files it knows, and which state of them.
    open: HashMap<String, u32>,
    issues: HashMap<String, Vec<Issue>>,
    busy: HashSet<String>,
}

impl Server {
    fn start(lang: Lang, p: &Project, wake: crate::core::Wake) -> Server {
        let (out, orders) = channel();
        let (answers, inbox) = channel();
        let (command, dir) = if lang == Lang::Rust { dumb_export::rust_server(p) } else { dumb_export::swift_server(p) };
        let options = match lang {
            Lang::Rust => json!({
                // The editor builds when something is saved, and shows what the compiler says.
                "checkOnSave": false,
                // Slower at first, but much smaller.
                "cachePriming": { "enable": false },
                // A folder of its own, or the two would wait for each other.
                "cargo": { "features": ["hot"], "targetDir": dumb_export::module_target_dir().join("rust-analyzer") },
                "completion": { "postfix": { "enable": false } },
                "hover": { "links": { "enable": false } },
                "files": { "watcher": "server" },
            }),
            _ => json!({}),
        };
        let (project, folder) = (p.clone(), dir.clone());
        std::thread::spawn(move || {
            if lang == Lang::Swift
                && let Err(e) = write_swift_commands(&project, &folder)
            {
                eprintln!("{e}");
            }
            run(command, orders, answers, wake);
        });
        let mut s = Server::new(p.root.clone(), out, inbox);
        s.request("initialize", start_params(&dir, options), Ask::Start);
        s
    }
    fn new(root: PathBuf, out: Sender<Value>, inbox: Receiver<Value>) -> Server {
        Server {
            root,
            out: Some(out),
            inbox,
            dead: false,
            ready: false,
            triggers: vec![],
            count: 0,
            asked: vec![],
            open: HashMap::new(),
            issues: HashMap::new(),
            busy: HashSet::new(),
        }
    }
    fn end(&mut self) {
        (self.dead, self.ready, self.out) = (true, false, None);
        self.issues.clear();
    }

    fn send(&mut self, mut m: Value) {
        m["jsonrpc"] = "2.0".into();
        if let Some(o) = &self.out {
            let _ = o.send(m);
        }
    }
    fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({ "method": method, "params": params }));
    }
    fn request(&mut self, method: &str, params: Value, ask: Ask) {
        // Only the newest question of a kind matters.
        if let Some(i) = self.asked.iter().position(|a| std::mem::discriminant(&a.1) == std::mem::discriminant(&ask)) {
            let (id, _) = self.asked.swap_remove(i);
            self.notify("$/cancelRequest", json!({ "id": id }));
        }
        self.count += 1;
        self.asked.push((self.count, ask));
        self.send(json!({ "id": self.count, "method": method, "params": params }));
    }
    fn ask(&mut self, method: &str, d: &CodeDoc, at: usize, ask: Ask) {
        let (line, character) = position(&d.text, at);
        self.request(method, json!({ "textDocument": { "uri": self.uri(&d.path) }, "position": { "line": line, "character": character } }), ask);
    }

    fn sync(&mut self, d: &CodeDoc) {
        if !self.ready || self.open.get(&d.path) == Some(&d.rev) {
            return;
        }
        self.count += 1;
        let (uri, version) = (self.uri(&d.path), self.count);
        if self.open.insert(d.path.clone(), d.rev).is_some() {
            self.notify("textDocument/didChange", json!({ "textDocument": { "uri": uri, "version": version }, "contentChanges": [{ "text": d.text }] }));
        } else {
            let id = if d.lang == Lang::Rust { "rust" } else { "swift" };
            self.notify("textDocument/didOpen", json!({ "textDocument": { "uri": uri, "languageId": id, "version": version, "text": d.text } }));
        }
    }

    fn uri(&self, path: &str) -> String {
        to_uri(&self.root.join(path))
    }
    /// Relative to the project if it is in there, like those of documents.
    fn path(&self, uri: &str) -> Option<String> {
        let p = from_uri(uri)?;
        Some(match p.strip_prefix(&self.root) {
            Ok(r) => r.to_string_lossy().replace('\\', "/"),
            Err(_) => p.to_string_lossy().into_owned(),
        })
    }
}

/// In small pieces, because `json!` calls itself for every few words, and there is a limit to that.
fn start_params(dir: &Path, options: Value) -> Value {
    let completion = json!({ "snippetSupport": false, "labelDetailsSupport": true });
    let document = json!({
        "synchronization": {},
        "publishDiagnostics": {},
        "completion": { "completionItem": completion },
        "hover": { "contentFormat": ["markdown", "plaintext"] },
        "definition": {},
    });
    let capabilities = json!({
        "general": { "positionEncodings": ["utf-16"] },
        "window": { "workDoneProgress": true },
        "textDocument": document,
    });
    json!({
        "processId": std::process::id(),
        "rootUri": to_uri(dir),
        "workspaceFolders": [{ "uri": to_uri(dir), "name": "game" }],
        "initializationOptions": options,
        "capabilities": capabilities,
    })
}

/// How the game is compiled. The server finds the other files in it.
fn write_swift_commands(p: &Project, dir: &Path) -> Result<(), String> {
    let c = dumb_export::swift_command(p);
    let words: Vec<_> = std::iter::once(c.get_program()).chain(c.get_args()).map(|a| a.to_string_lossy()).collect();
    let all: Vec<Value> = p.swift_sources().iter().map(|f| json!({ "directory": p.root, "file": f, "arguments": words })).collect();
    crate::core::write_file(&dir.join("compile_commands.json"), &Value::from(all).to_string())
}

// ---- the process -------------------------------------------------------------------------------

/// Runs a server until there are no more orders. When this drops `answers`, it has ended.
fn run(mut command: Command, orders: Receiver<Value>, answers: Sender<Value>, wake: crate::core::Wake) {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // no console window
    let child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    let Ok(mut child) = child else {
        drop(answers);
        return wake();
    };
    let (mut input, output) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
    std::thread::spawn(move || {
        let mut output = BufReader::new(output);
        while let Ok(m) = read_message(&mut output) {
            // There are many of these, and nobody looks at them.
            if m["method"] == "$/progress" && m["params"]["value"]["kind"] == "report" {
                continue;
            }
            if answers.send(m).is_err() {
                return;
            }
            wake();
        }
        drop(answers);
        wake();
    });
    for m in orders {
        if write_message(&mut input, &m).is_err() {
            break;
        }
    }
    let _ = write_message(&mut input, &json!({ "jsonrpc": "2.0", "id": 0, "method": "shutdown" }));
    let _ = write_message(&mut input, &json!({ "jsonrpc": "2.0", "method": "exit" }));
    drop(input);
    reap(child);
}
/// Gives it two seconds to leave by itself.
fn reap(mut child: Child) {
    for _ in 0..20 {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn write_message(w: &mut impl Write, m: &Value) -> Result<(), Error> {
    let s = m.to_string();
    write!(w, "Content-Length: {}\r\n\r\n{s}", s.len())?;
    w.flush()
}
fn read_message(r: &mut impl BufRead) -> Result<Value, Error> {
    let mut len = None;
    loop {
        let mut line = String::new();
        // Headers are short.
        if r.by_ref().take(1024).read_line(&mut line)? == 0 {
            return Err(Error::other("the end"));
        }
        match line.trim_end().split_once(':') {
            Some((k, v)) if k.eq_ignore_ascii_case("content-length") => len = v.trim().parse().ok(),
            Some(_) => {}
            None => break,
        }
    }
    let len = len.filter(|l| *l <= MAX_MESSAGE).ok_or(Error::other("no length"))?;
    let mut b = vec![0; len];
    r.read_exact(&mut b)?;
    Ok(serde_json::from_slice(&b)?)
}

// ---- reading answers ---------------------------------------------------------------------------

/// `at` is where the question was asked, and `before` is the line up to there.
fn items(result: &Value, at: usize, before: &str) -> Vec<Item> {
    let list = if result.is_array() { result } else { &result["items"] };
    let item = |i: &Value| {
        let text = |k: &str| i[k].as_str().map(str::to_string);
        let label = text("label")?;
        let edit = &i["textEdit"];
        let range = if edit["range"].is_object() { &edit["range"] } else { &edit["insert"] };
        // Backwards from the cursor, in the units that servers count in. Without a range, it is the word.
        let from = range["start"]["character"].as_u64().map(|c| c as usize);
        let mut units = before.encode_utf16().count();
        let back = match from {
            Some(f) => before.chars().rev().take_while(|c| {
                let inside = units > f;
                units = units.saturating_sub(c.len_utf16());
                inside
            }).count(),
            None => before.chars().rev().take_while(|c| is_word(*c)).count(),
        };
        let kind = match i["kind"].as_u64().unwrap_or(0) {
            2..=4 => Kind::Function,
            5 | 10 => Kind::Property,
            7 | 8 | 13 | 22 | 25 => Kind::Type,
            14 => Kind::Keyword,
            _ => Kind::Plain,
        };
        Some(Item {
            insert: edit["newText"].as_str().map(str::to_string).or(text("insertText")).unwrap_or(label.clone()),
            filter: text("filterText").unwrap_or(label.clone()),
            sort: text("sortText").unwrap_or(label.clone()),
            detail: text("detail").or(i["labelDetails"]["description"].as_str().map(str::to_string)).unwrap_or_default().replace('\n', " "),
            label,
            kind,
            start: at - back,
        })
    };
    list.as_array().into_iter().flatten().filter_map(item).collect()
}

/// Old servers have other forms than a text with a kind.
fn markdown(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(markdown).collect::<Vec<_>>().join("\n\n"),
        _ => match (v["language"].as_str(), v["value"].as_str()) {
            (Some(l), Some(s)) => format!("```{l}\n{s}\n```"),
            (_, s) => s.unwrap_or("").into(),
        },
    }
}

pub fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The line and column of a character, both from zero. Columns are in UTF-16 units, which all servers know.
fn position(text: &str, at: usize) -> (usize, usize) {
    let (mut line, mut column) = (0, 0);
    for c in text.chars().take(at) {
        (line, column) = if c == '\n' { (line + 1, 0) } else { (line, column + c.len_utf16()) };
    }
    (line, column)
}

fn to_uri(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    // How Windows writes paths that are canonical.
    let s = s.strip_prefix("//?/").unwrap_or(&s);
    let mut u = String::from(if s.starts_with('/') { "file://" } else { "file:///" });
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => u.push(b as char),
            _ => u += &format!("%{b:02X}"),
        }
    }
    u
}
fn from_uri(u: &str) -> Option<PathBuf> {
    let s = u.strip_prefix("file://")?;
    let mut out = vec![];
    let mut b = s.bytes();
    while let Some(c) = b.next() {
        let digit = |c: Option<u8>| (c? as char).to_digit(16);
        out.push(if c == b'%' { (digit(b.next())? * 16 + digit(b.next())?) as u8 } else { c });
    }
    let s = String::from_utf8(out).ok()?;
    if cfg!(windows) {
        // The project's folder is written like this too.
        return Some(format!("//?/{}", s.trim_start_matches('/')).replace('/', "\\").into());
    }
    Some(s.into())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn messages_there_and_back() {
        let mut b = vec![];
        let m = json!({ "id": 1, "result": "é" });
        write_message(&mut b, &m).unwrap();
        write_message(&mut b, &m).unwrap();
        let mut r = b.as_slice();
        assert_eq!((read_message(&mut r).unwrap(), read_message(&mut r).unwrap()), (m.clone(), m));
        assert!(read_message(&mut r).is_err());
        for bad in ["Content-Length: 99999999999\r\n\r\n{}", "Content-Length: 9\r\n\r\n{}", "\r\n{}", "Content-Length: 2\r\n\r\n}{"] {
            assert!(read_message(&mut bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn places() {
        // The hat is one character, and two units.
        let text = "ab\n\u{1F3A9}é x\n";
        assert_eq!(position(text, 0), (0, 0));
        assert_eq!(position(text, 5), (1, 3));
        assert_eq!(position(text, 99), (2, 0));
        #[cfg(unix)]
        {
            let p = Path::new("/a b/é%/c.rs");
            assert_eq!(to_uri(p), "file:///a%20b/%C3%A9%25/c.rs");
            assert_eq!(from_uri(&to_uri(p)).unwrap(), p);
        }
        assert!(from_uri("https://a").is_none() && from_uri("file:///%4").is_none() && from_uri("file:///%FF").is_none());
    }

    #[test]
    fn suggestions_replace_the_right_text() {
        let list = json!({ "items": [
            { "label": "spawn(..)", "kind": 2, "filterText": "spawn", "textEdit": { "range": { "start": { "line": 0, "character": 4 }, "end": { "line": 0, "character": 6 } }, "newText": "spawn" } },
            { "label": "spin" },
            { "no": "label" },
        ] });
        // The hat takes two units, so the word begins at 4 there and at 3 here.
        let i = items(&list, 5, "\u{1F3A9}a.sp");
        assert_eq!(i.len(), 2);
        assert_eq!((i[0].start, i[0].insert.as_str(), i[0].kind), (3, "spawn", Kind::Function));
        assert_eq!((i[1].start, i[1].insert.as_str()), (3, "spin"));
    }

    /// A server that the test speaks for, and what it is told.
    pub fn fake(ed: &mut Editor, d: &CodeDoc) -> (Lsp, Sender<Value>, Receiver<Value>) {
        let ((out, told), (say, inbox)) = (channel(), channel());
        let mut s = Server::new(ed.project.root.clone(), out, inbox);
        s.request("initialize", json!({}), Ask::Start);
        let mut l = Lsp { wanted: true, servers: [Some(s), None], ..Default::default() };
        ed.live = true;
        say.send(json!({ "id": 1, "result": { "capabilities": { "completionProvider": { "triggerCharacters": [".", ":"] } } } })).unwrap();
        l.update(ed, [d].into_iter());
        let methods: Vec<_> = told.try_iter().map(|m| m["method"].as_str().unwrap().to_string()).collect();
        assert_eq!(methods, ["initialize", "initialized", "textDocument/didOpen"]);
        (l, say, told)
    }

    #[test]
    fn a_conversation() {
        let (mut ed, _t) = crate::core::tests::editor("lsp", false);
        let mut d = CodeDoc::open(&ed.project.root, "code/src/lib.rs").unwrap();
        let (mut l, say, told) = fake(&mut ed, &d);
        let uri = to_uri(&ed.project.root.join("code/src/lib.rs"));

        // Changes are sent once, and before questions about them.
        d.text = "Tr".into();
        d.rev += 1;
        l.sync(&d);
        l.sync(&d);
        l.suggest(&d, 0, 1);
        l.suggest(&d, 0, 2);
        let m: Vec<Value> = told.try_iter().collect();
        assert_eq!(m.iter().map(|m| m["method"].as_str().unwrap()).collect::<Vec<_>>(), ["textDocument/didChange", "textDocument/completion", "$/cancelRequest", "textDocument/completion"]);
        assert_eq!(m[0]["params"]["contentChanges"][0]["text"], "Tr");
        assert_eq!(m[3]["params"]["position"], json!({ "line": 0, "character": 2 }));

        // The first question does not matter any more.
        say.send(json!({ "id": m[1]["id"], "result": [{ "label": "old" }] })).unwrap();
        l.update(&mut ed, [&d].into_iter());
        assert!(l.list.is_none());
        say.send(json!({ "id": m[3]["id"], "result": [{ "label": "Transform" }] })).unwrap();
        // Mistakes: hints are left out, and files that are not open.
        let mistake = |severity: u32| json!({ "severity": severity, "message": "no\nmore", "range": { "start": { "line": 2, "character": 0 } } });
        let mut unsure = mistake(1);
        unsure["message"] = "expected usize, found {unknown}".into();
        say.send(json!({ "method": "textDocument/publishDiagnostics", "params": { "uri": uri, "diagnostics": [mistake(1), mistake(4), unsure] } })).unwrap();
        say.send(json!({ "method": "textDocument/publishDiagnostics", "params": { "uri": "file:///x.rs", "diagnostics": [mistake(1)] } })).unwrap();
        // Whatever it asks gets an answer, and nonsense does no harm.
        say.send(json!({ "id": "a", "method": "window/workDoneProgress/create" })).unwrap();
        for bad in [json!(null), json!([]), json!({ "id": 77, "result": 1 }), json!({ "method": "textDocument/publishDiagnostics" }), json!({ "method": "$/progress", "params": 3 })] {
            say.send(bad).unwrap();
        }
        l.update(&mut ed, [&d].into_iter());
        assert_eq!(l.list.as_ref().unwrap().items[0].label, "Transform");
        assert_eq!(l.issues().map(|i| (i.line, i.message.as_str(), i.error)).collect::<Vec<_>>(), [(3, "no", true)]);
        assert_eq!(told.try_iter().collect::<Vec<_>>(), [json!({ "jsonrpc": "2.0", "id": "a", "result": null })]);

        // Definitions, here and elsewhere.
        for (at, path) in [(uri.as_str(), "code/src/lib.rs"), ("file:///lib/core.rs", "/lib/core.rs")] {
            l.find_definition(&d, 0);
            let id = told.try_iter().last().unwrap()["id"].clone();
            say.send(json!({ "id": id, "result": [{ "uri": at, "range": { "start": { "line": 4, "character": 0 } } }] })).unwrap();
            l.update(&mut ed, [&d].into_iter());
            if cfg!(unix) {
                assert_eq!(l.go_to.take().unwrap(), (path.to_string(), 5));
            }
        }

        // When it stops, that is said once, and nothing it said remains.
        drop(say);
        l.update(&mut ed, [&d].into_iter());
        l.update(&mut ed, [&d].into_iter());
        assert!(l.issues().next().is_none() && !l.busy());
        let log = &ed.app.world.resource::<dumb_engine::Log>().unwrap().lines;
        assert_eq!(log.iter().filter(|l| l.1.contains("rust-analyzer")).count(), 1);
        // Without files there is no server.
        l.update(&mut ed, std::iter::empty::<&CodeDoc>());
        assert!(l.servers[0].is_none());
    }
}

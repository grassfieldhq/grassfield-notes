//! Two-way sync of notes with a GitHub (or any git) repository, using the `git` program.
//!
//! Each note is one Markdown file `notes/<id>-<title>.md` with a small header holding its
//! dates and flags; attachments go to `attachments/<id>/`.
//!
//! What each note was after the last sync is remembered (`SyncBase`), so a sync knows which
//! side changed it. A note changed on one side only is taken from that side; when both
//! changed it, the newest edit wins and the other one is kept as a separate note. A note
//! erased on the other side goes to the trash here. The memory belongs to one repository
//! and branch, and starts empty for another one.
//!
//! The local copy (`sync-repo/`) is only a working folder: it is brought back to what the
//! server has before each sync, and made again when it is damaged. Files of the repository
//! that are not notes are left alone.
//!
//! The repository is shared with other people and computers, so its content is untrusted:
//! - git runs with `core.symlinks=false`, so a committed link is checked out as a small
//!   plain file holding the link's text, never as a link;
//! - every file read from the repository is checked with lstat and opened with
//!   O_NOFOLLOW (only regular files are accepted), and its real path must stay inside the
//!   repository folder: a link left by an older checkout is never followed either;
//! - every file written into the repository or the library replaces its target with an
//!   atomic rename (a link at that name is replaced, never written through), and the
//!   folders written into are checked to be real folders first.

use crate::i18n::{trf, trn};
use crate::model::{fingerprint, now, Attachment, Library, Note, SyncBase, SyncSettings};
use crate::safefs::{self, Links};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// What to do when a sync would put a large part of the notes in the trash.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mass {
    /// stop and ask
    #[default]
    Ask,
    /// they were erased on purpose
    Accept,
    /// keep them, and send them to the repository again
    Refuse,
}

/// What one sync starts from.
#[derive(Clone, Default)]
pub struct Input {
    pub settings: SyncSettings,
    pub notes: Vec<Note>,
    pub synced_ids: BTreeSet<u64>,
    pub base: BTreeMap<u64, SyncBase>,
    pub erased: BTreeSet<u64>,
    pub mass: Mass,
}

impl Input {
    pub fn of(lib: &Library, mass: Mass) -> Input {
        let mut inp = Input {
            settings: lib.settings.sync.clone(),
            notes: lib.notes.clone(),
            synced_ids: lib.synced_ids.clone(),
            base: lib.synced_base.clone(),
            erased: lib.sync_erased.clone(),
            mass,
        };
        // what is remembered about another repository says nothing about this one: without
        // this, every note missing from the new repository would look erased there
        if lib.synced_with != inp.settings.target() {
            inp.synced_ids.clear();
            inp.base.clear();
            inp.settings.last_sync = 0;
        }
        inp
    }
}

/// A note at one moment, to notice edits made while a sync runs.
type Version = (i64, i64, u64, Vec<String>);

fn version(n: &Note) -> Version {
    (n.modified, n.state_modified, fingerprint(&n.text), n.attachments.iter().map(|a| a.name.clone()).collect())
}

/// What a finished sync changes in the library.
#[derive(Default)]
pub struct Merge {
    /// Notes added or changed on the other side.
    pub upserts: Vec<Note>,
    /// Notes erased on the other side.
    pub deletes: Vec<u64>,
    /// The person was asked about them, and said to put them in the trash.
    to_trash: bool,
    /// Documents that came from the repository: (note, file name).
    taken: BTreeSet<(u64, String)>,
    synced_ids: BTreeSet<u64>,
    base: BTreeMap<u64, SyncBase>,
    /// Each local note when the sync started.
    start: HashMap<u64, Version>,
    started: i64,
    target: String,
}

#[derive(Default)]
pub struct Outcome {
    pub ok: bool,
    pub message: String,
    pub merge: Option<Merge>,
    /// The token read from the keyring for this sync, kept in memory for the next ones.
    pub token: Option<String>,
    /// Nothing was done: this many notes would go to the trash, the user decides.
    pub ask: Option<usize>,
}

pub struct Job {
    rx: Receiver<Outcome>,
}

impl Job {
    pub fn poll(&self) -> Option<Outcome> {
        match self.rx.try_recv() {
            Ok(o) => Some(o),
            Err(TryRecvError::Empty) => None,
            // the sync thread ended without an answer: never wait for it forever
            Err(TryRecvError::Disconnected) => Some(Outcome {
                message: crate::i18n::tr("La synchronisation s’est arrêtée sans terminer. Réessayez.").into(),
                ..Default::default()
            }),
        }
    }
}

pub fn repo_dir() -> PathBuf {
    Library::data_dir().join("sync-repo")
}

/// Set when git runs this program to ask for credentials.
pub const ASKPASS_ENV: &str = "GRASSFIELD_NOTES_ASKPASS";
/// The path of the file holding the token (never the token itself).
const TOKEN_FILE_ENV: &str = "GRASSFIELD_NOTES_TOKEN_FILE";
/// Version 1.0.1 drafts passed the token itself in this variable; it is always cleared.
const OLD_TOKEN_ENV: &str = "GRASSFIELD_NOTES_GIT_TOKEN";
const HOST_ENV: &str = "GRASSFIELD_NOTES_GIT_HOST";

/// How git signs in for one sync: the token, and the only server it may be given to.
pub(crate) struct Auth {
    token: String,
    host: String,
    /// where the askpass helper reads the token during this sync
    file: Option<TokenFile>,
}

/// The token, for the askpass helper only: a 0600 file in a 0700 folder of the user's
/// runtime directory (or of the private data folder), removed when the sync ends. git and
/// the programs it starts (hooks, filters, ssh) only ever see the file's path.
pub(crate) struct TokenFile {
    path: PathBuf,
}

impl TokenFile {
    fn create(token: &str) -> std::io::Result<TokenFile> {
        // the runtime directory first (memory only, private to the user), else the data folder
        let mut last = std::io::Error::other("no private folder");
        for base in dirs::runtime_dir().into_iter().chain([Library::data_dir()]) {
            match Self::create_in(&base.join("grassfield-notes"), token) {
                Ok(f) => return Ok(f),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn create_in(dir: &Path, token: &str) -> std::io::Result<TokenFile> {
        let dir = dir.to_path_buf();
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&dir)?;
        if !safefs::is_real_dir(&dir) {
            return Err(std::io::Error::other("not a folder"));
        }
        #[cfg(unix)]
        {
            // a folder anyone else could enter is not used
            use std::os::unix::fs::MetadataExt;
            let meta = std::fs::symlink_metadata(&dir)?;
            if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
                return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "token folder is not private"));
            }
        }
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = dir.join(format!("askpass-{}-{seq}", std::process::id()));
        safefs::write_new(&path, token.as_bytes(), 0o600)?;
        Ok(TokenFile { path })
    }
}

impl Drop for TokenFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The token the askpass helper was pointed at.
fn token_from_file(path: &Path) -> String {
    safefs::read_regular(path, Links::Refuse, 64 * 1024)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .unwrap_or_default()
}

/// What kind of address a repository has.
#[derive(Debug, PartialEq)]
enum RemoteKind {
    /// https: the only kind that ever receives the token (its server, lowercase)
    Https(String),
    /// ssh:// or git@host:path: the user's SSH key signs in
    Ssh,
    /// a folder on this computer (or file://): nothing travels over a network
    Local,
    /// http://, git:// and every other scheme: refused, they would send notes (and
    /// possibly the token) in clear text
    Refused(String),
}

fn remote_kind(url: &str) -> RemoteKind {
    let u = url.trim();
    if let Some((scheme, _)) = u.split_once("://") {
        return match scheme.to_ascii_lowercase().as_str() {
            "https" => RemoteKind::Https(url_host(u)),
            "ssh" | "git+ssh" | "ssh+git" => RemoteKind::Ssh,
            "file" => RemoteKind::Local,
            other => RemoteKind::Refused(other.to_string()),
        };
    }
    // git's "host:path" form is SSH when a ':' comes before any '/'; a single letter is a
    // Windows drive ("C:\notes")
    match u.find(':') {
        Some(i) if i > 1 && !u[..i].contains('/') => RemoteKind::Ssh,
        _ => RemoteKind::Local,
    }
}

/// The server of an https address ("github.com" in "https://github.com/a/b.git").
fn url_host(url: &str) -> String {
    let rest = url.trim().split_once("://").map(|(_, r)| r).unwrap_or("");
    let authority = rest.split('/').next().unwrap_or("");
    authority.rsplit('@').next().unwrap_or("").to_ascii_lowercase()
}

/// The askpass helper: git asks "Username for '…':" then "Password for '…':". The token is
/// read from the private file named in the environment: it is never on a command line that
/// `ps` shows to everyone, nor in the environment of the programs git starts.
pub fn askpass(prompt: &str) -> i32 {
    let env = |k| std::env::var(k).unwrap_or_default();
    let token = std::env::var_os(TOKEN_FILE_ENV).map(|p| token_from_file(Path::new(&p))).unwrap_or_default();
    match askpass_answer(prompt, &token, &env(HOST_ENV)) {
        Some(answer) => {
            println!("{answer}");
            0
        }
        None => 1,
    }
}

/// The answer to one of git's questions, only over https and only for the repository's own
/// server: a plain http:// prompt, a prompt without a scheme, another server (a git-lfs
/// server named by the repository, a redirect) all get nothing.
fn askpass_answer(prompt: &str, token: &str, host: &str) -> Option<String> {
    // "Password for 'https://x-access-token@github.com': "
    let asked = prompt.split('\'').nth(1)?;
    let (scheme, _) = asked.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") || host.is_empty() || url_host(asked) != host {
        return None;
    }
    if prompt.starts_with("Username") {
        Some("x-access-token".to_string())
    } else if prompt.starts_with("Password") {
        Some(token.to_string())
    } else {
        None
    }
}

/// The steps that talk to the server.
const NETWORK: [&str; 3] = ["ls-remote", "fetch", "push"];

/// The git command for one step of a sync.
fn git_command(dir: &Path, args: &[&str], auth: &Auth) -> std::process::Command {
    let mut c = crate::platform::command("git");
    c.current_dir(dir)
        // a link committed to the repository is checked out as a plain file, never as a link
        .args(["-c", "core.symlinks=false"])
        // note files are written and read byte for byte: no line-ending conversion (Git for Windows turns
        // core.autocrlf on by default, which checked them out with CRLF)
        .args(["-c", "core.autocrlf=false", "-c", "core.eol=lf"])
        // the user's own git settings may sign every commit (which fails without a key at
        // hand) or run hooks: neither belongs in this private working copy
        .args(["-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false"])
        // a server that stops answering is given up after a minute
        .args(["-c", "http.lowSpeedLimit=1", "-c", "http.lowSpeedTime=60"])
        // git's messages in English, whatever the computer's language: some are read here
        .env("LC_ALL", "C");
    c.env_remove(OLD_TOKEN_ENV).env_remove(TOKEN_FILE_ENV);
    // this copy and no other: without it, a damaged copy would send git looking for a
    // repository in the folders above, and the sync would then reset somebody else's work
    // (git is started in it, and the path of the notes may be relative)
    c.env("GIT_DIR", ".git").env("GIT_WORK_TREE", ".");
    for v in [
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_NAMESPACE",
    ] {
        c.env_remove(v);
    }
    // only the steps that talk to the server may sign in, and only through the file
    let network = args.first().is_some_and(|a| NETWORK.contains(a));
    if let (true, Some(file)) = (network, &auth.file) {
        if let Ok(exe) = std::env::current_exe() {
            // no credential helper may store the token (some write it to a plain file)
            c.args(["-c", "credential.helper="])
                .env("GIT_ASKPASS", exe)
                .env(ASKPASS_ENV, "1")
                .env(TOKEN_FILE_ENV, &file.path)
                .env(HOST_ENV, &auth.host);
        }
    }
    // large-file servers named by the repository are never contacted
    c.env("GIT_LFS_SKIP_SMUDGE", "1");
    // SSH: an unknown host key is refused, never accepted on first use. The user checks
    // the server's fingerprint once in a terminal (`ssh -T git@github.com`), which adds it
    // to ~/.ssh/known_hosts; see SECURITY.md.
    c.args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env(
            "GIT_SSH_COMMAND",
            "ssh -o BatchMode=yes -o StrictHostKeyChecking=yes -o ConnectTimeout=30 -o ServerAliveInterval=15 -o ServerAliveCountMax=4",
        );
    c
}

/// A clearer message for an SSH server whose key is not known yet.
fn explain(err: &str, url: &str) -> String {
    if err.contains("Host key verification failed")
        || err.contains("No ED25519 host key is known")
        || err.contains("host key is known")
    {
        let host = url.split('@').nth(1).and_then(|h| h.split([':', '/']).next()).unwrap_or("github.com");
        return crate::i18n::trf(
            "La clé du serveur {host} n’est pas encore connue de cet ordinateur. Ouvrez un terminal, lancez « ssh -T git@{host} », vérifiez que l’empreinte affichée est celle publiée par le service, répondez « yes », puis synchronisez de nouveau.",
            &[("host", &host)],
        );
    }
    err.trim().to_string()
}

/// Largest note file read from the repository.
const MAX_NOTE_BYTES: u64 = 16 * 1024 * 1024;
/// Largest attachment copied between the repository and the library.
const MAX_ATTACHMENT_BYTES: u64 = 512 * 1024 * 1024;
/// Mode of files written by the sync (the data folder itself is private).
const FILE_MODE: u32 = 0o600;

/// Longest a step may take: talking to the server (large documents over a slow line), and
/// working in the local copy.
const NETWORK_LIMIT: Duration = Duration::from_secs(20 * 60);
const LOCAL_LIMIT: Duration = Duration::from_secs(5 * 60);

#[derive(Debug)]
enum GitError {
    /// git could not be started
    Missing(String),
    /// git did not finish in time and was stopped
    Timeout,
    Failed(String),
}

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GitError::Missing(e) => {
                f.write_str(&crate::i18n::trf("git est introuvable sur cet ordinateur ({e})", &[("e", e)]))
            }
            GitError::Timeout => f.write_str(crate::i18n::tr("git ne répond plus : l’opération a été arrêtée")),
            GitError::Failed(e) => f.write_str(e.trim()),
        }
    }
}

/// Run a command to its end or stop it (and the programs it started) after `limit`.
/// Returns whether it succeeded, and what it wrote.
fn run_within(mut cmd: std::process::Command, limit: Duration) -> Result<(bool, String, String), GitError> {
    use std::io::Read;
    use std::process::Stdio;
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // git leaves the network to other programs (ssh, git-remote-https): one group for all
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd.spawn().map_err(|e| GitError::Missing(e.to_string()))?;
    fn drain(pipe: Option<impl Read + Send + 'static>) -> Receiver<Vec<u8>> {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut out = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut out);
            }
            let _ = tx.send(out);
        });
        rx
    }
    let (out, err) = (drain(child.stdout.take()), drain(child.stderr.take()));
    let start = Instant::now();
    let mut pause = Duration::from_millis(2);
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() < limit => {
                std::thread::sleep(pause);
                pause = (pause * 2).min(Duration::from_millis(100));
            }
            _ => {
                #[cfg(unix)]
                // SAFETY: a plain signal to the process group made just above
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err(GitError::Timeout);
            }
        }
    };
    // (a program left behind by git could keep a pipe open: don't wait for it either)
    let text = |rx: Receiver<Vec<u8>>| {
        let bytes = rx.recv_timeout(Duration::from_secs(10)).unwrap_or_default();
        String::from_utf8_lossy(&bytes).to_string()
    };
    Ok((status.success(), text(out), text(err)))
}

fn git(dir: &Path, args: &[&str], auth: &Auth) -> Result<String, GitError> {
    let limit = if args.first().is_some_and(|a| NETWORK.contains(a)) { NETWORK_LIMIT } else { LOCAL_LIMIT };
    let (ok, stdout, stderr) = run_within(git_command(dir, args, auth), limit)?;
    let token = auth.token.as_str();
    let hide = |s: String| if token.is_empty() { s } else { s.replace(token, "•••") };
    let (stdout, stderr) = (hide(stdout), hide(stderr));
    if ok {
        Ok(stdout)
    } else {
        Err(GitError::Failed(if stderr.trim().is_empty() { stdout } else { stderr }))
    }
}

fn slug(title: &str) -> String {
    let s: String = title.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    s.chars().take(48).collect()
}

pub fn to_file(n: &Note) -> String {
    let names: Vec<String> = n.attachments.iter().map(|a| a.name.replace('\n', " ")).collect();
    // only written once used, so older versions of the app keep writing the same file
    let state = if n.state_modified > 0 { format!("state: {}\n", n.state_modified) } else { String::new() };
    format!(
        "---\nid: {}\ncreated: {}\nmodified: {}\npinned: {}\narchived: {}\ntrashed: {}\n{state}attachments: {}\n---\n{}",
        n.id,
        n.created,
        n.modified,
        n.pinned,
        n.archived,
        n.trashed,
        serde_json::to_string(&names).unwrap_or_else(|_| "[]".into()),
        n.text
    )
}

/// A plain file name (no folders, no "..") — repository content is never trusted to point elsewhere.
pub fn safe_file_name(name: &str) -> Option<String> {
    let base = std::path::Path::new(name).file_name()?.to_str()?;
    let ok = base == name && !base.is_empty() && base != "." && base != ".." && !base.contains(['/', '\\']);
    ok.then(|| base.to_string())
}

fn safe_branch(b: &str) -> bool {
    !b.is_empty()
        && !b.starts_with('-')
        && !b.contains("..")
        && b.chars().all(|c| c.is_ascii_alphanumeric() || "._/-".contains(c))
}

pub fn from_file(s: &str) -> Option<Note> {
    // a file a git with core.autocrlf checked out earlier (Windows) has CRLF line ends
    let lf;
    let s = if s.starts_with("---\r\n") {
        lf = s.replace("\r\n", "\n");
        lf.as_str()
    } else {
        s
    };
    let rest = s.strip_prefix("---\n")?;
    let end = rest.find("\n---\n")?;
    let header = &rest[..end];
    let text = rest[end + 5..].to_string();
    let mut map = BTreeMap::new();
    for l in header.lines() {
        if let Some((k, v)) = l.split_once(':') {
            map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    let num = |k: &str| map.get(k).and_then(|v| v.parse::<i64>().ok());
    let flag = |k: &str| map.get(k).map(|v| v == "true").unwrap_or(false);
    let names: Vec<String> = map.get("attachments").and_then(|v| serde_json::from_str(v).ok()).unwrap_or_default();
    Some(Note {
        id: map.get("id")?.parse().ok()?,
        created: num("created").unwrap_or(0),
        modified: num("modified").unwrap_or(0),
        pinned: flag("pinned"),
        archived: flag("archived"),
        trashed: flag("trashed"),
        state_modified: num("state").unwrap_or(0),
        attachments: names
            .into_iter()
            .filter_map(|name| safe_file_name(&name))
            .map(|name| Attachment { name, text: String::new(), read: false })
            .collect(),
        text,
    })
}

/// A regular file of the repository, given as a path relative to it, when it is safe to
/// read: every folder on the way is a real folder (no link), the file itself is a regular
/// file (lstat, no link), and its real path stays inside the repository.
fn repo_file(root: &Path, dir: &Path, parts: &[&str]) -> Option<PathBuf> {
    let mut p = dir.to_path_buf();
    for (i, part) in parts.iter().enumerate() {
        safe_file_name(part)?;
        p.push(part);
        let meta = std::fs::symlink_metadata(&p).ok()?;
        let last = i + 1 == parts.len();
        if (last && !meta.is_file()) || (!last && !meta.is_dir()) {
            return None;
        }
    }
    safefs::is_inside(root, &p).then_some(p)
}

/// What the repository holds.
#[derive(Default)]
pub(crate) struct Remote {
    /// each note, and the name of its file in `notes/`
    pub notes: BTreeMap<u64, (Note, String)>,
    /// other files holding a note that is already in `notes` (a merge made by hand)
    pub twice: Vec<(Note, String)>,
    /// files that look like notes but cannot be read, with the id their name gives
    pub unreadable: Vec<(Option<u64>, String)>,
    /// the branch exists on the server
    pub exists: bool,
}

/// The id at the start of a note's file name ("123-title.md").
fn id_in_name(name: &str) -> Option<u64> {
    let digits = name.bytes().take_while(|b| b.is_ascii_digit()).count();
    let rest = &name[digits..];
    (rest.starts_with('-') || rest.starts_with('.')).then(|| name[..digits].parse().ok()).flatten()
}

pub(crate) fn read_remote(dir: &Path) -> Remote {
    let mut out = Remote { exists: true, ..Default::default() };
    let Ok(root) = dir.canonicalize() else { return out };
    if !safefs::is_real_dir(&dir.join("notes")) {
        return out;
    }
    let Ok(rd) = std::fs::read_dir(dir.join("notes")) else { return out };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.to_lowercase().ends_with(".md") {
            continue; // not a note: left alone
        }
        let note = repo_file(&root, dir, &["notes", &name])
            .and_then(|p| safefs::read_regular(&p, Links::Refuse, MAX_NOTE_BYTES).ok())
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|t| from_file(&t));
        match note {
            Some(n) => match out.notes.remove(&n.id) {
                Some(other) => {
                    let (new, old) =
                        if n.modified > other.0.modified { ((n, name), other) } else { (other, (n, name)) };
                    out.notes.insert(new.0.id, new);
                    out.twice.push(old);
                }
                None => {
                    out.notes.insert(n.id, (n, name));
                }
            },
            None => {
                // a file without an id in its name is somebody's own document, not a damaged note
                if let Some(id) = id_in_name(&name) {
                    out.unreadable.push((Some(id), name));
                }
            }
        }
    }
    out
}

/// Where a document of a note is read from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Side {
    Here,
    There,
}

/// A second version of a note, kept as a note of its own.
pub(crate) struct Copy {
    pub note: Note,
    /// the note it comes from, and the side its documents are on
    from: u64,
    side: Side,
}

/// What a sync does on each side.
#[derive(Default)]
pub(crate) struct Plan {
    pub upserts: Vec<Note>,
    pub deletes: Vec<u64>,
    /// the notes of the repository after the sync
    pub notes: BTreeMap<u64, Note>,
    pub copies: Vec<Copy>,
    /// documents taken from the repository; the others go there from here
    pub take: BTreeSet<(u64, String)>,
    base: BTreeMap<u64, SyncBase>,
}

/// Decide what changes on each side. `file` gives the fingerprint of a document on one
/// side (None when it is not there), so that this function reads nothing itself.
pub(crate) fn merge(inp: &Input, remote: &Remote, file: &dyn Fn(Side, u64, &str) -> Option<u64>) -> Plan {
    let mut plan = Plan::default();
    let last_sync = inp.settings.last_sync;
    let local: HashMap<u64, &Note> = inp.notes.iter().map(|n| (n.id, n)).collect();
    let base = |id: &u64| inp.base.get(id);
    let mut lost: Vec<(Note, Side)> = remote.twice.iter().map(|(n, _)| (n.clone(), Side::There)).collect();

    for (id, (r, _)) in &remote.notes {
        let Some(l) = local.get(id) else {
            // erased here since the last sync, unless it was edited there in the meantime
            let edited = match base(id) {
                Some(b) => b.text != fingerprint(&r.text),
                None => r.modified > last_sync,
            };
            if !inp.synced_ids.contains(id) || edited {
                for a in &r.attachments {
                    plan.take.insert((*id, a.name.clone()));
                }
                plan.upserts.push(r.clone());
                plan.notes.insert(*id, r.clone());
            }
            continue;
        };
        let same = l.text == r.text;
        // who changed the text since the last sync (without a memory of it, the dates say)
        let (here, there) = match base(id) {
            Some(b) => (fingerprint(&l.text) != b.text, fingerprint(&r.text) != b.text),
            None => (l.modified > last_sync, r.modified > last_sync),
        };
        let theirs = match (same, here, there) {
            (false, false, true) => true,
            (false, true, false) => false,
            // both changed it: the newest wins, the other one becomes a note of its own
            (false, true, true) => {
                let theirs = r.modified > l.modified;
                lost.push(if theirs { ((*l).clone(), Side::Here) } else { (r.clone(), Side::There) });
                theirs
            }
            // changed on the server without a new date
            (false, false, false) => r.modified >= l.modified,
            (true, ..) => r.modified > l.modified,
        };
        // pinned, archived, in the trash: the last change wins, whatever happened to the text;
        // with the same date on both sides, the repository does, so that all computers agree
        let both;
        let state = match r.state_modified.cmp(&l.state_modified) {
            std::cmp::Ordering::Greater => r,
            std::cmp::Ordering::Less => l,
            // changed by a version that did not write the date down: what was set anywhere is kept
            std::cmp::Ordering::Equal if r.state_modified == 0 && r.modified == l.modified => {
                both = Note {
                    pinned: l.pinned || r.pinned,
                    archived: l.archived || r.archived,
                    trashed: l.trashed || r.trashed,
                    ..Note::clone(r)
                };
                &both
            }
            std::cmp::Ordering::Equal if theirs || r.modified == l.modified => r,
            std::cmp::Ordering::Equal => l,
        };
        let text = if theirs { r } else { l };
        let mut merged = Note {
            id: *id,
            text: text.text.clone(),
            created: text.created,
            modified: text.modified,
            pinned: state.pinned,
            archived: state.archived,
            trashed: state.trashed,
            state_modified: state.state_modified,
            attachments: Vec::new(),
        };
        // a document on one side only was added there, or removed on the other side
        let known = |name: &str| base(id).is_some_and(|b| b.attachments.contains_key(name));
        let (first, second) = if theirs { (r, *l) } else { (*l, r) };
        for a in first.attachments.iter().chain(&second.attachments) {
            if merged.attachments.iter().any(|m| m.name == a.name) {
                continue;
            }
            let ours = l.attachments.iter().find(|x| x.name == a.name);
            let on_both = ours.is_some() && r.attachments.iter().any(|x| x.name == a.name);
            if !on_both && known(&a.name) {
                continue;
            }
            // the picture itself may have changed on either side (cropped, redrawn)
            let (fl, fr) = (file(Side::Here, *id, &a.name), file(Side::There, *id, &a.name));
            let was = base(id).and_then(|b| b.attachments.get(&a.name)).copied();
            let take = match (fl, fr) {
                (_, None) => false,
                (None, Some(_)) => true,
                (Some(x), Some(y)) if x == y => false,
                (Some(x), Some(_)) if Some(x) == was => true,
                (Some(_), Some(y)) if Some(y) == was => false,
                // both changed it: the last change of the note wins, whoever wrote its text
                _ => r.modified > l.modified,
            };
            if take {
                plan.take.insert((*id, a.name.clone()));
            }
            merged.attachments.push(match ours {
                Some(o) if !take => o.clone(), // keep the text already read here
                _ => Attachment { name: a.name.clone(), text: String::new(), read: false },
            });
        }
        if to_file(&merged) != to_file(l)
            || merged.attachments.iter().any(|a| plan.take.contains(&(*id, a.name.clone())))
        {
            plan.upserts.push(merged.clone());
        }
        plan.notes.insert(*id, merged);
    }

    for l in &inp.notes {
        if remote.notes.contains_key(&l.id) {
            continue;
        }
        let there = remote.unreadable.iter().any(|(id, _)| *id == Some(l.id));
        if remote.exists && !there && inp.synced_ids.contains(&l.id) {
            let edited = match base(&l.id) {
                Some(b) => b.text != fingerprint(&l.text),
                None => l.modified > last_sync,
            };
            let restored = l.state_modified > last_sync && !l.trashed;
            if !edited && !restored && inp.mass != Mass::Refuse {
                plan.deletes.push(l.id); // erased on the other side
                continue;
            }
        } else if inp.erased.contains(&l.id) && l.trashed {
            continue; // erased elsewhere, still in the trash here: not sent back
        } else if !remote.notes.is_empty() && crate::model::is_untouched_sample(l) {
            continue; // the example notes of a second computer
        }
        plan.notes.insert(l.id, l.clone());
    }

    // the versions that did not win, as notes of their own
    let mut next = (chrono::Local::now().timestamp_millis().max(0) as u64).saturating_mul(16);
    for (n, side) in lost {
        while next == 0
            || local.contains_key(&next)
            || plan.notes.contains_key(&next)
            || remote.notes.contains_key(&next)
        {
            next = next.wrapping_add(1);
        }
        if plan.notes.values().any(|k| k.text == n.text) {
            continue;
        }
        let note = other_version(&n, next);
        for a in &note.attachments {
            plan.take.insert((next, a.name.clone()));
        }
        plan.upserts.push(note.clone());
        plan.notes.insert(next, note.clone());
        plan.copies.push(Copy { note, from: n.id, side });
    }

    // what each note is after this sync, for the next one
    for (id, n) in &plan.notes {
        let mut b = SyncBase { text: fingerprint(&n.text), ..Default::default() };
        let from = plan.copies.iter().find(|c| c.note.id == *id).map(|c| (c.from, c.side));
        for a in &n.attachments {
            let (src, side) = match from {
                Some(f) => f,
                None if plan.take.contains(&(*id, a.name.clone())) => (*id, Side::There),
                None => (*id, Side::Here),
            };
            b.attachments.insert(a.name.clone(), file(side, src, &a.name).unwrap_or(0));
        }
        plan.base.insert(*id, b);
    }
    plan
}

/// The version of a note that lost to a newer one: a note of its own, named after its date.
fn other_version(n: &Note, id: u64) -> Note {
    let date = crate::model::format_full_date(n.modified);
    let what = crate::i18n::trf("(autre version, {date})", &[("date", &date)]);
    let title =
        n.text.lines().find(|l| !l.trim().is_empty()).filter(|l| !crate::model::strip_markdown_line(l).is_empty());
    let text = match title {
        Some(line) => {
            let at = line.as_ptr() as usize - n.text.as_ptr() as usize + line.trim_end().len();
            format!("{} {what}{}", &n.text[..at], &n.text[at..])
        }
        None => format!("# {what}\n\n{}", n.text),
    };
    let fresh = |a: &Attachment| Attachment { name: a.name.clone(), text: String::new(), read: false };
    Note {
        id,
        text,
        pinned: false,
        modified: now(),
        state_modified: 0,
        attachments: n.attachments.iter().map(fresh).collect(),
        ..n.clone()
    }
}

/// Copy a document (and the strokes of a sketch) to a folder. A file already the same is
/// left as it is; strokes that no longer go with the picture are removed.
fn copy_document(from: &dyn Fn(&str) -> Option<PathBuf>, dst: &Path, name: &str) -> bool {
    let side = crate::sketch::sidecar_name(name);
    let put = |name: &str| -> bool {
        let Some(src) = from(name) else { return false };
        let dst = dst.join(name);
        if file_print(&src).is_some_and(|f| Some(f) == file_print(&dst)) {
            return true;
        }
        safefs::copy_regular(&src, Links::Refuse, &dst, MAX_ATTACHMENT_BYTES, FILE_MODE).is_ok()
    };
    if !put(name) {
        return false;
    }
    if !put(&side) {
        let _ = safefs::remove_any(&dst.join(side));
    }
    true
}

/// The fingerprint of a regular file's content.
fn file_print(path: &Path) -> Option<u64> {
    use std::io::Read;
    let mut f = safefs::open_regular(path, Links::Refuse).ok()?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    loop {
        match f.read(&mut buf).ok()? {
            0 => return Some(h),
            n => {
                // eight bytes at a time: documents may weigh hundreds of megabytes
                for c in buf[..n].chunks(8) {
                    let mut w = [0u8; 8];
                    w[..c.len()].copy_from_slice(c);
                    h = (h ^ u64::from_le_bytes(w)).wrapping_mul(0x0100_0000_01b3).rotate_left(23);
                }
                h ^= n as u64;
            }
        }
    }
}

/// A document in the library's folder of a note.
fn library_file(id: u64, name: &str) -> Option<PathBuf> {
    safe_file_name(name)?;
    let p = Library::attachment_dir(id).join(name);
    safefs::open_regular(&p, Links::Refuse).ok().map(|_| p)
}

/// Bring the documents taken from the repository into the library, but for those that are no
/// longer what they were (`before`) when the two sides were compared: a sketch drawn again
/// since then stays, and the next sync sends it.
pub(crate) fn bring_in_attachments(
    dir: &Path,
    take: &BTreeSet<(u64, String)>,
    before: &HashMap<(bool, u64, String), Option<u64>>,
) {
    let Ok(root) = dir.canonicalize() else { return };
    for (id, name) in take {
        let sid = id.to_string();
        if repo_file(&root, dir, &["attachments", &sid, name]).is_none() {
            continue;
        }
        let print = library_file(*id, name).and_then(|p| file_print(&p));
        if before.get(&(true, *id, name.clone())).is_some_and(|was| *was != print) {
            continue;
        }
        let dst = Library::attachment_dir(*id);
        if std::fs::create_dir_all(&dst).is_err() || !safefs::is_real_dir(&dst) {
            continue;
        }
        copy_document(&|n| repo_file(&root, dir, &["attachments", &sid, n]), &dst, name);
    }
}

/// Folder of the repository where files that could not be read as notes are kept.
const ASIDE: &str = "illisible";

/// Write the merged notes and their documents into the repository folder. Only the notes'
/// own files are touched: anything else in the repository stays as it is. Returns the
/// unreadable files that were put aside.
pub(crate) fn write_repo(dir: &Path, plan: &Plan, remote: &Remote, inp: &Input) -> std::io::Result<Vec<String>> {
    // the folders written into are real folders: a link committed as "notes" or
    // "attachments" (or left by an older checkout) is removed, never followed
    let notes = dir.join("notes");
    safefs::ensure_real_dir(&notes)?;
    let atts = dir.join("attachments");
    safefs::ensure_real_dir(&atts)?;
    let root = dir.canonicalize()?;

    // first the other versions: their documents may be replaced just below
    for c in &plan.copies {
        let (from, to) = (c.from.to_string(), atts.join(c.note.id.to_string()));
        for a in &c.note.attachments {
            safefs::ensure_real_dir(&to)?;
            let src = |n: &str| match c.side {
                Side::Here => library_file(c.from, n),
                Side::There => repo_file(&root, dir, &["attachments", &from, n]),
            };
            copy_document(&src, &to, &a.name);
        }
    }

    // a damaged file whose note is known here is put aside, and the note written again
    let mut aside = Vec::new();
    for (id, name) in &remote.unreadable {
        if id.is_some_and(|id| plan.notes.contains_key(&id)) && repo_file(&root, dir, &["notes", name]).is_some() {
            let to = dir.join(ASIDE);
            safefs::ensure_real_dir(&to)?;
            std::fs::rename(notes.join(name), to.join(name))?;
            aside.push(format!("{ASIDE}/{name}"));
        }
    }

    // the name of a note's file follows its title; files of erased notes go
    let mut names: HashMap<u64, String> = HashMap::new();
    for (id, (r, file)) in &remote.notes {
        match plan.notes.get(id) {
            Some(n) if n.title() == r.title() => {
                names.insert(*id, file.clone());
            }
            _ => safefs::remove_any(&notes.join(file))?,
        }
    }
    for (_, file) in &remote.twice {
        safefs::remove_any(&notes.join(file))?;
    }
    for n in plan.notes.values() {
        let name = names.remove(&n.id).unwrap_or_else(|| format!("{}-{}.md", n.id, slug(&n.title())));
        let (path, text) = (notes.join(name), to_file(n));
        let same = safefs::read_regular(&path, Links::Refuse, MAX_NOTE_BYTES).is_ok_and(|b| b == text.as_bytes());
        if !same {
            safefs::write_atomic(&path, text.as_bytes(), FILE_MODE)?;
        }
        let id = n.id.to_string();
        let folder = atts.join(&id);
        for a in &n.attachments {
            if plan.take.contains(&(n.id, a.name.clone())) || library_file(n.id, &a.name).is_none() {
                continue; // already there
            }
            safefs::ensure_real_dir(&folder)?;
            copy_document(&|x| library_file(n.id, x), &folder, &a.name);
        }
        // documents removed from the note, here or there
        if safefs::is_real_dir(&folder) {
            let mut old: BTreeSet<&str> = BTreeSet::new();
            if let Some((r, _)) = remote.notes.get(&n.id) {
                old.extend(r.attachments.iter().map(|a| a.name.as_str()));
            }
            if let Some(b) = inp.base.get(&n.id) {
                old.extend(b.attachments.keys().map(|k| k.as_str()));
            }
            for name in old {
                if safe_file_name(name).is_some() && !n.attachments.iter().any(|a| a.name == name) {
                    safefs::remove_any(&folder.join(name))?;
                    safefs::remove_any(&folder.join(crate::sketch::sidecar_name(name)))?;
                }
            }
        }
    }
    // the documents of erased notes (links are removed, never followed)
    let known = remote.notes.keys().chain(&inp.synced_ids);
    for id in known.filter(|id| !plan.notes.contains_key(id)) {
        if !remote.unreadable.iter().any(|(u, _)| *u == Some(*id)) {
            safefs::remove_any(&atts.join(id.to_string()))?;
        }
    }
    // a README is only added when there is none: it may be the user's own, or written by a
    // computer in another language
    let readme = dir.join("README.md");
    if !std::fs::symlink_metadata(&readme).is_ok_and(|m| m.is_file()) {
        let text = crate::i18n::tr("# Notes Grassfield\n\nCe dépôt est synchronisé par Grassfield Notes. Chaque note est un fichier Markdown du dossier `notes/`.\n");
        safefs::write_atomic(&readme, text.as_bytes(), FILE_MODE)?;
    }
    Ok(aside)
}

/// Why a sync attempt stopped.
enum Stop {
    /// the local copy is damaged: it can be made again
    Repair(String),
    /// the server refused the new notes, most often because another computer sent some
    /// in the meantime
    Refused(String),
    /// nothing more to try
    Fail(String),
}

pub(crate) fn run(inp: Input) -> Outcome {
    let settings = &inp.settings;
    let fail = |m: String| Outcome { message: m, ..Default::default() };
    if settings.repo_url.trim().is_empty() {
        return fail(crate::i18n::tr("Indiquez d’abord l’adresse du dépôt GitHub.").into());
    }
    let mut loaded = None;
    let mut token = settings.token.trim().to_string();
    if token.is_empty() && settings.token_in_keyring {
        match crate::secrets::load() {
            Ok(t) => {
                token = t.unwrap_or_default().trim().to_string();
                loaded = Some(token.clone());
            }
            Err(e) => {
                return fail(crate::i18n::trf(
                    "Le jeton n’a pas pu être lu dans le Coffre du système : {e}",
                    &[("e", &e)],
                ))
            }
        }
    }
    let url = settings.repo_url.trim().to_string();
    // the token is only ever used over https; other schemes than https, SSH and a local
    // folder are refused before anything is sent
    let auth = match remote_kind(&url) {
        RemoteKind::Https(host) if !token.is_empty() => match TokenFile::create(&token) {
            Ok(file) => Auth { token: token.clone(), host, file: Some(file) },
            Err(e) => return fail(crate::i18n::trf("Le jeton n’a pas pu être transmis à git : {e}", &[("e", &e)])),
        },
        RemoteKind::Https(_) | RemoteKind::Ssh | RemoteKind::Local => Auth { token: String::new(), host: String::new(), file: None },
        RemoteKind::Refused(scheme) => {
            return fail(crate::i18n::trf(
                "Adresse refusée ({0}://) : seules les adresses https:// et SSH (git@…) sont acceptées, pour que vos notes et votre jeton ne circulent jamais en clair.",
                &[("0", &scheme)],
            ))
        }
    };
    let branch = settings.branch().to_string();
    if !safe_branch(&branch) {
        return fail(crate::i18n::trf("Nom de branche invalide : {0}", &[("0", &branch)]));
    }
    let dir = repo_dir();
    let (mut repaired, mut resent) = (false, 0);
    let mut out = loop {
        match attempt(&dir, &auth, &url, &branch, &inp) {
            Ok(o) => break o,
            // the copy holds nothing that is not in the library or on the server
            Err(Stop::Repair(_)) if !repaired => {
                repaired = true;
                let _ = safefs::remove_any(&dir);
            }
            Err(Stop::Refused(_)) if resent < 2 => resent += 1,
            Err(Stop::Repair(m) | Stop::Refused(m) | Stop::Fail(m)) => break fail(m),
        }
    };
    out.token = loaded;
    out
}

/// Remove the lock files a killed git leaves behind: they block every later command. Only
/// this app works in the folder, one sync at a time; a lock taken a moment ago is left.
fn remove_old_locks(dir: &Path) {
    let git = dir.join(".git");
    for name in ["index.lock", "HEAD.lock", "config.lock", "shallow.lock", "packed-refs.lock"] {
        let p = git.join(name);
        let old = std::fs::symlink_metadata(&p)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| m.elapsed().ok())
            .is_some_and(|age| age > Duration::from_secs(10));
        if old {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn attempt(dir: &Path, auth: &Auth, url: &str, branch: &str, inp: &Input) -> Result<Outcome, Stop> {
    // a step in the local copy: when it fails, the copy is made again once
    let local = |what: &'static str, args: &[&str]| {
        git(dir, args, auth).map_err(|e| {
            let msg = crate::i18n::trf(what, &[("e", &e)]);
            match e {
                GitError::Failed(_) => Stop::Repair(msg),
                _ => Stop::Fail(msg),
            }
        })
    };
    std::fs::create_dir_all(dir).map_err(|e| {
        Stop::Fail(crate::i18n::trf("Dossier de synchronisation impossible à créer : {e}", &[("e", &e)]))
    })?;
    if !dir.join(".git").exists() {
        local("git init a échoué : {e}", &["init", "-q"])?;
    }
    remove_old_locks(dir);
    const READ: &str = "Lecture du dépôt impossible : {e}";
    local(READ, &["rev-parse", "--is-inside-work-tree"])?;
    let _ = git(dir, &["config", "user.name", "Grassfield Notes"], auth);
    let _ = git(dir, &["config", "user.email", "grassfield-notes@localhost"], auth);
    // version 1.0.0 put the token in the address, and git copied it into FETCH_HEAD
    let fetch_head = dir.join(".git").join("FETCH_HEAD");
    if std::fs::read_to_string(&fetch_head).map(|s| s.contains("x-access-token:")).unwrap_or(false) {
        let _ = std::fs::remove_file(&fetch_head);
    }
    // "--" keeps an address or branch from ever being read as a git option
    let head = format!("refs/heads/{branch}");
    let connect = |e: GitError| {
        Stop::Fail(crate::i18n::trf("Connexion au dépôt impossible : {0}", &[("0", &explain(&e.to_string(), url))]))
    };
    // asked rather than guessed from an error message, which depends on git's language
    let exists = !git(dir, &["ls-remote", "-q", "--", url, &head], auth).map_err(connect)?.trim().is_empty();
    if exists {
        git(dir, &["fetch", "-q", "--", url, &head], auth).map_err(connect)?;
        // whatever an interrupted sync left in the copy goes first: it would block the checkout
        let _ = git(dir, &["reset", "-q", "--hard"], auth);
        let _ = git(dir, &["clean", "-q", "-ffdx"], auth);
        local(READ, &["checkout", "-q", "-f", "-B", branch, "FETCH_HEAD"])?;
        local(READ, &["reset", "-q", "--hard", "FETCH_HEAD"])?;
    } else {
        // first push: a branch that starts from nothing, without the history of another
        // repository this copy may have been used with
        local(READ, &["symbolic-ref", "HEAD", &head])?;
        let _ = git(dir, &["update-ref", "-d", &head], auth);
        local(READ, &["read-tree", "--empty"])?;
        local(READ, &["clean", "-q", "-ffdx"])?;
    }
    let mut remote = read_remote(dir);
    remote.exists = exists;
    let root = dir.canonicalize().map_err(|e| Stop::Fail(crate::i18n::trf(READ, &[("e", &e)])))?;
    let prints = std::cell::RefCell::new(HashMap::new());
    let file = |side: Side, id: u64, name: &str| {
        let key = (side == Side::Here, id, name.to_string());
        *prints.borrow_mut().entry(key).or_insert_with(|| {
            let path = match side {
                Side::Here => library_file(id, name),
                Side::There => repo_file(&root, dir, &["attachments", &id.to_string(), name]),
            };
            path.and_then(|p| file_print(&p))
        })
    };
    let plan = merge(inp, &remote, &file);

    // many notes at once may well be an accident on the other side: ask first. Those of the
    // trash count too, without a full trash hiding that many of the others are gone
    let shown = |id: &u64| inp.notes.iter().any(|n| n.id == *id && !n.trashed);
    let gone = plan.deletes.iter().filter(|id| shown(id)).count();
    let known = inp.synced_ids.iter().filter(|id| shown(id)).count();
    let all_gone = plan.deletes.len();
    let all_known = inp.notes.iter().filter(|n| inp.synced_ids.contains(&n.id)).count();
    let many = |gone: usize, known: usize| gone >= 3 && gone * 2 >= known;
    if inp.mass == Mass::Ask && (many(gone, known) || many(all_gone, all_known)) {
        let message = crate::i18n::trf(
            "Synchronisation en pause : {n} notes sur {all} ne sont plus dans le dépôt.",
            &[("n", &all_gone), ("all", &all_known)],
        );
        return Ok(Outcome { message, ask: Some(all_gone), ..Default::default() });
    }

    let aside = write_repo(dir, &plan, &remote, inp)
        .map_err(|e| Stop::Repair(crate::i18n::trf("Écriture impossible : {e}", &[("e", &e)])))?;
    // only the app's own files are sent, even if a personal setting tells git to ignore some
    let mut add = vec!["add", "-A", "-f", "--"];
    for p in ["notes", "attachments", "README.md", ASIDE] {
        let on_disk = std::fs::read_dir(dir.join(p)).map(|mut d| d.next().is_some()).unwrap_or(dir.join(p).is_file());
        if on_disk || !git(dir, &["ls-files", "--", p], auth).unwrap_or_default().trim().is_empty() {
            add.push(p);
        }
    }
    local("git add a échoué : {e}", &add)?;
    let changed = !local("git add a échoué : {e}", &["diff", "--cached", "--name-only"])?.trim().is_empty();
    if changed {
        let msg = crate::i18n::trf(
            "Synchronisation Grassfield Notes — {0}",
            &[("0", &chrono::Local::now().format("%d/%m/%Y %H:%M"))],
        );
        local("git commit a échoué : {e}", &["commit", "-q", "-m", &msg])?;
        let refspec = format!("HEAD:{head}");
        git(dir, &["push", "-q", "--", url, &refspec], auth).map_err(|e| {
            let msg = crate::i18n::trf("Envoi vers GitHub impossible : {0}", &[("0", &explain(&e.to_string(), url))]);
            match e {
                GitError::Failed(t) if t.contains("rejected") || t.contains("fetch first") => Stop::Refused(msg),
                _ => Stop::Fail(msg),
            }
        })?;
    }
    // only now that the repository has everything does the library change
    bring_in_attachments(dir, &plan.take, &prints.borrow());

    let received = plan.upserts.len() - plan.copies.len();
    let mut message = trf(
        "Synchronisé : {received}, {erased}, {all}",
        &[
            ("received", &trn(received, "{n} note reçue", "{n} notes reçues", &[])),
            ("erased", &trn(gone, "{n} mise à la corbeille", "{n} mises à la corbeille", &[])),
            ("all", &trn(plan.notes.len(), "{n} note dans le dépôt", "{n} notes dans le dépôt", &[])),
        ],
    );
    if !plan.copies.is_empty() {
        message.push_str(&trn(
            plan.copies.len(),
            ". {n} note modifiée des deux côtés : l’autre version est gardée dans une note à part",
            ". {n} notes modifiées des deux côtés : les autres versions sont gardées dans des notes à part",
            &[],
        ));
    }
    if !aside.is_empty() {
        message.push_str(&trn(
            aside.len(),
            ". Fichier illisible mis de côté dans le dépôt : {files}",
            ". Fichiers illisibles mis de côté dans le dépôt : {files}",
            &[("files", &aside.join(", "))],
        ));
    }
    let damaged: Vec<&str> = remote
        .unreadable
        .iter()
        .filter(|(id, _)| !id.is_some_and(|id| plan.notes.contains_key(&id)))
        .map(|(_, name)| name.as_str())
        .collect();
    if !damaged.is_empty() {
        message.push_str(&trn(
            damaged.len(),
            ". Fichier illisible dans le dépôt : {files}",
            ". Fichiers illisibles dans le dépôt : {files}",
            &[("files", &damaged.join(", "))],
        ));
    }
    // notes whose file is damaged stay known, so nothing takes them for erased later
    let mut synced_ids: BTreeSet<u64> = plan.notes.keys().copied().collect();
    synced_ids.extend(remote.unreadable.iter().filter_map(|(id, _)| *id).filter(|id| inp.synced_ids.contains(id)));
    Ok(Outcome {
        ok: true,
        message,
        merge: Some(Merge {
            upserts: plan.upserts,
            deletes: plan.deletes,
            to_trash: inp.mass == Mass::Accept,
            taken: plan.take,
            synced_ids,
            base: plan.base,
            start: inp.notes.iter().map(|n| (n.id, version(n))).collect(),
            started: 0,
            target: inp.settings.target(),
        }),
        ..Default::default()
    })
}

/// Start a sync in the background.
pub fn start(inp: Input, ctx: eframe::egui::Context) -> Job {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let started = now();
        let mut out = run(inp);
        if let Some(m) = &mut out.merge {
            m.started = started;
        }
        let _ = tx.send(out);
        ctx.request_repaint();
    });
    Job { rx }
}

/// Apply a finished sync to the library, keeping edits made while it ran. Returns how many
/// notes changed here.
pub fn apply(lib: &mut Library, m: Merge) -> usize {
    let mut changes = 0;
    let mut base = m.base;
    for mut u in m.upserts {
        let id = u.id;
        match lib.get_mut(id) {
            Some(n) if Some(&version(n)) == m.start.get(&id) => {
                for a in &mut u.attachments {
                    if m.taken.contains(&(id, a.name.clone())) {
                        continue;
                    }
                    if let Some(b) = n.attachments.iter().find(|b| b.name == a.name) {
                        *a = b.clone(); // keep text already read here
                    }
                }
                // documents removed on the other side
                for a in &n.attachments {
                    if u.attachments.iter().any(|b| b.name == a.name) || u.text.contains(&a.name) {
                        continue;
                    }
                    remove_document(id, &a.name);
                }
                *n = u;
                changes += 1;
            }
            Some(_) => {
                // edited during the sync: the next one compares it with what it was before
                match lib.synced_base.get(&id) {
                    Some(b) => base.insert(id, b.clone()),
                    None => base.remove(&id),
                };
            }
            // erased here during the sync: the next one tells the repository
            None if m.start.contains_key(&id) => {}
            None => {
                lib.next_id = lib.next_id.max(id);
                lib.notes.push(u);
                changes += 1;
            }
        }
    }
    let mut erase = BTreeSet::new();
    for d in m.deletes {
        let Some(n) = lib.get_mut(d) else { continue };
        if Some(&version(n)) != m.start.get(&d) {
            continue; // edited during the sync: it will be sent again
        }
        if n.trashed && !m.to_trash {
            erase.insert(d); // already in the trash here: gone for good, as on the other side
        } else if n.trashed {
            lib.sync_erased.insert(d); // it stays there, and is not sent back
        } else {
            n.set_state(|n| {
                n.trashed = true;
                n.pinned = false;
            });
            lib.sync_erased.insert(d);
        }
        changes += 1;
    }
    lib.erase(|n| erase.contains(&n.id));
    lib.synced_ids = m.synced_ids;
    lib.synced_base = base;
    lib.synced_with = m.target;
    lib.settings.sync.last_sync = if m.started > 0 { m.started } else { now() };
    // restored from the trash: a note like any other
    let trashed: BTreeSet<u64> = lib.notes.iter().filter(|n| n.trashed).map(|n| n.id).collect();
    lib.sync_erased.retain(|id| trashed.contains(id));
    lib.reset_index();
    changes
}

/// Delete a document of a note from the disk, with the strokes of a sketch.
pub fn remove_document(id: u64, name: &str) {
    if safe_file_name(name).is_none() {
        return;
    }
    let dir = Library::attachment_dir(id);
    let _ = std::fs::remove_file(dir.join(name));
    let _ = std::fs::remove_file(dir.join(crate::sketch::sidecar_name(name)));
    // the picture as it was before a crop
    let original = format!("{name}.original");
    let _ = std::fs::remove_file(dir.join(crate::sketch::sidecar_name(&original)));
    let _ = std::fs::remove_file(dir.join(original));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_files_checked_out_with_crlf_are_read() {
        // what a git with core.autocrlf=true (Git for Windows' default) leaves in the working tree
        let note = Note {
            id: 7,
            text: "# Titre\nligne deux".into(),
            created: 1,
            modified: 2,
            pinned: true,
            archived: false,
            trashed: false,
            state_modified: 0,
            attachments: vec![],
        };
        let crlf = to_file(&note).replace('\n', "\r\n");
        let back = from_file(&crlf).expect("a CRLF note file is read");
        assert_eq!((back.id, back.created, back.modified, back.pinned), (7, 1, 2, true));
        assert_eq!(back.text, "# Titre\nligne deux");
        // and git never converts them in the first place
        let cmd =
            git_command(Path::new("."), &["status"], &Auth { token: String::new(), host: String::new(), file: None });
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert!(args.windows(2).any(|w| w == ["-c", "core.autocrlf=false"]), "{args:?}");
    }

    #[test]
    fn the_token_never_reaches_the_command_line() {
        let dir = std::env::temp_dir();
        let _guard = crate::tests::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // (where the runtime directory is not writable, the private data folder is used)
        std::env::set_var(
            "GRASSFIELD_DATA",
            std::env::temp_dir().join(format!("gf-askpass-{}", std::process::id())).join("library.json"),
        );
        let file = TokenFile::create("ghp_SECRET").unwrap();
        let path = file.path.clone();
        assert_eq!(token_from_file(&path), "ghp_SECRET");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(std::fs::metadata(path.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        }
        let auth = Auth { token: "ghp_SECRET".into(), host: "github.com".into(), file: Some(file) };
        let cmd = git_command(&dir, &["fetch", "-q", "--", "https://github.com/a/b.git", "main"], &auth);
        let envs: Vec<_> = cmd
            .get_envs()
            .map(|(k, v)| (k.to_string_lossy().to_string(), v.map(|v| v.to_string_lossy().to_string())))
            .collect();
        // the token is in neither the arguments nor the environment of git
        for a in cmd.get_args() {
            assert!(!a.to_string_lossy().contains("ghp_SECRET"), "token in argv: {a:?}");
        }
        for (k, v) in &envs {
            assert!(!v.as_deref().unwrap_or("").contains("ghp_SECRET"), "token in the environment: {k}");
        }
        assert!(envs.iter().any(|(k, v)| k == "GIT_ASKPASS" && v.is_some()));
        assert!(envs.iter().any(|(k, v)| k == TOKEN_FILE_ENV && v.as_deref() == Some(path.to_str().unwrap())));
        assert!(envs.iter().any(|(k, v)| k == OLD_TOKEN_ENV && v.is_none()), "an inherited token variable is cleared");
        // no credential helper may keep a copy of the token
        assert!(cmd.get_args().any(|a| a == "credential.helper="));
        // local steps never get a way to the token
        for step in ["init", "config", "checkout", "reset", "add", "diff", "commit"] {
            let local = git_command(&dir, &[step], &auth);
            assert!(
                !local.get_envs().any(|(k, v)| k == "GIT_ASKPASS" || (k == TOKEN_FILE_ENV && v.is_some())),
                "{step}"
            );
        }
        // the file is gone when the sync ends
        drop(auth);
        assert!(!path.exists());
        std::env::remove_var("GRASSFIELD_DATA");
        // without a token, the user's own git setup is left alone
        let plain = git_command(&dir, &["fetch"], &Auth { token: String::new(), host: String::new(), file: None });
        assert!(!plain.get_envs().any(|(k, _)| k == "GIT_ASKPASS"));
        assert!(!plain.get_args().any(|a| a == "credential.helper="));
    }

    #[test]
    fn unknown_ssh_hosts_are_refused_and_explained() {
        let cmd = git_command(
            &std::env::temp_dir(),
            &["status"],
            &Auth { token: String::new(), host: String::new(), file: None },
        );
        let ssh = cmd.get_envs().find(|(k, _)| *k == "GIT_SSH_COMMAND").and_then(|(_, v)| v).unwrap();
        assert!(ssh.to_string_lossy().contains("StrictHostKeyChecking=yes"));
        assert!(!ssh.to_string_lossy().contains("accept-new"));
        let msg = explain(
            "Host key verification failed.\nfatal: Could not read from remote repository.",
            "git@github.com:a/b.git",
        );
        assert!(msg.contains("ssh -T git@github.com"), "{msg}");
    }

    #[test]
    fn askpass_answers_git() {
        let h = url_host("https://GitHub.com/a/b.git");
        assert_eq!(h, "github.com");
        assert_eq!(askpass_answer("Username for 'https://github.com': ", "t", &h).as_deref(), Some("x-access-token"));
        assert_eq!(askpass_answer("Password for 'https://x-access-token@github.com': ", "t", &h).as_deref(), Some("t"));
        assert_eq!(askpass_answer("Something else", "t", &h), None);
        // never to another server, whatever runs git's questions
        assert_eq!(askpass_answer("Password for 'https://x-access-token@lfs.evil.example': ", "t", &h), None);
        assert_eq!(askpass_answer("Password for 'https://github.com.evil.example': ", "t", &h), None);
        assert_eq!(askpass_answer("Password for 'https://x-access-token@github.com': ", "t", ""), None);
        // never over plain http, never without a scheme
        assert_eq!(askpass_answer("Password for 'http://x-access-token@github.com': ", "t", &h), None);
        assert_eq!(askpass_answer("Username for 'http://github.com': ", "t", &h), None);
        assert_eq!(askpass_answer("Password for 'github.com': ", "t", &h), None);
        assert_eq!(askpass_answer("Password for 'x-access-token@github.com': ", "t", &h), None);
        assert_eq!(askpass_answer("Password: ", "t", &h), None);
    }

    #[test]
    fn only_https_ssh_and_local_remotes_are_used() {
        assert_eq!(remote_kind("https://GitHub.com/a/b.git"), RemoteKind::Https("github.com".into()));
        assert_eq!(remote_kind("git@github.com:a/b.git"), RemoteKind::Ssh);
        assert_eq!(remote_kind("ssh://git@github.com/a/b.git"), RemoteKind::Ssh);
        assert_eq!(remote_kind("/home/a/notes.git"), RemoteKind::Local);
        assert_eq!(remote_kind("file:///home/a/notes.git"), RemoteKind::Local);
        assert_eq!(remote_kind("C:\\notes"), RemoteKind::Local);
        for (url, scheme) in [
            ("http://github.com/a/b.git", "http"),
            ("HTTP://github.com/a", "http"),
            ("git://github.com/a/b.git", "git"),
            ("ftp://x/y", "ftp"),
        ] {
            assert_eq!(remote_kind(url), RemoteKind::Refused(scheme.into()), "{url}");
        }
        // a sync to a plain http address stops before anything is sent
        let settings = SyncSettings {
            repo_url: "http://github.com/a/b.git".into(),
            token: "ghp_SECRET".into(),
            ..Default::default()
        };
        let out = run(Input { settings, ..Default::default() });
        assert!(!out.ok);
        assert!(out.message.contains("http://"), "{}", out.message);
    }
}

//! Runs the installed `git` for a mod project's folder. Sign-in, keys and
//! LFS are git's own: nothing here asks for, reads or keeps a password.
//!
//! Every call blocks and belongs on a background thread. Git never gets a
//! terminal, so a missing sign-in is an error and not a hang, and only the
//! project's folder is ever committed. There is no force push, `reset
//! --hard`, `clean` or `stash` here, and there must not be.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// A command that talks to no server.
const LOCAL: Duration = Duration::from_secs(120);
/// One that does: a first push of a map can take long.
const REMOTE: Duration = Duration::from_secs(60 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// There is no git on this computer.
    Missing,
    Cancelled,
    /// The server has commits this computer has not.
    Behind,
    /// What git said, credentials taken out.
    Failed(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Missing => f.write_str("Git is not installed on this computer. Install it from https://git-scm.com/downloads, then try again."),
            Error::Cancelled => f.write_str("Cancelled."),
            Error::Behind => f.write_str("Somebody else shared changes at the same moment. Sync again."),
            Error::Failed(e) => f.write_str(&explain(e)),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Git's own words, with what to do about the usual ones first.
fn explain(e: &str) -> String {
    let l = e.to_ascii_lowercase();
    let any = |ws: &[&str]| ws.iter().any(|w| l.contains(w));
    let what = if any(&["host key verification failed"]) {
        "This computer has not connected to that server over SSH before. Run any git command with that address once in a terminal and accept its key, or use the https address."
    } else if any(&["permission denied (publickey"]) {
        "The server did not accept your SSH key. Add your key to your account there, or use the https address."
    } else if any(&["terminal prompts disabled", "could not read username", "authentication failed", "could not read password", "invalid credentials", "http 401", "error: 401"]) {
        "Git is not signed in to that server. Sign in once with your git app (Git Credential Manager comes with Git for Windows; on Linux and macOS `gh auth login` works for GitHub), then try again."
    } else if any(&["repository not found", "does not appear to be a git repository", "error: 403", "http 403", "write access to repository not granted", "permission to"]) {
        "The repository is not there, or your account may not use it. Check the address, and that you were invited."
    } else if any(&["could not resolve host", "failed to connect", "connection timed out", "network is unreachable", "connection refused", "couldn't connect"]) {
        "The server cannot be reached. Your changes are committed on this computer; sync again when you are online."
    } else if any(&["exceeds github's file size limit", "file size limit", "large files detected"]) {
        "The server refuses a file this big (GitHub's limit is 100 MB). The biggest files need Git LFS or another server."
    } else if any(&["please tell me who you are", "unable to auto-detect email", "empty ident name"]) {
        "Git does not know what name to put on your versions."
    } else if any(&["index.lock"]) {
        "Another git program is using this folder. Wait for it to finish, then try again."
    } else if any(&["dubious ownership"]) {
        "This folder belongs to another user of this computer, so git refuses to use it."
    } else if any(&["would be overwritten by merge"]) {
        "Files outside the mod have changes that were not committed. Commit or undo them with your git app first."
    } else {
        ""
    };
    let short: String = e.trim().lines().filter(|l| !l.trim().is_empty()).take(4).collect::<Vec<_>>().join(" ").chars().take(400).collect();
    match (what.is_empty(), short.is_empty()) {
        (true, true) => "git stopped without saying why".into(),
        (true, false) => short,
        (false, _) => format!("{what} ({short})"),
    }
}

/// `text` without the user name and password an address can carry.
pub fn without_secrets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("://") {
        let (head, tail) = rest.split_at(i + 3);
        out.push_str(head);
        let end = tail.find(|c: char| c == '/' || c.is_whitespace() || c == '\'' || c == '"').unwrap_or(tail.len());
        rest = match tail[..end].rfind('@') {
            Some(at) => &tail[at + 1..],
            None => tail,
        };
    }
    out.push_str(rest);
    out
}

/// An address the Studio hands to git: `https`, `ssh` or a folder here.
pub fn check_address(address: &str) -> std::result::Result<String, String> {
    let a = address.trim();
    if a.is_empty() {
        return Err("Paste the address of the repository".into());
    }
    if a.starts_with('-') || a.chars().any(|c| c.is_control()) {
        return Err("That is not an address".into());
    }
    if let Some(rest) = a.strip_prefix("https://").or_else(|| a.strip_prefix("ssh://")) {
        let host = rest.split('/').next().unwrap_or("");
        let (user, host) = host.rsplit_once('@').map_or(("", host), |(u, h)| (u, h));
        if user.contains(':') || (a.starts_with("https://") && !user.is_empty()) {
            return Err("Leave the name and password out of the address: git signs in by itself".into());
        }
        if host.is_empty() || host.starts_with('-') || !rest.contains('/') {
            return Err("That address is not complete".into());
        }
        return Ok(a.to_string());
    }
    if Path::new(a).is_absolute() {
        return if Path::new(a).is_dir() { Ok(a.to_string()) } else { Err("That folder is not there".into()) };
    }
    if a.contains("://") || a.contains("::") {
        return Err("Only https and ssh addresses are used".into());
    }
    // `git@github.com:somebody/mod.git`
    if let Some((host, path)) = a.split_once(':') {
        let ok = |s: &str| !s.is_empty() && !s.starts_with('-') && !s.contains(char::is_whitespace);
        if ok(host) && ok(path) && !host.contains('/') && host.split('@').all(ok) && host.len() > 1 {
            return Ok(a.to_string());
        }
    }
    Err("Only https and ssh addresses are used, for example https://github.com/you/your-mod".into())
}

/// The folder name an address suggests.
pub fn name_of(address: &str) -> String {
    let last = address.trim().trim_end_matches(['/', '\\']).rsplit(['/', '\\', ':']).next().unwrap_or("");
    let name: String = last.strip_suffix(".git").unwrap_or(last).chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')).collect();
    let name = name.trim_matches('.').to_string();
    if name.is_empty() { "mod".into() } else { name }
}

fn program() -> Option<PathBuf> {
    let name = if cfg!(windows) { "git.exe" } else { "git" };
    // Not the current folder, which Windows would look in first.
    let on_path = std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).filter(|d| d.is_absolute()).map(|d| d.join(name)).find(|f| f.is_file()));
    let known = || {
        ["ProgramW6432", "ProgramFiles", "LOCALAPPDATA"].iter().filter_map(std::env::var_os).flat_map(|d| {
            let d = PathBuf::from(d);
            [d.join("Git\\cmd\\git.exe"), d.join("Programs\\Git\\cmd\\git.exe")]
        }).find(|f| f.is_file())
    };
    on_path.or_else(|| if cfg!(windows) { known() } else { None })
}

pub fn installed() -> bool {
    program().is_some()
}

/// Where the repository around `dir` begins, without running git.
pub fn repository_of(dir: &Path) -> Option<PathBuf> {
    dir.ancestors().find(|d| d.join(".git").exists()).map(Path::to_path_buf)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Going {
    #[default]
    Nothing,
    Merge,
    /// A rebase, cherry-pick, revert or bisect, by name.
    Other(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// `None`: on a commit and no branch.
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    /// Files of the project not committed, relative to its folder.
    pub changed: Vec<String>,
    /// `A`, `M` or `D` for each of `changed`.
    pub kinds: Vec<char>,
    pub going: Going,
    /// The id of the last version (`(initial)` before the first).
    pub head: String,
    /// Whether anything was committed yet.
    pub born: bool,
    pub remote: bool,
}

/// One version of a file both sides changed: `None` where it is deleted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Conflict {
    /// Relative to the project folder, or to the repository when `outside`.
    pub path: String,
    pub outside: bool,
    pub base: Option<String>,
    pub mine: Option<String>,
    pub theirs: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Commit {
    pub id: String,
    /// None for the first one, two for a merge.
    pub parents: Vec<String>,
    pub who: String,
    /// `3 hours ago`
    pub when: String,
    /// `2026-12-29 14:05`
    pub date: String,
    pub message: String,
    /// (`A`, `M`, `D`…, path relative to the project folder)
    pub files: Vec<(char, String)>,
}

#[derive(Clone, Debug)]
pub struct Git {
    dir: PathBuf,
    /// Where the attributes for merging are written (the Studio's own folder).
    scratch: PathBuf,
    cancel: Arc<AtomicBool>,
}

/// Rows and details are merged by field, in the Studio: a merge by lines
/// could give a file that says something neither wrote.
const ATTRIBUTES: &str = "**/edits/** merge=binary\nedits/** merge=binary\n**/project.json merge=binary\nproject.json merge=binary\n";

impl Git {
    pub fn new(dir: &Path, scratch: &Path) -> Git {
        Git { dir: dir.to_path_buf(), scratch: scratch.to_path_buf(), cancel: Default::default() }
    }

    /// Stops when `cancel` turns true.
    pub fn with_cancel(self, cancel: Arc<AtomicBool>) -> Git {
        Git { cancel, ..self }
    }

    fn command(&self, args: &[&str]) -> Result<Command> {
        let mut c = Command::new(program().ok_or(Error::Missing)?);
        for o in ["core.fsmonitor=false", "core.quotepath=off", "core.longpaths=true", "color.ui=false", "protocol.ext.allow=never", "advice.detachedHead=false", "log.showSignature=false"] {
            c.args(["-c", o]);
        }
        c.args(args).current_dir(&self.dir);
        // Whatever started the Studio may be inside another repository.
        for v in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX", "GIT_OBJECT_DIRECTORY", "GIT_COMMON_DIR"] {
            c.env_remove(v);
        }
        c.env("GIT_TERMINAL_PROMPT", "0").env("GIT_EDITOR", "true").env("GIT_MERGE_AUTOEDIT", "no").env("GIT_PAGER", "cat").env("LC_ALL", "C").env("LANGUAGE", "C");
        if std::env::var_os("GIT_SSH_COMMAND").is_none() && std::env::var_os("GIT_SSH").is_none() && !self.has_ssh_command() {
            // A question about a key or its password would wait for ever.
            c.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        Ok(c)
    }

    /// The person chose their own ssh for git (a different key, PuTTY).
    fn has_ssh_command(&self) -> bool {
        let Some(p) = program() else { return false };
        let mut c = Command::new(p);
        c.args(["config", "--get", "core.sshCommand"]).current_dir(&self.dir).stdin(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000);
        }
        c.output().is_ok_and(|o| o.status.success() && !o.stdout.trim_ascii().is_empty())
    }

    fn run_full(&self, args: &[&str], input: Option<&[u8]>, limit: Duration) -> Result<Vec<u8>> {
        if self.cancel.load(Ordering::SeqCst) {
            return Err(Error::Cancelled);
        }
        let mut c = self.command(args)?;
        c.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = c.spawn().map_err(|e| Error::Failed(format!("git could not be started: {e}")))?;
        if let (Some(input), Some(mut pipe)) = (input, child.stdin.take()) {
            let input = input.to_vec();
            std::thread::spawn(move || {
                let _ = pipe.write_all(&input);
            });
        }
        let read = |mut pipe: Box<dyn Read + Send>| {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let mut out = Vec::new();
                let _ = pipe.read_to_end(&mut out);
                let _ = tx.send(out);
            });
            rx
        };
        let out = read(Box::new(child.stdout.take().expect("piped")));
        let err = read(Box::new(child.stderr.take().expect("piped")));
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) => {}
                Err(e) => return Err(Error::Failed(e.to_string())),
            }
            let cancelled = self.cancel.load(Ordering::SeqCst);
            if cancelled || started.elapsed() > limit {
                let _ = child.kill();
                let _ = child.wait();
                return Err(if cancelled { Error::Cancelled } else { Error::Failed(format!("git took longer than {} minutes and was stopped", limit.as_secs() / 60)) });
            }
            std::thread::sleep(Duration::from_millis(if started.elapsed().as_millis() < 200 { 3 } else { 30 }));
        };
        // A helper git left running (a credential cache) can hold the pipes open.
        let wait = Duration::from_secs(5);
        let (out, err) = (out.recv_timeout(wait).unwrap_or_default(), err.recv_timeout(wait).unwrap_or_default());
        if status.success() {
            return Ok(out);
        }
        let said = if err.trim_ascii().is_empty() { &out } else { &err };
        Err(Error::Failed(without_secrets(&String::from_utf8_lossy(said))))
    }

    fn run(&self, args: &[&str]) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.run_full(args, None, LOCAL)?).trim_end_matches(['\n', '\r']).to_string())
    }

    fn remote(&self, args: &[&str]) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.run_full(args, None, REMOTE)?).to_string())
    }

    /// Where the project is in its repository (`mods/cassie/`, or nothing).
    fn prefix(&self) -> Result<String> {
        self.run(&["rev-parse", "--show-prefix"])
    }

    pub fn status(&self) -> Result<Status> {
        let out = self.run_full(&["--no-optional-locks", "status", "--porcelain=v2", "--branch", "--untracked-files=all", "--no-renames", "-z", "--", "."], None, LOCAL)?;
        let prefix = self.prefix()?;
        let mut s = Status { born: true, ..Default::default() };
        for l in String::from_utf8_lossy(&out).split('\0') {
            let mut f = l.splitn(2, ' ');
            let path = |n: usize| l.splitn(n, ' ').nth(n - 1).map(|p| p.strip_prefix(&prefix).unwrap_or(p).to_string());
            match f.next() {
                Some("#") => {
                    let (k, v) = l[2..].split_once(' ').unwrap_or((&l[2..], ""));
                    match k {
                        "branch.oid" => (s.born, s.head) = (v != "(initial)", v.to_string()),
                        "branch.head" => s.branch = (v != "(detached)").then(|| v.to_string()),
                        "branch.upstream" => s.upstream = Some(v.to_string()),
                        "branch.ab" => {
                            let mut n = v.split(' ').filter_map(|x| x[1..].parse().ok());
                            (s.ahead, s.behind) = (n.next().unwrap_or(0), n.next().unwrap_or(0));
                        }
                        _ => {}
                    }
                }
                Some("1") => {
                    s.changed.extend(path(9));
                    let xy = l.get(2..4).unwrap_or_default();
                    s.kinds.push(if xy.ends_with('D') || xy == "D." { 'D' } else if xy.starts_with('A') { 'A' } else { 'M' });
                }
                Some("u") => {
                    s.changed.extend(path(11));
                    s.kinds.push('M');
                }
                Some("?") => {
                    s.changed.extend(path(2));
                    s.kinds.push('A');
                }
                _ => {}
            }
        }
        let git_dir = PathBuf::from(self.run(&["rev-parse", "--absolute-git-dir"])?);
        let is = |n: &str| git_dir.join(n).exists();
        s.going = if is("rebase-merge") || is("rebase-apply") {
            Going::Other("rebase".into())
        } else if is("CHERRY_PICK_HEAD") {
            Going::Other("cherry-pick".into())
        } else if is("REVERT_HEAD") {
            Going::Other("revert".into())
        } else if is("BISECT_LOG") {
            Going::Other("bisect".into())
        } else if is("MERGE_HEAD") {
            Going::Merge
        } else {
            Going::Nothing
        };
        s.remote = !self.run(&["remote"])?.is_empty();
        Ok(s)
    }

    /// The name and email commits carry, when git has them.
    pub fn identity(&self) -> Option<(String, String)> {
        let get = |k: &str| self.run(&["config", "--get", k]).ok().filter(|v| !v.is_empty());
        Some((get("user.name")?, get("user.email")?))
    }

    /// For this repository only.
    pub fn set_identity(&self, name: &str, email: &str) -> Result<()> {
        let clean = |s: &str| s.chars().filter(|c| !c.is_control() && !matches!(c, '<' | '>')).collect::<String>().trim().to_string();
        self.run(&["config", "--local", "--", "user.name", &clean(name)])?;
        self.run(&["config", "--local", "--", "user.email", &clean(email)])?;
        Ok(())
    }

    /// Commit the project's folder and nothing else. `false`: nothing to commit.
    pub fn commit(&self, message: &str) -> Result<bool> {
        self.run(&["add", "-A", "--", "."])?;
        if self.run(&["diff", "--cached", "--quiet", "--", "."]).is_ok() {
            return Ok(false);
        }
        self.run_full(&["commit", "-q", "--cleanup=whitespace", "-F", "-", "--", "."], Some(message.as_bytes()), LOCAL)?;
        Ok(true)
    }

    pub fn fetch(&self) -> Result<()> {
        self.remote(&["fetch", "-q"]).map(|_| ())
    }

    fn attributes(&self) -> Result<String> {
        let f = self.scratch.join("git-attributes");
        if std::fs::read(&f).ok().as_deref() != Some(ATTRIBUTES.as_bytes()) {
            std::fs::create_dir_all(&self.scratch).and_then(|_| std::fs::write(&f, ATTRIBUTES)).map_err(|e| Error::Failed(format!("{}: {e}", f.display())))?;
        }
        Ok(format!("core.attributesFile={}", f.to_string_lossy().replace('\\', "/")))
    }

    /// Bring in the upstream's commits; the files both changed otherwise.
    pub fn merge(&self) -> Result<Vec<Conflict>> {
        let attributes = self.attributes()?;
        match self.run(&["-c", &attributes, "merge", "-q", "--no-autostash", "--ff", "-m", "Combine with the others' changes", "@{upstream}"]) {
            Ok(_) => Ok(Vec::new()),
            Err(e) => {
                let c = self.conflicts()?;
                if c.is_empty() { Err(e) } else { Ok(c) }
            }
        }
    }

    pub fn conflicts(&self) -> Result<Vec<Conflict>> {
        let prefix = self.prefix()?;
        let out = self.run_full(&["ls-files", "-u", "-z", "--full-name", "--", ":/"], None, LOCAL)?;
        let mut all: std::collections::BTreeMap<String, Conflict> = Default::default();
        for l in String::from_utf8_lossy(&out).split('\0') {
            let Some((meta, path)) = l.split_once('\t') else { continue };
            let mut f = meta.split(' ').skip(1);
            let (Some(id), Some(stage)) = (f.next(), f.next()) else { continue };
            let inside = path.strip_prefix(&prefix);
            let c = all.entry(path.to_string()).or_insert_with(|| Conflict { path: inside.unwrap_or(path).to_string(), outside: inside.is_none(), ..Default::default() });
            let id = Some(id.to_string());
            match stage {
                "1" => c.base = id,
                "2" => c.mine = id,
                _ => c.theirs = id,
            }
        }
        Ok(all.into_values().collect())
    }

    /// The bytes of a version ([`Conflict`]) as the file `path` would hold them.
    pub fn version(&self, path: &str, id: &str) -> Result<Vec<u8>> {
        let full = format!("--path={}{path}", self.prefix()?);
        self.run_full(&["cat-file", "--filters", &full, id], None, LOCAL)
    }

    /// Who changed `path` last on the side being merged in, and when.
    pub fn who_else(&self, path: &str) -> Option<String> {
        let out = self.run(&["log", "-1", "--format=%an, %ar", "MERGE_HEAD", "--", path]).ok()?;
        (!out.is_empty()).then_some(out)
    }

    /// `path` as it is on disk (or gone) is the merged version.
    pub fn resolved(&self, path: &str) -> Result<()> {
        self.run(&["add", "-A", "--", &format!(":(literal){path}")]).map(|_| ())
    }

    pub fn finish_merge(&self) -> Result<()> {
        self.run(&["commit", "-q", "--no-edit", "--cleanup=strip"]).map(|_| ())
    }

    pub fn abort_merge(&self) -> Result<()> {
        self.run(&["merge", "--abort"]).map(|_| ())
    }

    pub fn push(&self) -> Result<()> {
        let upstream = self.run(&["rev-parse", "--abbrev-ref", "@{upstream}"]).is_ok();
        let r = if upstream {
            let branch = self.run(&["symbolic-ref", "--short", "HEAD"])?;
            let remote = self.run(&["config", "--get", &format!("branch.{branch}.remote")])?;
            let to = self.run(&["config", "--get", &format!("branch.{branch}.merge")])?;
            self.remote(&["push", "-q", "--", &remote, &format!("HEAD:{to}")])
        } else {
            self.remote(&["push", "-q", "-u", "--", "origin", "HEAD"])
        };
        match r {
            Err(Error::Failed(e)) if !e.contains("[remote rejected]") && ["non-fast-forward", "fetch first", "stale info"].iter().any(|w| e.contains(w)) => Err(Error::Behind),
            r => r.map(|_| ()),
        }
    }

    /// Make the folder a repository (unless it is in one) with a first commit.
    pub fn init(&self) -> Result<()> {
        if repository_of(&self.dir).is_none() {
            self.run(&["init", "-q"])?;
            self.run(&["symbolic-ref", "HEAD", "refs/heads/main"])?;
            self.run(&["config", "--local", "core.longpaths", "true"])?;
            // Links somebody adds could point anywhere on this computer.
            self.run(&["config", "--local", "core.symlinks", "false"])?;
        }
        Ok(())
    }

    /// Push to `address`, which must be an empty repository.
    pub fn share(&self, address: &str) -> Result<()> {
        if !self.remote(&["ls-remote", "--", address])?.trim().is_empty() {
            return Err(Error::Failed("That repository already has something in it. Make a new empty one (without a readme), or use \"Open a mod from git\" to work on the one that is there.".into()));
        }
        if self.run(&["remote", "get-url", "origin"]).is_ok() {
            self.run(&["remote", "set-url", "--", "origin", address])?;
        } else {
            self.run(&["remote", "add", "--", "origin", address])?;
        }
        self.push()
    }

    /// Clone `address` into `dir`, which must not exist or be empty.
    pub fn download(&self, address: &str, dir: &Path) -> Result<()> {
        if std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some()) {
            return Err(Error::Failed(format!("{} is not empty", dir.display())));
        }
        let new = !dir.exists();
        let to = dir.to_string_lossy();
        // Links in somebody's repository could point anywhere on this computer.
        self.remote(&["clone", "-q", "--config", "core.longpaths=true", "--config", "core.symlinks=false", "--", address, &to]).map(|_| ()).inspect_err(|_| {
            // Half a clone, in a folder that was not there before.
            if new {
                let _ = std::fs::remove_dir_all(dir);
            }
        })
    }

    /// The versions of the project in `range` (`HEAD`, `HEAD..@{upstream}`),
    /// newest first.
    pub fn log(&self, range: &str, skip: usize, n: usize) -> Result<Vec<Commit>> {
        let (n, skip) = (format!("-n{n}"), format!("--skip={skip}"));
        let out = self.run_full(&["log", &n, &skip, "--no-renames", "--name-status", "--relative", "--date=format-local:%Y-%m-%d %H:%M", "--format=%x1e%H%x1f%P%x1f%an%x1f%ar%x1f%ad%x1f%B%x1f", range, "--", "."], None, LOCAL)?;
        let text = String::from_utf8_lossy(&out);
        Ok(text
            .split('\x1e')
            .filter_map(|c| {
                let mut f = c.splitn(7, '\x1f');
                let mut next = || f.next().map(str::to_string);
                let (id, parents, who, when, date, message, files) = (next()?, next()?, next()?, next()?, next()?, next()?, next()?);
                let files = files.lines().filter_map(|l| l.split_once('\t')).filter_map(|(k, p)| Some((k.chars().next()?, p.to_string()))).collect();
                Some(Commit { id, parents: parents.split(' ').filter(|p| !p.is_empty()).map(str::to_string).collect(), who, when, date, message: message.trim().into(), files })
            })
            .collect())
    }

    /// Ids in `range`, for marking what was not sent.
    pub fn ids(&self, range: &str) -> Result<Vec<String>> {
        Ok(self.run(&["rev-list", "-n1000", range])?.lines().map(str::to_string).collect())
    }

    /// A version by its id; only ids are taken, never an option or a name.
    fn known(&self, id: &str) -> Result<String> {
        if id != "HEAD" && (id.len() < 7 || !id.chars().all(|c| c.is_ascii_hexdigit())) {
            return Err(Error::Failed(format!("{id} is not a version")));
        }
        self.run(&["rev-parse", "--verify", "-q", &format!("{id}^{{commit}}")]).map_err(|_| Error::Failed(format!("version {id} is not in this repository")))
    }

    /// The project's files that differ between two versions (`None`: before
    /// the first one), as [`Commit::files`].
    pub fn between(&self, from: Option<&str>, to: &str) -> Result<Vec<(char, String)>> {
        let from = match from {
            Some(f) => self.known(f)?,
            None => String::from_utf8_lossy(&self.run_full(&["mktree"], Some(b""), LOCAL)?).trim().to_string(),
        };
        let to = self.known(to)?;
        let out = self.run_full(&["diff", "--name-status", "--no-renames", "--no-ext-diff", "--relative", "-z", &from, &to, "--", "."], None, LOCAL)?;
        let text = String::from_utf8_lossy(&out);
        let mut parts = text.split('\0');
        let mut files = Vec::new();
        while let (Some(k), Some(p)) = (parts.next(), parts.next()) {
            files.extend(k.chars().next().map(|k| (k, p.to_string())));
        }
        Ok(files)
    }

    /// The bytes of files as they were in versions; `None` where there was none.
    pub fn contents(&self, wanted: &[(String, String)]) -> Result<Vec<Option<Vec<u8>>>> {
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let prefix = self.prefix()?;
        let mut ask = String::new();
        for (id, path) in wanted {
            // One question a line: a name with a line break cannot be asked for.
            let path = if path.contains('\n') { "\u{1}" } else { path.as_str() };
            ask.push_str(&format!("{id}:{prefix}{path}\n"));
        }
        let out = self.run_full(&["cat-file", "--batch"], Some(ask.as_bytes()), LOCAL)?;
        let (mut at, mut files) = (0, Vec::new());
        let bad = || Error::Failed("git gave an answer that could not be read".into());
        for _ in wanted {
            let end = at + out[at..].iter().position(|b| *b == b'\n').ok_or_else(bad)?;
            let head = String::from_utf8_lossy(&out[at..end]).to_string();
            at = end + 1;
            let mut f = head.rsplitn(3, ' ');
            match (f.next().and_then(|n| n.parse::<usize>().ok()), f.next()) {
                (Some(n), Some(kind)) => {
                    files.push((kind == "blob").then(|| out.get(at..at + n).map(<[u8]>::to_vec)).flatten());
                    at += n + 1;
                }
                _ => files.push(None),
            }
        }
        Ok(files)
    }

    /// The project's folder as it was in version `id`, in the files only: the
    /// versions since stay, and what comes of it is committed like any change.
    pub fn restore(&self, id: &str) -> Result<()> {
        let id = self.known(id)?;
        if self.run(&["ls-tree", "--name-only", &id, "--", "."])?.is_empty() {
            return Err(Error::Failed("the mod was not in the repository yet".into()));
        }
        self.run(&["checkout", "-q", "--no-overlay", &id, "--", "."]).map(|_| ())
    }

    /// One file as it was in version `id` (gone, when it was not there).
    pub fn restore_file(&self, id: &str, path: &str) -> Result<()> {
        let id = self.known(id)?;
        let to = path.split('/').fold(self.dir.clone(), |d, p| d.join(p));
        let literal = format!(":(literal){path}");
        if !self.run(&["ls-tree", "--name-only", &id, "--", path])?.is_empty() {
            return self.run(&["checkout", "-q", &id, "--", &literal]).map(|_| ());
        }
        match std::fs::remove_file(&to) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Error::Failed(format!("{}: {e}", to.display()))),
            _ => Ok(()),
        }
    }
}

/// The project (its `project.json`) in a cloned folder: at the top or below.
pub fn find_project(dir: &Path) -> Vec<PathBuf> {
    fn look(dir: &Path, deep: usize, out: &mut Vec<PathBuf>) {
        let f = dir.join("project.json");
        let ours = |f: &Path| std::fs::read(f).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).is_some_and(|v| v["format"].is_u64());
        if f.is_file() && ours(&f) {
            out.push(f);
            return;
        }
        if deep == 0 {
            return;
        }
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && !e.file_name().to_string_lossy().starts_with('.')).map(|e| e.path()).collect();
        dirs.sort();
        for d in dirs {
            look(&d, deep - 1, out);
        }
    }
    let mut out = Vec::new();
    look(dir, 3, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Team {
        root: PathBuf,
    }

    impl Team {
        fn new(name: &str) -> Team {
            let root = std::env::temp_dir().join(format!("tempest-git-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("server.git")).unwrap();
            let t = Team { root };
            t.git("server.git").run(&["init", "-q", "--bare"]).unwrap();
            t.git("server.git").run(&["symbolic-ref", "HEAD", "refs/heads/main"]).unwrap();
            t
        }
        fn git(&self, dir: &str) -> Git {
            Git::new(&self.root.join(dir), &self.root.join("scratch"))
        }
        fn address(&self) -> String {
            self.root.join("server.git").to_string_lossy().to_string()
        }
        /// Two people with the same project, `file` in it.
        fn two(&self, files: &[(&str, &str)]) -> (Git, Git) {
            std::fs::create_dir_all(self.root.join("a")).unwrap();
            let a = self.git("a");
            for (f, c) in files {
                put(&a, f, c);
            }
            // What keeps the edits' bytes on Windows, where git changes line ends.
            tempest_assets::project::write_git_files(&a.dir).unwrap();
            a.init().unwrap();
            a.set_identity("Ann", "ann@example.com").unwrap();
            assert!(a.commit("First").unwrap());
            a.share(&self.address()).unwrap();
            self.git("").download(&self.address(), &self.root.join("b")).unwrap();
            let b = self.git("b");
            b.set_identity("Bo", "bo@example.com").unwrap();
            (a, b)
        }
    }

    impl Drop for Team {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn put(g: &Git, f: &str, c: &str) {
        let p = g.dir.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, c).unwrap();
    }
    fn get(g: &Git, f: &str) -> Option<String> {
        std::fs::read_to_string(g.dir.join(f)).ok()
    }

    #[test]
    fn two_people_share_changes() {
        let t = Team::new("share");
        let (a, b) = t.two(&[("project.json", "{\"format\":1}\n"), ("edits/tables/x/1.json", "1\n")]);
        let s = b.status().unwrap();
        assert_eq!((s.branch.as_deref(), s.upstream.as_deref(), s.ahead, s.behind, s.born, s.remote), (Some("main"), Some("origin/main"), 0, 0, true, true));
        assert_eq!(find_project(&t.root.join("b")), [t.root.join("b").join("project.json")]);
        put(&a, "edits/tables/x/2.json", "2\n");
        put(&b, "edits/tables/x/3.json", "3\n");
        assert_eq!(a.status().unwrap().changed, ["edits/tables/x/2.json"]);
        a.commit("Two").unwrap();
        a.push().unwrap();
        b.commit("Three").unwrap();
        // Somebody was faster.
        assert_eq!(b.push(), Err(Error::Behind));
        b.fetch().unwrap();
        let s = b.status().unwrap();
        assert_eq!((s.ahead, s.behind), (1, 1));
        assert!(b.merge().unwrap().is_empty());
        b.push().unwrap();
        a.fetch().unwrap();
        assert!(a.merge().unwrap().is_empty());
        assert_eq!(get(&a, "edits/tables/x/3.json").as_deref(), Some("3\n"));
        let log = a.log("HEAD", 0, 10).unwrap();
        assert!(log.iter().any(|c| c.who == "Bo" && c.message == "Three" && c.files == [('A', "edits/tables/x/3.json".to_string())]), "{log:?}");
        assert!(!a.commit("Nothing").unwrap());
    }

    #[test]
    fn both_change_a_file() {
        let t = Team::new("conflict");
        let lines = |m: &str| format!("a\nb\nc\nd\ne\nf\n{m}\n");
        let (a, b) = t.two(&[("edits/tables/x/1.json", &lines("0")), ("edits/tables/x/2.json", "2\n"), ("mod-files/a.lua", &lines("0")), ("README.txt", "r\n")]);
        put(&a, "edits/tables/x/1.json", &lines("1"));
        put(&a, "mod-files/a.lua", &lines("1"));
        put(&a, "edits/tables/x/2.json", "changed\n");
        a.commit("A").unwrap();
        a.push().unwrap();
        // Another line: git would merge both, the Studio does the row itself.
        put(&b, "edits/tables/x/1.json", &format!("z\n{}", lines("0")));
        put(&b, "mod-files/a.lua", &format!("z\n{}", lines("0")));
        std::fs::remove_file(b.dir.join("edits/tables/x/2.json")).unwrap();
        b.commit("B").unwrap();
        b.fetch().unwrap();
        let c = b.merge().unwrap();
        assert_eq!(c.iter().map(|c| c.path.as_str()).collect::<Vec<_>>(), ["edits/tables/x/1.json", "edits/tables/x/2.json"]);
        assert_eq!(get(&b, "mod-files/a.lua").unwrap().replace('\r', ""), format!("z\n{}", lines("1")));
        assert_eq!(b.status().unwrap().going, Going::Merge);
        assert!(c[0].base.is_some() && c[1].mine.is_none() && c[1].theirs.is_some());
        assert_eq!(b.version(&c[0].path, c[0].theirs.as_ref().unwrap()).unwrap(), lines("1").as_bytes());
        assert!(b.who_else(&c[0].path).unwrap().starts_with("Ann, "));
        // Called off: as it was.
        b.abort_merge().unwrap();
        assert_eq!((b.status().unwrap().going, get(&b, "edits/tables/x/2.json")), (Going::Nothing, None));
        // Answered.
        b.merge().unwrap();
        put(&b, "edits/tables/x/1.json", "both\n");
        std::fs::remove_file(b.dir.join("edits/tables/x/2.json")).unwrap();
        for c in b.conflicts().unwrap() {
            b.resolved(&c.path).unwrap();
        }
        b.finish_merge().unwrap();
        b.push().unwrap();
        a.fetch().unwrap();
        a.merge().unwrap();
        assert_eq!((get(&a, "edits/tables/x/1.json").as_deref(), get(&a, "edits/tables/x/2.json")), (Some("both\n"), None));
    }

    #[test]
    fn only_the_project_is_committed() {
        let t = Team::new("inside");
        let (a, _) = t.two(&[("mods/x/project.json", "{\"format\":1}"), ("other/notes.txt", "n")]);
        put(&a, "other/notes.txt", "changed");
        put(&a, "mods/x/edits/tables/x/1.json", "1");
        a.run(&["add", "other/notes.txt"]).unwrap();
        let p = t.git("a/mods/x");
        assert_eq!(p.status().unwrap().changed, ["edits/tables/x/1.json"]);
        p.commit("Mod").unwrap();
        assert_eq!(p.log("HEAD", 0, 1).unwrap()[0].files, [('A', "edits/tables/x/1.json".to_string())]);
        assert_eq!(a.run(&["diff", "--cached", "--name-only"]).unwrap(), "other/notes.txt");
    }

    #[test]
    fn versions_are_read_and_brought_back() {
        let t = Team::new("back");
        // In a folder of a repository, with something beside it.
        let (a, _) = t.two(&[("mods/x/project.json", "one"), ("mods/x/edits/tables/x/1.json", "1\r\n\0"), ("mods/x/edits/tables/x/a b.json", "b"), ("notes.txt", "n")]);
        let p = t.git("a/mods/x");
        put(&p, "project.json", "two");
        put(&p, "edits/tables/x/1.json", "11");
        put(&p, "edits/tables/x/new.json", "new");
        std::fs::remove_file(p.dir.join("edits/tables/x/a b.json")).unwrap();
        let s = p.status().unwrap();
        let mut seen: Vec<(char, &str)> = s.kinds.iter().copied().zip(s.changed.iter().map(String::as_str)).collect();
        seen.sort();
        assert_eq!(seen, [('A', "edits/tables/x/new.json"), ('D', "edits/tables/x/a b.json"), ('M', "edits/tables/x/1.json"), ('M', "project.json")]);
        p.commit("Second\n\nwith more").unwrap();
        put(&a, "notes.txt", "later");
        a.commit("Beside").unwrap();
        let log = p.log("HEAD", 0, 10).unwrap();
        assert_eq!(log.iter().map(|c| c.message.as_str()).collect::<Vec<_>>(), ["Second\n\nwith more", "First"]);
        assert_eq!(p.log("HEAD", 1, 10).unwrap().len(), 1);
        assert_eq!((log[0].parents.clone(), log[1].parents.len(), log[0].date.len()), (vec![log[1].id.clone()], 0, 16));
        assert_eq!(p.ids("@{upstream}..HEAD").unwrap().len(), 2);
        let mut files = p.between(Some(&log[1].id), &log[0].id).unwrap();
        files.sort();
        assert_eq!(files.iter().map(|f| f.0).collect::<String>(), "ADMM");
        assert_eq!(p.between(None, &log[1].id).unwrap().len(), 3);
        let ask = |id: &str, f: &str| (id.to_string(), f.to_string());
        let got = p.contents(&[ask(&log[1].id, "edits/tables/x/1.json"), ask(&log[1].id, "edits/tables/x/new.json"), ask(&log[1].id, "edits/tables/x/a b.json"), ask("HEAD", "project.json")]).unwrap();
        assert_eq!(got, [Some(b"1\r\n\0".to_vec()), None, Some(b"b".to_vec()), Some(b"two".to_vec())]);
        // One file, then everything; the versions since stay.
        p.restore_file(&log[1].id, "edits/tables/x/a b.json").unwrap();
        p.restore_file(&log[1].id, "edits/tables/x/new.json").unwrap();
        assert_eq!((get(&p, "edits/tables/x/a b.json").as_deref(), get(&p, "edits/tables/x/new.json"), get(&p, "project.json").as_deref()), (Some("b"), None, Some("two")));
        p.commit("Put back").unwrap();
        put(&p, "edits/tables/x/new.json", "again");
        p.commit("Again").unwrap();
        p.restore(&log[1].id).unwrap();
        assert_eq!((get(&p, "edits/tables/x/1.json").as_deref(), get(&p, "edits/tables/x/new.json"), get(&p, "project.json").as_deref()), (Some("1\r\n\0"), None, Some("one")));
        assert_eq!(get(&a, "notes.txt").as_deref(), Some("later"));
        assert!(p.commit("Back").unwrap());
        assert_eq!(p.log("HEAD", 0, 10).unwrap().len(), 5);
        assert!(p.between(Some(&log[1].id), "HEAD").unwrap().is_empty());
        for bad in ["--output=x", "main", "", "zzzzzzzz", "0123456789"] {
            assert!(p.restore(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_used_repository_is_not_pushed_to() {
        let t = Team::new("used");
        t.two(&[("project.json", "{}")]);
        std::fs::create_dir_all(t.root.join("c")).unwrap();
        let c = t.git("c");
        put(&c, "project.json", "{}");
        c.init().unwrap();
        c.set_identity("Cy", "cy@example.com").unwrap();
        c.commit("Mine").unwrap();
        assert!(matches!(c.share(&t.address()), Err(Error::Failed(e)) if e.contains("already has something")));
        assert!(!c.status().unwrap().remote);
        // Nor cloned over something.
        assert!(matches!(t.git("").download(&t.address(), &t.root.join("c")), Err(Error::Failed(e)) if e.contains("not empty")));
    }

    #[test]
    fn cancelling_stops_git() {
        let t = Team::new("cancel");
        let (a, _) = t.two(&[("project.json", "{}")]);
        a.cancel.store(true, Ordering::SeqCst);
        assert_eq!(a.fetch(), Err(Error::Cancelled));
    }

    #[test]
    fn addresses() {
        for ok in ["https://github.com/a/b", "https://github.com/a/b.git", "ssh://git@host:22/a", "git@github.com:a/b.git", "host:a/b"] {
            assert!(check_address(ok).is_ok(), "{ok}");
        }
        for bad in ["", "-u x", "--upload-pack=x", "http://x/y", "ext::sh -c x", "file:///x", "git://x/y", "https://me:secret@github.com/a/b", "https://token@github.com/a", "https://", "ssh://-oProxyCommand=x/y", "-x:y", "x:-y", "a b:c", "https://github.com"] {
            assert!(check_address(bad).is_err(), "{bad}");
        }
        assert_eq!(name_of("https://github.com/a/My-Mod.git/"), "My-Mod");
        assert_eq!(name_of("git@github.com:mod"), "mod");
        assert_eq!(name_of("https://x/.."), "mod");
        assert_eq!(without_secrets("fatal: 'https://me:tok@github.com/a@b' and ssh://git@h/x"), "fatal: 'https://github.com/a@b' and ssh://h/x");
    }
}

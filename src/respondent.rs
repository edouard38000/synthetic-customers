//! The Respondent interface: asks one Synthetic customer about one Concept.
//!
//! Real Respondents run one subprocess per Synthetic customer: `claude -p`
//! (Claude Code) or `codex exec` (Codex). They inherit the user's own sign-in
//! from the environment; this tool never passes or logs a key or token. It only
//! looks whether an API key is set, to say that the key pays for the calls.

use crate::customer_mix::SyntheticCustomer;
use crate::interrupt;
use crate::run_file::{Concept, Model};
use anyhow::{Context, Result, bail};
use indexmap::IndexMap;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// A failed call that another try can fix: the connection dropped, the answer
/// took too long or the server was overloaded. A run asks that customer again;
/// any other error (a usage limit, a login problem) stops it at once.
#[derive(Debug)]
pub struct TryAgain(pub String);

impl std::fmt::Display for TryAgain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TryAgain {}

/// Plays one Synthetic customer and returns their answer in their own words.
pub trait Respondent: Send + Sync {
    /// `index` is the customer's position within the Concept (0-based). An
    /// error that holds a [`TryAgain`] is worth another try.
    fn answer(
        &self,
        concept: &Concept,
        index: usize,
        customer: &SyntheticCustomer,
    ) -> Result<String>;

    /// Rough seconds one answer takes, for the time estimate shown before a
    /// run starts.
    fn seconds_per_answer(&self) -> f64 {
        10.0
    }

    /// The environment variable whose API key pays for the calls, if one does:
    /// a run says so before it asks anyone.
    fn paying_key(&self) -> Option<&'static str> {
        None
    }
}

/// The question every Synthetic customer is asked, following the paper's
/// purchase-intent prompt (arXiv 2510.08338, App. A.4): impersonate a
/// consumer with these attributes in a product survey, here is the Concept,
/// "How likely are you to purchase the product?", answer briefly in your own
/// words.
pub fn prompt(concept: &Concept, customer: &SyntheticCustomer) -> String {
    let mut p = String::from(
        "You are taking part in a consumer survey about a new product. \
         Impersonate a consumer with the following attributes:\n",
    );
    for (attribute, value) in &customer.attributes {
        p.push_str(&format!("- {attribute}: {value}\n"));
    }
    p.push_str(
        "\nStay in this role for the whole survey and answer as this person would, \
         from their own life, needs and budget.\n\nHere is the product concept:\n\n",
    );
    p.push_str(concept.text.trim());
    p.push('\n');
    if let Some(image) = &concept.image {
        p.push_str(&format!(
            "\nThe concept also has an image, at {}. Look at it before you answer.\n",
            image.display()
        ));
    }
    p.push_str(
        "\nHow likely are you to purchase the product? Answer briefly, in one or two \
         sentences of your own words, as this consumer would. Do not answer with a number \
         or a rating scale.\n",
    );
    p
}

/// Which command-line runner plays the Synthetic customers.
#[derive(Debug, Clone)]
pub enum CliRespondent {
    /// `claude -p --model <model>` (Claude Code).
    Claude(Model),
    /// `codex exec` with the user's default Codex model.
    Codex,
}

/// How long one Synthetic customer may take before the call is stopped.
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(300);

/// Gives each customer call its own private working folder.
static CALLS: AtomicUsize = AtomicUsize::new(0);

impl CliRespondent {
    /// The program's name, as in the run file's `respondent`.
    pub fn name(&self) -> &'static str {
        match self {
            CliRespondent::Claude(_) => "claude",
            CliRespondent::Codex => "codex",
        }
    }

    /// Starts the program by its full path: on Windows the bare name only ever
    /// finds an `.exe`, and npm installs `claude.cmd` and `codex.cmd`. A program
    /// that is not on the PATH keeps its bare name and fails to start.
    fn start(&self) -> Command {
        Command::new(which::which(self.name()).unwrap_or_else(|_| self.name().into()))
    }

    /// `image` is the private copy of the Concept's image, if any.
    fn command(&self, image: Option<&Path>, work: &Path, last_message: &Path) -> Command {
        let mut cmd = self.start();
        match self {
            CliRespondent::Claude(model) => {
                cmd.args(["-p", "--model", model.as_str(), "--output-format", "text"])
                    .args(["--no-session-persistence", "--disable-slash-commands"])
                    .args(["--strict-mcp-config", "--setting-sources", ""]);
                if image.is_some() {
                    // The only tool a customer gets is reading the Concept's
                    // image, from a private folder holding nothing else.
                    cmd.args(["--tools", "Read", "--allowed-tools", "Read", "--add-dir"])
                        .arg(work);
                } else {
                    cmd.args(["--tools", ""]);
                }
                cmd
            }
            CliRespondent::Codex => {
                // `-` (prompt on stdin) comes before `--image`, which takes
                // several values and would swallow it.
                cmd.args(["exec", "--skip-git-repo-check", "--sandbox", "read-only"])
                    .args(["--color", "never", "--output-last-message"])
                    .arg(last_message)
                    .arg("-");
                if let Some(image) = image {
                    cmd.arg("--image").arg(image);
                }
                cmd
            }
        }
    }

    fn program(&self) -> &'static str {
        match self {
            CliRespondent::Claude(_) => "claude -p",
            CliRespondent::Codex => "codex exec",
        }
    }

    /// Whether the program is on the PATH and starts.
    pub fn is_installed(&self) -> bool {
        self.start()
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    /// Fail early, before any customer is asked, when the command-line
    /// runner is not installed.
    pub fn check_installed(&self) -> Result<()> {
        if !self.is_installed() {
            let name = self.name();
            bail!(
                "`{name}` is not installed or not on the PATH: real Synthetic customers need \
                 {} (respondent = \"{name}\" in the run file)",
                self.program()
            );
        }
        Ok(())
    }

    fn ask(&self, concept: &Concept, customer: &SyntheticCustomer, work: &Path) -> Result<String> {
        let image = match &concept.image {
            Some(original) => {
                let name = original
                    .file_name()
                    .unwrap_or(std::ffi::OsStr::new("image"));
                let copy = work.join(name);
                std::fs::copy(original, &copy).with_context(|| {
                    format!("cannot copy the image of Concept `{}`", concept.name)
                })?;
                Some(copy)
            }
            None => None,
        };
        let concept = Concept {
            image: image.clone(),
            ..concept.clone()
        };
        let last_message = work.join("answer.txt");
        let mut cmd = self.command(image.as_deref(), work, &last_message);
        cmd.current_dir(work);
        let stdout = run_with_timeout(cmd, &prompt(&concept, customer), ANSWER_TIMEOUT)?;
        let answer = match self {
            CliRespondent::Claude(_) => stdout,
            CliRespondent::Codex => {
                std::fs::read_to_string(&last_message).context("codex exec wrote no answer")?
            }
        };
        let answer = answer.trim().to_string();
        if answer.is_empty() {
            bail!("it returned an empty answer");
        }
        Ok(answer)
    }
}

impl Respondent for CliRespondent {
    fn answer(
        &self,
        concept: &Concept,
        _index: usize,
        customer: &SyntheticCustomer,
    ) -> Result<String> {
        // Each call runs in its own new folder, outside the user's project,
        // so no project instructions or other files reach the customer.
        let work = std::env::temp_dir().join(format!(
            "synthetic-customers-{}-{}",
            std::process::id(),
            CALLS.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir(&work).with_context(|| format!("cannot create {}", work.display()))?;
        let answer = self.ask(concept, customer, &work);
        // A call that was just stopped can hold on to its folder for a moment.
        let ended = Instant::now();
        while std::fs::remove_dir_all(&work).is_err() && ended.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(50));
        }
        answer.with_context(|| format!("{} failed", self.program()))
    }

    fn seconds_per_answer(&self) -> f64 {
        match self {
            CliRespondent::Claude(Model::Haiku) => 8.0,
            CliRespondent::Claude(Model::Sonnet) => 12.0,
            CliRespondent::Claude(Model::Opus) => 20.0,
            CliRespondent::Codex => 20.0,
        }
    }

    /// `claude -p` and `codex exec` both use this key instead of the user's
    /// subscription whenever it is set. Its value is never kept or shown.
    fn paying_key(&self) -> Option<&'static str> {
        let variable = match self {
            CliRespondent::Claude(_) => "ANTHROPIC_API_KEY",
            CliRespondent::Codex => "CODEX_API_KEY",
        };
        std::env::var_os(variable)
            .is_some_and(|key| !key.is_empty())
            .then_some(variable)
    }
}

/// Run `cmd` with `input` on stdin; return stdout, or fail with the end of what
/// it said when it exits non-zero. A call that takes longer than `timeout` is
/// stopped, and so is one that is running when Ctrl-C is pressed.
fn run_with_timeout(mut cmd: Command, input: &str, timeout: Duration) -> Result<String> {
    // Its own process group, so that stopping it also stops anything it started,
    // and so that Ctrl-C reaches this program only, which then stops the call.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        &mut cmd,
        0x0000_0200, // CREATE_NEW_PROCESS_GROUP
    );
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("cannot start it: is it installed and on the PATH?")?;
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let text = input.to_string();
    std::thread::spawn(move || stdin.write_all(text.as_bytes()));
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let mut stderr = child.stderr.take().expect("stderr is piped");
    let (out_tx, out_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut s = String::new();
        let _ = out_tx.send(stdout.read_to_string(&mut s).map(|_| s));
    });
    let (err_tx, err_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        let _ = err_tx.send(s);
    });

    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > timeout {
            kill_group(&mut child);
            let late = format!("no answer after {} seconds", timeout.as_secs());
            return Err(TryAgain(late).into());
        }
        if interrupt::pressed() {
            kill_group(&mut child);
            bail!("stopped by Ctrl-C");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    // A process it left behind may hold the pipes open: don't wait forever.
    let grace = Duration::from_secs(5);
    let out = match out_rx.recv_timeout(grace) {
        Ok(out) => out.context("cannot read its output")?,
        Err(_) => {
            kill_group(&mut child);
            bail!("its output did not close after it exited");
        }
    };
    let err = err_rx.recv_timeout(grace).unwrap_or_default();
    if !status.success() {
        // Claude Code prints most of its errors on stdout, sometimes after a
        // warning on stderr, so both count. Codex repeats the prompt on stderr:
        // it is left out, or the Concept's words could pass for the error's.
        let said = format!("{} {out}", err.replace(input.trim(), " "));
        let words: Vec<&str> = said.split_whitespace().collect();
        let chars: Vec<char> = words.join(" ").chars().collect();
        let tail: String = chars[chars.len().saturating_sub(500)..].iter().collect();
        let failure = format!("exited with {status}: {tail}");
        if another_try_can_fix(&tail) {
            return Err(TryAgain(failure).into());
        }
        bail!(failure);
    }
    Ok(out)
}

/// Whether a failed call is worth another try, from what the program said.
/// Anything not listed stops the run: better to stop once too often than to
/// spend time and calls on something that cannot work. The wording is that of
/// Claude Code's error reference (code.claude.com/docs/en/errors) and of
/// Codex's source (codex-rs/protocol/src/error.rs).
fn another_try_can_fix(said: &str) -> bool {
    /// A limit, a login or a setup problem, whatever else the error says.
    const STOP: [&str; 12] = [
        "usage limit",
        "hit your",
        "spend limit",
        "credit",
        "quota",
        "budget",
        "log in",
        "logged in",
        "login",
        "authenticat",
        "api key",
        "certificate",
    ];
    const TRY_AGAIN: [&str; 25] = [
        // The server failed or is overloaded.
        "api error: 5",
        "unexpected status 5",
        "last status: 5",
        "last status: 429",
        "rejected (429)",
        "rate limit exceeded",
        "temporarily limiting requests",
        "overloaded",
        "high load",
        "high demand",
        "capacity",
        // The connection dropped, or the answer did not arrive whole.
        "unable to connect",
        "can't reach the api",
        "no internet",
        "connection refused",
        "connection dropped",
        "connection failed",
        "socket is closed",
        "stream disconnected",
        "reading the server response",
        "response was produced",
        // It took too long.
        "timed out",
        "timeout",
        "no response from api",
        // Another call was renewing the login that all of them share.
        "usually transient",
    ];
    let said = said
        .to_lowercase()
        // "temporarily limiting requests (not your usage limit)"
        .replace("not your usage limit", "");
    let has = |list: &[&str]| list.iter().any(|words| said.contains(words));
    // The half answer stands before this notice, and "over my budget" in it is
    // not a limit.
    said.contains("response above may be incomplete") || (!has(&STOP) && has(&TRY_AGAIN))
}

/// Stop a call and everything it started. On Unix it is asked first and forced
/// after two seconds: Claude Code can hold a lock on the login it shares with
/// the user's other sessions, and a forced stop can leave that lock behind.
fn kill_group(child: &mut std::process::Child) {
    let run = |program: &str, args: &[&str]| {
        let _ = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    };
    let id = child.id();
    if cfg!(windows) {
        run("taskkill", &["/PID", &id.to_string(), "/T", "/F"]);
    } else {
        let group = format!("-{id}");
        run("kill", &["-TERM", &group]);
        let asked = Instant::now();
        while asked.elapsed() < Duration::from_secs(2) && matches!(child.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(50));
        }
        run("kill", &["-KILL", &group]);
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Canned answers for tests, from a JSON file mapping each Concept's name to
/// a list of answers: `{"Mint toothpaste": ["4", "I'd buy it, 5"]}`.
/// Customer `i` of a Concept gets answer `i` modulo the list length.
///
/// For resume tests it can log every call to a file (one `concept<TAB>index`
/// line per call) and fail every call after the first `fail_after`, the way
/// a usage limit stops a real run.
pub struct FakeRespondent {
    answers: IndexMap<String, Vec<String>>,
    calls_log: Option<Mutex<File>>,
    fail_after: Option<usize>,
    calls: AtomicUsize,
}

impl FakeRespondent {
    pub fn load(path: &Path, concepts: &[Concept]) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("cannot read fake answers {}", path.display()))?;
        let answers: IndexMap<String, Vec<String>> = serde_json::from_str(&text)
            .with_context(|| format!("invalid fake answers {}", path.display()))?;
        for c in concepts {
            match answers.get(&c.name) {
                None => bail!("fake answers have no entry for Concept `{}`", c.name),
                Some(list) if list.is_empty() => {
                    bail!("fake answers for Concept `{}` are empty", c.name)
                }
                Some(_) => {}
            }
        }
        Ok(Self {
            answers,
            calls_log: None,
            fail_after: None,
            calls: AtomicUsize::new(0),
        })
    }

    /// Append one line per call to `path`.
    pub fn with_calls_log(mut self, path: &Path) -> Result<Self> {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .with_context(|| format!("cannot open fake calls log {}", path.display()))?;
        self.calls_log = Some(Mutex::new(file));
        Ok(self)
    }

    /// Answer the first `n` calls, then fail like a usage limit.
    pub fn failing_after(mut self, n: usize) -> Self {
        self.fail_after = Some(n);
        self
    }
}

impl Respondent for FakeRespondent {
    fn answer(
        &self,
        concept: &Concept,
        index: usize,
        _customer: &SyntheticCustomer,
    ) -> Result<String> {
        if let Some(log) = &self.calls_log {
            let mut file = log.lock().expect("calls log lock");
            writeln!(file, "{}\t{index}", concept.name)?;
        }
        let call = self.calls.fetch_add(1, Ordering::SeqCst);
        if self.fail_after.is_some_and(|n| call >= n) {
            bail!("fake usage limit reached");
        }
        let list = &self.answers[&concept.name];
        Ok(list[index % list.len()].clone())
    }

    fn seconds_per_answer(&self) -> f64 {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn prompt_names_every_attribute_the_concept_and_the_question() {
        let concept = Concept {
            name: "Mint".into(),
            text: "A mint toothpaste.".into(),
            image: Some(PathBuf::from("/tmp/mint.png")),
        };
        let customer = SyntheticCustomer {
            attributes: [("age", "35-54"), ("income", "middle")]
                .into_iter()
                .map(|(a, v)| (a.to_string(), v.to_string()))
                .collect(),
        };
        let p = prompt(&concept, &customer);
        assert!(p.contains("Impersonate a consumer"));
        assert!(p.contains("- age: 35-54\n- income: middle\n"));
        assert!(p.contains("A mint toothpaste."));
        assert!(p.contains("/tmp/mint.png"));
        assert!(p.contains("How likely are you to purchase the product?"));
    }

    /// The exact messages of Claude Code's error reference and Codex's source.
    #[test]
    fn a_dropped_connection_a_timeout_or_an_overloaded_server_is_worth_another_try() {
        for said in [
            "API Error: 500 Internal server error. This is a server-side issue, usually temporary \
             — try again in a moment. If it persists, check https://status.claude.com.",
            "API Error: 502 Bad Gateway",
            "API Error: Repeated 529 Overloaded errors. The API is at capacity — this is usually \
             temporary. Try again in a moment. If it persists, check https://status.claude.com.",
            "Opus is experiencing high load. Switch to Sonnet.",
            "API Error: Server is temporarily limiting requests (not your usage limit)",
            "API Error: Request rejected (429) · Too Many Requests",
            "Request timed out",
            "API Error: No response from API (waited 3m, then 10m on the retry).",
            "API Error: Connection lost mid-response. The response above may be incomplete.",
            "API Error: The response stopped arriving. The response above may be incomplete.",
            "The response stalled before a response was produced",
            "Part of the response never arrived and no response was produced. Try again.",
            "Unable to connect to API. Check your internet connection",
            "Unable to connect to API (ECONNREFUSED)",
            "Connection refused — a firewall or proxy may be blocking it (ConnectionRefused)",
            "Can't reach the API server — check your internet or DNS (ENOTFOUND)",
            "No internet route — check your connection or VPN (EHOSTUNREACH)",
            "Connection dropped (ECONNRESET)",
            "Socket is closed",
            "Failed to refresh OAuth token: another Claude Code process is refreshing it or \
             exited mid-refresh. This is usually transient; retry in a minute, and if it persists \
             close other Claude Code processes or sign in again",
            "ERROR: stream disconnected before completion: error sending request",
            "ERROR: request timed out",
            "ERROR: rate limit exceeded: Please try again in 1.2s.",
            "ERROR: Connection failed: error sending request",
            "ERROR: Error while reading the server response: error decoding response body",
            "ERROR: exceeded retry limit, last status: 429 Too Many Requests",
            "ERROR: unexpected status 503 Service Unavailable: upstream connect error",
            "ERROR: Selected model is at capacity. Please try a different model.",
            "ERROR: We’re currently experiencing high demand, which may cause temporary errors.",
        ] {
            assert!(another_try_can_fix(said), "{said}");
        }
    }

    #[test]
    fn a_limit_a_login_a_setup_problem_or_an_unknown_error_is_not_worth_another_try() {
        for said in [
            "You've hit your session limit · resets 3:45pm",
            "You've hit your monthly spend limit · raise it at https://claude.ai/settings/usage",
            "spend limit reached · resets Dec 1",
            "Credit balance is too low",
            "Not logged in · Please run /login",
            "Invalid API key · Fix external API key",
            "Failed to authenticate. API Error: 401 OAuth access token has expired",
            "Failed to authenticate: OAuth token revoked. Please log in again or contact your \
             administrator.",
            "Failed to refresh OAuth token: the disk that holds the Claude Code config directory \
             is full",
            "Unable to connect to API: SSL certificate verification failed \
             (UNABLE_TO_GET_ISSUER_CERT_LOCALLY).",
            "Couldn't connect through your proxy (ERR_PROXY_TUNNEL) — the proxy refused the tunnel",
            "ERROR: You’ve hit your usage limit. Visit https://chatgpt.com/settings/usage to \
             purchase more credits or try again at 3:45 PM.",
            "ERROR: Your workspace is out of credits. Add credits to continue.",
            "ERROR: Quota exceeded. Check your plan and billing details.",
            "ERROR: budget reached",
            "ERROR: exceeded retry limit, last status: 401 Unauthorized",
            "ERROR: unexpected status 400 Bad Request: the model is not supported",
            // A warning about something else does not hide the real reason.
            "Warning: a settings request timed out Not logged in · Please run /login",
            "something new",
            "",
        ] {
            assert!(!another_try_can_fix(said), "{said}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_call_that_takes_too_long_is_worth_another_try() {
        let mut cmd = Command::new("sleep");
        cmd.arg("30");
        let started = Instant::now();
        let e = run_with_timeout(cmd, "", Duration::from_millis(200)).unwrap_err();
        assert!(e.is::<TryAgain>(), "{e:#}");
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "it was stopped"
        );
    }
}

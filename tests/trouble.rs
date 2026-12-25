//! A survey that meets trouble, through the binary: a dropped connection, a usage limit, a
//! login problem, Ctrl-C. A stand-in `claude` or `codex` on the PATH plays the customers (the
//! real ones are never called in tests); its errors are the ones their documentation or source
//! gives.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// Two Concepts, so that a survey of two customers makes four calls.
const CONCEPTS: &str = r#"
[[concepts]]
name = "Mint toothpaste"
text = "A toothpaste with real mint leaves."

[[concepts]]
name = "Charcoal toothpaste"
text = "A black toothpaste with activated charcoal."

[customer_mix.gender]
"woman" = 0.5
"man" = 0.5
"#;

/// Writes one line to the `calls` file, then goes on.
const COUNT: &str = "cat > /dev/null\necho call >> \"$dir/calls\"\n";

/// The very first call answers at once. A later one waits for the file that its run names in
/// `GO` (for 20 seconds at most, in case a test fails).
const ANSWER_ONCE_THEN_WAIT: &str = r#"cat > /dev/null
echo call >> "$dir/calls"
n=0
while [ "$(wc -l < "$dir/calls")" -gt 1 ] && [ ! -e "$dir/$GO" ] && [ $n -lt 200 ]; do
    sleep 0.1
    n=$((n + 1))
done
echo 'I would buy it, 4.'"#;

struct Survey {
    dir: TempDir,
}

impl Survey {
    fn new(head: &str) -> Self {
        let dir = TempDir::new().unwrap();
        std::fs::create_dir(dir.path().join("bin")).unwrap();
        let run_file = format!("scorer = \"fake\"\n{head}\n{CONCEPTS}");
        std::fs::write(dir.path().join("run.toml"), run_file).unwrap();
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Install a stand-in program; `$dir` in its script is this survey's folder.
    fn stand_in(&self, program: &str, script: &str) {
        let path = self.path("bin").join(program);
        let script = format!(
            "#!/bin/sh\n[ \"$1\" = --version ] && exit 0\ndir='{}'\n{script}\n",
            self.dir.path().display()
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn command(&self, extra: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_synthetic-customers"));
        command
            .arg("run")
            .arg(self.path("run.toml"))
            .arg("--out")
            .arg(self.path("out"))
            .args(extra)
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.path("bin").display()),
            );
        command
    }

    fn run(&self, extra: &[&str]) -> Output {
        self.command(extra).output().unwrap()
    }

    /// Start a run beside the others; see [`ANSWER_ONCE_THEN_WAIT`]. The folders of its calls go
    /// into this survey's folder, because a killed run cannot remove them.
    fn start(&self, extra: &[&str], go: &str) -> Child {
        self.command(extra)
            .env("GO", go)
            .env("TMPDIR", self.dir.path())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn report(&self, extra: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_synthetic-customers"))
            .arg("report")
            .arg(self.path("out"))
            .args(extra)
            .output()
            .unwrap()
    }

    fn lines(&self, name: &str) -> usize {
        std::fs::read_to_string(self.path(name))
            .unwrap_or_default()
            .lines()
            .count()
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Claude Code prints the half answer that it got, then the notice: the customer's own words
/// ("budget") must not be taken for a limit.
#[test]
fn a_dropped_connection_is_tried_again_and_the_survey_goes_on() {
    let s = Survey::new("customers_per_concept = 2\nconcurrency = 1");
    s.stand_in(
        "claude",
        &format!(
            "{COUNT}if [ \"$(wc -l < \"$dir/calls\")\" -eq 2 ]; then\n\
             echo 'It is a bit over my weekly budget, but'\n\
             echo 'API Error: Connection lost mid-response. The response above may be incomplete.'\n\
             exit 1\nfi\necho 'I would probably buy it, 4.'"
        ),
    );
    let output = s.run(&[]);
    let err = stderr(&output);
    assert!(output.status.success(), "{err}");
    assert_eq!(
        s.lines("calls"),
        5,
        "four customers, one of them asked twice"
    );
    assert_eq!(s.lines("out/answers.jsonl"), 4);
    let told: Vec<&str> = err.lines().filter(|l| l.contains("again")).collect();
    assert_eq!(told.len(), 1, "{err}");
    assert!(
        told[0].contains("customer 2 of Concept `Mint toothpaste`"),
        "{err}"
    );
    assert!(told[0].contains("Connection lost mid-response"), "{err}");
    assert!(told[0].contains("trying again in 5 seconds"), "{err}");
}

/// Asking again cannot fix these, so the survey stops after one call, with the reason and how
/// to go on. Claude Code prints most of its errors on stdout, sometimes after a warning on
/// stderr: the warning must not hide the reason, nor be taken for it.
#[test]
fn a_usage_limit_a_login_problem_or_an_unknown_error_stops_the_survey_at_once() {
    for (script, reason) in [
        (
            "echo \"You've hit your session limit · resets 3:45pm\"",
            "You've hit your session limit",
        ),
        (
            "echo 'Warning: a settings request timed out' >&2\n\
             echo 'Not logged in · Please run /login'",
            "Not logged in",
        ),
        ("echo 'A new kind of error' >&2", "A new kind of error"),
    ] {
        let s = Survey::new("customers_per_concept = 2\nconcurrency = 1");
        s.stand_in("claude", &format!("{COUNT}{script}\nexit 1"));
        let output = s.run(&[]);
        let err = stderr(&output);
        assert!(!output.status.success(), "{err}");
        assert_eq!(s.lines("calls"), 1, "{err}");
        assert!(err.contains(reason), "expected `{reason}` in: {err}");
        assert!(err.contains("--resume"), "{err}");
    }
}

/// `codex exec` repeats the prompt on stderr before its error: the Concept's own words
/// ("overloaded") must not be taken for the reason.
#[test]
fn the_concepts_words_are_not_taken_for_an_error() {
    let s = Survey::new("respondent = \"codex\"\ncustomers_per_concept = 2\nconcurrency = 1");
    let text = std::fs::read_to_string(s.path("run.toml")).unwrap();
    std::fs::write(
        s.path("run.toml"),
        text.replace("with real mint leaves", "for overloaded parents"),
    )
    .unwrap();
    s.stand_in(
        "codex",
        "echo call >> \"$dir/calls\"\necho user >&2\ncat >&2\necho 'ERROR: A new kind of error' >&2\nexit 1",
    );
    let output = s.run(&[]);
    let err = stderr(&output);
    assert!(!output.status.success(), "{err}");
    assert_eq!(s.lines("calls"), 1, "{err}");
    assert!(err.contains("ERROR: A new kind of error"), "{err}");
    assert!(!err.contains("overloaded parents"), "{err}");
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "waited too long: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What the terminal sends to the program in front.
fn press_ctrl_c(program: &Child) {
    let pid = program.id().to_string();
    let sent = Command::new("kill").args(["-INT", &pid]).status().unwrap();
    assert!(sent.success());
}

/// Whether a process still runs: one that has ended can stay in the list for a moment (state Z).
fn runs(pid: &str) -> bool {
    let list = Command::new("ps")
        .args(["-o", "stat=", "-p", pid])
        .output()
        .unwrap();
    let state = String::from_utf8_lossy(&list.stdout).trim().to_string();
    !state.is_empty() && !state.starts_with('Z')
}

/// Each call has its own process group, so the terminal's Ctrl-C reaches this program only.
#[test]
fn ctrl_c_stops_the_running_calls_cleans_up_and_says_how_to_go_on() {
    let s = Survey::new("customers_per_concept = 3\nconcurrency = 3");
    // The Mint customers answer. The Charcoal calls start a program of their own and carry on
    // when they are asked to stop (for a minute at most, in case this test fails).
    s.stand_in(
        "claude",
        "case \"$(cat)\" in *mint*) echo 'I would buy it, 4.'; exit 0;; esac\n\
         trap 'echo asked >> \"$dir/asked-to-stop\"' TERM\n\
         sleep 60 &\n\
         echo \"$$ $!\" >> \"$dir/pids\"\n\
         n=0; while [ $n -lt 60 ]; do sleep 1; n=$((n + 1)); done",
    );
    let tmp = s.path("tmp");
    std::fs::create_dir(&tmp).unwrap();
    let survey = s
        .command(&[])
        .env("TMPDIR", &tmp)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_until("three calls run", || s.lines("pids") == 3);
    press_ctrl_c(&survey);
    // Again, as people do: it must not end the program before the calls are stopped.
    std::thread::sleep(Duration::from_millis(300));
    press_ctrl_c(&survey);

    let output = survey.wait_with_output().unwrap();
    let err = stderr(&output);
    // Ended by Ctrl-C (signal 2), so a shell loop over several run files stops too.
    assert_eq!(output.status.signal(), Some(2), "{err}");
    let last = err.lines().last().unwrap_or_default();
    assert!(
        last.contains("3 of 6 Synthetic customers answered"),
        "{err}"
    );
    assert!(last.contains("Ctrl-C"), "{err}");
    assert!(last.contains("--resume"), "{err}");
    let pids = std::fs::read_to_string(s.path("pids")).unwrap();
    for pid in pids.split_whitespace() {
        wait_until("a call is stopped", || !runs(pid));
    }
    assert_eq!(s.lines("asked-to-stop"), 3, "asked before they are forced");
    assert_eq!(std::fs::read_dir(&tmp).unwrap().count(), 0, "folders left");

    s.stand_in("claude", &format!("{COUNT}echo 'No thanks, 1.'"));
    let output = s.run(&["--resume"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(s.lines("calls"), 3, "only the missing customers");
    assert_eq!(s.lines("out/answers.jsonl"), 6);
}

/// Here the Scorer is asked for the Anchor sets and never answers.
#[test]
fn ctrl_c_ends_the_program_at_once_when_no_customer_is_being_asked() {
    let s = Survey::new("customers_per_concept = 2");
    let run_file = std::fs::read_to_string(s.path("run.toml")).unwrap();
    std::fs::write(
        s.path("run.toml"),
        run_file.replace("\"fake\"", "\"openai\""),
    )
    .unwrap();
    s.stand_in("claude", COUNT);
    let scorer = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut survey = s
        .command(&[])
        .env("OPENAI_API_KEY", "sk-test")
        .env(
            "SYNTHETIC_CUSTOMERS_SCORER_URL",
            format!("http://{}/v1/embeddings", scorer.local_addr().unwrap()),
        )
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _request = scorer.accept().unwrap();
    press_ctrl_c(&survey);
    let mut ended = None;
    let deadline = Instant::now() + Duration::from_secs(10);
    while ended.is_none() && Instant::now() < deadline {
        ended = survey.try_wait().unwrap();
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = survey.kill();
    let _ = survey.wait();
    assert_eq!(ended.and_then(|status| status.signal()), Some(2));
    assert_eq!(s.lines("calls"), 0);
}

/// Every run writes the whole data file from its own copy, so of two runs side by side the last
/// one to write would throw the other one's answers away.
#[test]
fn a_second_run_in_the_same_folder_is_refused_and_no_answer_is_lost() {
    let s = Survey::new("customers_per_concept = 2\nconcurrency = 1");
    s.stand_in("claude", ANSWER_ONCE_THEN_WAIT);
    let first = s.start(&[], "go");
    wait_until("the first run has one answer", || s.lines("calls") == 2);
    let second = s.start(&["--resume"], "never");
    wait_until("the second run is refused, or asks a customer", || {
        !runs(&second.id().to_string()) || s.lines("calls") == 3
    });
    let scored_again = s.report(&["--rescore"]);
    // This one only reads the answers.
    let reported = s.report(&[]);
    std::fs::write(s.path("go"), "").unwrap();
    let first = first.wait_with_output().unwrap();
    // If it still runs, it now writes the answers that it knows, and ends.
    press_ctrl_c(&second);
    let second = second.wait_with_output().unwrap();

    assert!(first.status.success(), "{}", stderr(&first));
    assert_eq!(s.lines("out/answers.jsonl"), 4, "the first run's answers");
    for refused in [&second, &scored_again] {
        let err = stderr(refused);
        assert!(!refused.status.success(), "{err}");
        assert!(err.contains("another survey is still writing to"), "{err}");
    }
    assert!(stderr(&second).contains("--resume"), "{}", stderr(&second));
    assert_eq!(s.lines("calls"), 4, "the second run asked nobody");
    assert!(reported.status.success(), "{}", stderr(&reported));
}

/// A call of the killed survey still runs here, as a real one would.
#[test]
fn a_survey_that_was_killed_does_not_block_the_next_one() {
    let s = Survey::new("customers_per_concept = 2\nconcurrency = 1");
    s.stand_in("claude", ANSWER_ONCE_THEN_WAIT);
    let mut killed = s.start(&[], "never");
    wait_until("the second call runs", || s.lines("calls") == 2);
    killed.kill().unwrap();
    killed.wait().unwrap();
    std::fs::write(s.path("go"), "").unwrap();
    let next = s.start(&["--resume"], "go").wait_with_output().unwrap();
    assert!(next.status.success(), "{}", stderr(&next));
    assert_eq!(s.lines("out/answers.jsonl"), 4);
}

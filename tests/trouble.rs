//! A survey that meets trouble, through the binary: a dropped connection, a usage limit, a
//! login problem. A stand-in `claude` or `codex` on the PATH plays the customers (the real ones
//! are never called in tests); its errors are the ones their documentation or source gives.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};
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

    fn run(&self, extra: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_synthetic-customers"))
            .arg("run")
            .arg(self.path("run.toml"))
            .arg("--out")
            .arg(self.path("out"))
            .args(extra)
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.path("bin").display()),
            )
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

#[test]
fn a_dropped_connection_is_tried_again_and_the_survey_goes_on() {
    let s = Survey::new("customers_per_concept = 2\nconcurrency = 1");
    s.stand_in(
        "claude",
        &format!(
            "{COUNT}if [ \"$(wc -l < \"$dir/calls\")\" -eq 2 ]; then\n\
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

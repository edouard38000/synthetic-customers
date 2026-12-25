//! What happens before anyone is asked: finding `claude` or `codex`, and saying
//! so when an API key would pay for the calls. A stand-in program plays the
//! customers (the real ones are never called in tests).

use std::path::PathBuf;
use std::process::{Command, Output};
use tempfile::TempDir;

/// Two Concepts and three customers: six calls, one at a time.
const RUN_FILE: &str = r#"
scorer = "fake"
customers_per_concept = 3
concurrency = 1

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

/// What the tests put in the variable that holds an API key.
const KEY: &str = "zebra-giraffe-okapi";

struct Survey {
    dir: TempDir,
}

impl Survey {
    /// `program` is the stand-in's name and the run file's `respondent`. It
    /// logs the arguments of each call.
    fn new(program: &str) -> Self {
        let survey = Self {
            dir: TempDir::new().unwrap(),
        };
        let run_file = format!("respondent = \"{program}\"\n{RUN_FILE}");
        std::fs::write(survey.path("run.toml"), run_file).unwrap();
        std::fs::create_dir(survey.path("bin")).unwrap();
        let path = survey.path("bin").join(program);
        let calls = survey.path("calls");
        let calls = calls.display();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let script = format!(
                "#!/bin/sh\n\
                 [ \"$1\" = --version ] && exit 0\n\
                 while read -r line; do :; done\n\
                 echo \"$*\" >> '{calls}'\n\
                 [ \"$1\" = exec ] && echo 'I might buy it, 3.' > \"$8\"\n\
                 echo 'I might buy it, 3.'\n"
            );
            std::fs::write(&path, script).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        #[cfg(windows)]
        {
            // npm installs a script for Unix shells under the bare name, and
            // the one that Windows can start next to it.
            std::fs::write(&path, "#!/bin/sh\nexit 1\n").unwrap();
            let script = format!(
                "@echo off\r\n\
                 if \"%~1\"==\"--version\" exit /b 0\r\n\
                 >>\"{calls}\" echo %*\r\n\
                 if \"%~1\"==\"exec\" >\"%~8\" echo I might buy it, 3.\r\n\
                 echo I might buy it, 3.\r\n"
            );
            std::fs::write(path.with_extension("cmd"), script).unwrap();
        }
        survey
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Run the program in the survey's folder. The stand-in's folder is the
    /// only one on the PATH, so that no real `claude` or `codex` can be found.
    fn run(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_synthetic-customers"))
            .args(args)
            .current_dir(self.dir.path())
            .env("PATH", "bin")
            .env_remove("ANTHROPIC_API_KEY")
            .env_remove("CODEX_API_KEY")
            .envs(env.iter().copied())
            .output()
            .unwrap()
    }

    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.path("calls"))
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect()
    }
}

/// Everything the program printed.
fn printed(output: &Output) -> String {
    let out = String::from_utf8_lossy(&output.stdout);
    let err = String::from_utf8_lossy(&output.stderr);
    format!("{out}{err}")
}

/// The PATH can hold folders relative to the current one, as `node_modules/.bin`
/// often is, while each call starts in a folder of its own. On Windows this also
/// shows that `claude.cmd` is found, and that it gets the empty arguments.
#[test]
fn the_program_that_was_checked_is_the_one_that_answers() {
    let survey = Survey::new("claude");
    let output = survey.run(&["run", "run.toml", "--out", "out"], &[]);
    assert!(output.status.success(), "{}", printed(&output));
    let calls = survey.calls();
    assert_eq!(calls.len(), 6, "{calls:?}");
    let empty = if cfg!(windows) { "\"\"" } else { "" };
    let ending = format!("--setting-sources {empty} --tools {empty}");
    for call in calls {
        assert!(call.ends_with(&ending), "{call}");
    }
}

/// The lines that say an API key pays. No part of the key may be printed.
fn key_warnings(output: &Output) -> Vec<String> {
    let said = printed(output);
    assert!(!KEY.split('-').any(|part| said.contains(part)), "{said}");
    said.lines()
        .filter(|l| l.starts_with("warning:") && l.contains("API key"))
        .map(String::from)
        .collect()
}

#[test]
fn a_survey_says_how_many_calls_an_api_key_pays_for_and_goes_on() {
    for (program, variable) in [("claude", "ANTHROPIC_API_KEY"), ("codex", "CODEX_API_KEY")] {
        let survey = Survey::new(program);
        let output = survey.run(&["run", "run.toml", "--out", "out"], &[(variable, KEY)]);
        assert!(output.status.success(), "{}", printed(&output));
        assert_eq!(survey.calls().len(), 6);
        let warnings = key_warnings(&output);
        assert_eq!(warnings.len(), 1, "{}", printed(&output));
        assert!(warnings[0].contains(variable), "{}", warnings[0]);
        assert!(warnings[0].contains("6 calls"), "{}", warnings[0]);

        // A resume pays for the missing customers only.
        let data = survey.path("out").join("answers.jsonl");
        let answers = std::fs::read_to_string(&data).unwrap();
        let four: Vec<&str> = answers.lines().take(4).collect();
        std::fs::write(&data, four.join("\n") + "\n").unwrap();
        let output = survey.run(
            &["run", "run.toml", "--out", "out", "--resume"],
            &[(variable, KEY)],
        );
        assert!(output.status.success(), "{}", printed(&output));
        let warnings = key_warnings(&output);
        assert_eq!(warnings.len(), 1, "{}", printed(&output));
        assert!(warnings[0].contains("2 calls"), "{}", warnings[0]);
    }
}

#[test]
fn setup_says_when_an_api_key_would_pay() {
    let survey = Survey::new("claude");
    // The model cannot be saved in a file, so nothing is downloaded here:
    // `setup` stops after its first lines.
    let model = ("SYNTHETIC_CUSTOMERS_CACHE_DIR", "run.toml");
    let output = survey.run(&["setup"], &[model, ("ANTHROPIC_API_KEY", KEY)]);
    let said = printed(&output);
    assert!(said.contains("can run with: claude"), "{said}");
    let warnings = key_warnings(&output);
    assert_eq!(warnings.len(), 1, "{said}");
    assert!(warnings[0].contains("ANTHROPIC_API_KEY"), "{said}");

    let output = survey.run(&["setup"], &[model]);
    assert!(key_warnings(&output).is_empty(), "{}", printed(&output));
}

/// No key, an empty one (Claude Code then uses the subscription) or the key of
/// a program that plays nobody here.
#[test]
fn there_is_no_warning_when_no_api_key_pays() {
    let survey = Survey::new("claude");
    for (out, key) in [
        ("none", vec![]),
        ("empty", vec![("ANTHROPIC_API_KEY", "")]),
        ("other", vec![("CODEX_API_KEY", KEY)]),
    ] {
        let output = survey.run(&["run", "run.toml", "--out", out], &key);
        assert!(output.status.success(), "{}", printed(&output));
        assert!(key_warnings(&output).is_empty(), "{}", printed(&output));
    }
}

//! `install.sh`, the one command a newcomer pastes. It runs here as they run it, piped into `sh`,
//! in a throwaway home folder. A stand-in `curl` hands over a made-up release from a local folder
//! laid out like GitHub's, and the PATH holds only everyday commands: no git, no sudo, no network.
//! `install.ps1` runs the same way where PowerShell is installed, as on GitHub's machines.
#![cfg(unix)]

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

const TARGET: &str = "x86_64-unknown-linux-gnu";
/// Where Claude Code reads the skill, in the home folder.
const SKILL: &str = ".claude/skills/synthetic-customers";

/// Copies the file an address names out of the made-up GitHub. Ends with 22 when it isn't there,
/// as `curl -f` does.
const CURL: &str = r#"#!/bin/sh
while [ $# -gt 1 ]; do
    if [ "$1" = "-o" ]; then out=$2; fi
    shift
done
cp "$GITHUB/${1#https://github.com/}" "$out" 2>/dev/null || exit 22
"#;

const UNAME: &str = r#"#!/bin/sh
if [ "$1" = "-m" ]; then echo x86_64; else echo Linux; fi
"#;

/// The everyday commands the script may use. git is not one of them.
const EVERYDAY: [&str; 16] = [
    "awk",
    "cat",
    "chmod",
    "cp",
    "cut",
    "date",
    "diff",
    "grep",
    "gzip",
    "mkdir",
    "mktemp",
    "mv",
    "rm",
    "sha256sum",
    "shasum",
    "tar",
];

struct Computer {
    dir: TempDir,
}

impl Computer {
    /// A computer with an empty home folder, and release 9.8.7 published on the made-up GitHub.
    fn new() -> Self {
        let computer = Computer {
            dir: tempfile::tempdir().unwrap(),
        };
        for folder in ["home", "bin", "tmp"] {
            fs::create_dir(computer.path(folder)).unwrap();
        }
        for name in EVERYDAY {
            // sha256sum is missing on some Macs and shasum on some Linux systems.
            if let Some(file) = find_command(name) {
                symlink(file, computer.path("bin").join(name)).unwrap();
            }
        }
        computer.add_command("curl", CURL);
        computer.add_command("uname", UNAME);
        computer.publish("9.8.7", &says_version("9.8.7"));
        computer
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.dir.path().join(relative)
    }

    fn home(&self, relative: &str) -> PathBuf {
        self.path("home").join(relative)
    }

    fn read(&self, relative_to_home: &str) -> String {
        let file = self.home(relative_to_home);
        fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
    }

    /// Puts a command on this computer's PATH.
    fn add_command(&self, name: &str, script: &str) {
        write_command(&self.path("bin").join(name), script);
    }

    fn publish(&self, version: &str, tool: &str) {
        self.publish_for(TARGET, "synthetic-customers", "tar.gz", version, tool);
    }

    fn publish_for_windows(&self, version: &str, tool: &str) {
        let target = "x86_64-pc-windows-msvc";
        self.publish_for(target, "synthetic-customers.exe", "zip", version, tool);
    }

    /// Publishes a release as this repository does: the archive with the tool, its checksums, and
    /// the source of the tag, which GitHub offers for every release.
    fn publish_for(&self, target: &str, file: &str, ending: &str, version: &str, tool: &str) {
        let repo = self.path("github/edouard38000/synthetic-customers");
        let work = tempfile::tempdir().unwrap();

        let name = format!("synthetic-customers-{target}");
        write_command(&work.path().join(&name).join(file), tool);
        let release = repo.join("releases/latest/download");
        fs::create_dir_all(&release).unwrap();
        let archive = format!("{name}.{ending}");
        pack(work.path(), &name, &release.join(&archive));
        let sum = Command::new("sh")
            .args(["-c", "sha256sum \"$1\" 2>/dev/null || shasum -a 256 \"$1\""])
            .args(["sh", &archive])
            .current_dir(&release)
            .output()
            .unwrap();
        fs::write(release.join("SHA256SUMS.txt"), sum.stdout).unwrap();

        for (folder, archive, note) in [
            (version, format!("refs/tags/v{version}"), "in this release"),
            ("main", "refs/heads/main".to_string(), "not released yet"),
        ] {
            let source = format!("synthetic-customers-{folder}");
            let skill = work
                .path()
                .join(&source)
                .join("skills/synthetic-customers/reference");
            fs::create_dir_all(&skill).unwrap();
            fs::write(skill.join("run-file.md"), format!("run file, {note}\n")).unwrap();
            fs::write(
                skill.with_file_name("SKILL.md"),
                format!("skill {version}, {note}\n"),
            )
            .unwrap();
            let archive = repo.join("archive").join(format!("{archive}.{ending}"));
            fs::create_dir_all(archive.parent().unwrap()).unwrap();
            pack(work.path(), &source, &archive);
        }
    }

    /// Pastes the install command from the README into a bash terminal.
    fn install(&self) -> Output {
        self.install_with("SHELL", "/bin/bash")
    }

    /// The same, in a terminal where a setting (an environment variable) has this value.
    fn install_with(&self, setting: &str, value: impl AsRef<OsStr>) -> Output {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("install.sh");
        let run = Command::new("/bin/sh")
            .stdin(fs::File::open(script).unwrap())
            .env_clear()
            .env("HOME", self.path("home"))
            .env("PATH", self.path("bin"))
            .env(setting, value)
            .env("TMPDIR", self.path("tmp"))
            .env("GITHUB", self.path("github"))
            .output()
            .unwrap();
        assert_eq!(
            fs::read_dir(self.path("tmp")).unwrap().count(),
            0,
            "temporary files left behind: {run:?}"
        );
        run
    }

    /// Pastes the Windows install command. Only the download is a stand-in; the files land in
    /// this home folder, because Windows keeps them there too.
    fn install_in_powershell(&self, pwsh: &Path) -> Output {
        let paste = r"
            function Invoke-WebRequest($Uri, $OutFile, [switch]$UseBasicParsing) {
                $file = $Uri -replace '^https://github\.com', $env:GITHUB
                Copy-Item -LiteralPath $file -Destination $OutFile
            }
            Get-Content -Raw -LiteralPath $env:SCRIPT | Invoke-Expression
        ";
        Command::new(pwsh)
            .args(["-NoProfile", "-NonInteractive", "-Command", paste])
            .env_clear()
            .env("HOME", self.path("powershell"))
            .env("PATH", self.path("bin"))
            .env("TMPDIR", self.path("tmp"))
            .env("USERPROFILE", self.path("home"))
            .env("LOCALAPPDATA", self.home("AppData/Local"))
            .env("PROCESSOR_ARCHITECTURE", "AMD64")
            .env("POWERSHELL_TELEMETRY_OPTOUT", "1")
            .env("GITHUB", self.path("github"))
            .env(
                "SCRIPT",
                Path::new(env!("CARGO_MANIFEST_DIR")).join("install.ps1"),
            )
            .output()
            .unwrap()
    }

    /// Installs, and gives what the script said.
    fn install_ok(&self) -> String {
        let run = self.install();
        assert!(run.status.success(), "{run:?}");
        String::from_utf8(run.stdout).unwrap()
    }

    /// Every file in the home folder, as a path from it.
    fn files_at_home(&self) -> Vec<String> {
        let mut files = Vec::new();
        let mut folders = vec![self.path("home")];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let relative = path.strip_prefix(self.path("home")).unwrap();
                    files.push(relative.to_str().unwrap().to_string());
                }
            }
        }
        files.sort();
        files
    }

    fn installed_tool_says(&self) -> String {
        let run = Command::new(self.home(".local/bin/synthetic-customers"))
            .arg("--version")
            .output()
            .unwrap();
        String::from_utf8(run.stdout).unwrap()
    }
}

/// A tool that starts and gives its version, as `synthetic-customers --version` does.
fn says_version(version: &str) -> String {
    format!("#!/bin/sh\necho \"synthetic-customers {version}\"\n")
}

fn find_command(name: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .map(|folder| folder.join(name))
        .find(|file| file.is_file())
}

fn write_command(file: &Path, script: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, script).unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}

fn pack(folder: &Path, name: &str, archive: &Path) {
    let (program, options) = if archive.extension() == Some("zip".as_ref()) {
        ("zip", "-qr")
    } else {
        ("tar", "-czf")
    };
    let done = Command::new(program)
        .arg(options)
        .args([archive.as_os_str(), name.as_ref()])
        .current_dir(folder)
        .status()
        .unwrap();
    assert!(done.success());
}

#[test]
fn one_pasted_command_installs_the_tool_and_the_skill_of_the_same_release() {
    let computer = Computer::new();

    computer.install_ok();

    assert_eq!(
        computer.installed_tool_says(),
        "synthetic-customers 9.8.7\n"
    );
    assert_eq!(
        computer.read(&format!("{SKILL}/SKILL.md")),
        "skill 9.8.7, in this release\n"
    );
    assert_eq!(
        computer.read(&format!("{SKILL}/reference/run-file.md")),
        "run file, in this release\n"
    );
}

#[test]
fn pasting_it_again_updates_both_and_leaves_nothing_extra() {
    let computer = Computer::new();
    computer.install_ok();
    let after_first = computer.files_at_home();

    let said = computer.install_ok();

    assert_eq!(computer.files_at_home(), after_first);
    assert!(said.contains("up to date"), "{said}");

    computer.publish("9.9.0", &says_version("9.9.0"));
    computer.install_ok();
    assert_eq!(
        computer.installed_tool_says(),
        "synthetic-customers 9.9.0\n"
    );
    assert_eq!(
        computer.read(&format!("{SKILL}/SKILL.md")),
        "skill 9.9.0, in this release\n"
    );
}

#[test]
fn a_skill_the_person_changed_is_kept_and_the_script_says_where() {
    let computer = Computer::new();
    computer.install_ok();
    fs::write(
        computer.home(SKILL).join("SKILL.md"),
        "my own instructions\n",
    )
    .unwrap();
    fs::write(computer.home(SKILL).join("my-notes.md"), "my notes\n").unwrap();

    let said = computer.install_ok();

    assert_eq!(
        computer.read(&format!("{SKILL}/SKILL.md")),
        "skill 9.8.7, in this release\n"
    );
    assert!(!computer.home(SKILL).join("my-notes.md").exists());
    let kept: Vec<String> = computer
        .files_at_home()
        .into_iter()
        .filter(|file| file.ends_with("my-notes.md"))
        .collect();
    let [notes] = kept.as_slice() else {
        panic!("one copy should be kept: {kept:?}\n{said}");
    };
    let copy = notes.trim_end_matches("/my-notes.md");
    assert_eq!(
        computer.read(&format!("{copy}/SKILL.md")),
        "my own instructions\n"
    );
    assert!(
        said.contains(computer.home(copy).to_str().unwrap()),
        "{said}"
    );
    // Claude Code loads every skill it finds in this folder, so an old copy must not sit there.
    assert!(!copy.starts_with(".claude/skills/"), "{copy}");
}

#[test]
fn a_skill_folder_that_is_a_link_is_left_alone() {
    let computer = Computer::new();
    let own = computer.path("my-skill");
    fs::create_dir(&own).unwrap();
    fs::write(own.join("SKILL.md"), "my own instructions\n").unwrap();
    fs::create_dir_all(computer.home(".claude/skills")).unwrap();
    symlink(&own, computer.home(SKILL)).unwrap();

    let said = computer.install_ok();

    assert_eq!(fs::read_link(computer.home(SKILL)).unwrap(), own);
    assert_eq!(
        fs::read_to_string(own.join("SKILL.md")).unwrap(),
        "my own instructions\n"
    );
    assert_eq!(fs::read_dir(&own).unwrap().count(), 1);
    assert!(said.contains("link"), "{said}");
    assert_eq!(
        computer.installed_tool_says(),
        "synthetic-customers 9.8.7\n"
    );
}

#[test]
fn a_tool_that_cannot_start_is_explained_and_replaces_nothing() {
    let old_glibc = "#!/bin/sh\necho \"$0: /lib/x86_64-linux-gnu/libc.so.6: version \\`GLIBC_2.34' \
                     not found (required by $0)\" >&2\nexit 1\n";
    // What the shell answers when the system has no glibc at all, as on Alpine.
    let no_glibc = "#!/bin/sh\nexit 127\n";
    let old_processor = "#!/bin/sh\necho 'Illegal instruction' >&2\nexit 132\n";

    for (broken, about_glibc) in [(old_glibc, true), (no_glibc, true), (old_processor, false)] {
        let computer = Computer::new();
        computer.install_ok();
        let before = computer.files_at_home();
        computer.publish("9.9.0", broken);

        let run = computer.install();

        assert!(!run.status.success(), "{run:?}");
        let error = String::from_utf8(run.stderr).unwrap();
        assert!(error.contains("does not start"), "{error}");
        assert!(error.contains("nothing was installed"), "{error}");
        assert_eq!(error.contains("glibc 2.35"), about_glibc, "{error}");
        assert!(
            error.contains(
                "cargo install --locked --git https://github.com/edouard38000/synthetic-customers"
            ),
            "{error}"
        );
        assert_eq!(computer.files_at_home(), before);
        assert_eq!(
            computer.installed_tool_says(),
            "synthetic-customers 9.8.7\n"
        );
    }
}

#[test]
fn a_download_that_is_missing_or_damaged_installs_nothing() {
    let release = "releases/latest/download";
    let tool = format!("{release}/synthetic-customers-{TARGET}.tar.gz");
    let skill = "archive/refs/tags/v9.8.7.tar.gz";

    for (file, damaged) in [
        (tool.as_str(), false),
        (tool.as_str(), true),
        (skill, false),
    ] {
        let computer = Computer::new();
        let file = computer
            .path("github/edouard38000/synthetic-customers")
            .join(file);
        if damaged {
            fs::write(&file, "not the archive the checksum is for").unwrap();
        } else {
            fs::remove_file(&file).unwrap();
        }

        let run = computer.install();

        assert!(!run.status.success(), "{run:?}");
        let error = String::from_utf8(run.stderr).unwrap();
        assert!(
            error.to_lowercase().contains("nothing was installed"),
            "{error}"
        );
        assert_eq!(computer.files_at_home(), Vec::<String>::new());
    }
}

#[test]
fn a_release_without_the_skill_leaves_the_one_you_have() {
    let computer = Computer::new();
    computer.install_ok();
    let before = computer.files_at_home();
    let work = tempfile::tempdir().unwrap();
    fs::create_dir(work.path().join("synthetic-customers-9.8.7")).unwrap();
    pack(
        work.path(),
        "synthetic-customers-9.8.7",
        &computer.path("github/edouard38000/synthetic-customers/archive/refs/tags/v9.8.7.tar.gz"),
    );

    let run = computer.install();

    assert!(!run.status.success(), "{run:?}");
    let error = String::from_utf8(run.stderr).unwrap();
    assert!(error.contains("skill"), "{error}");
    assert!(error.contains("nothing was installed"), "{error}");
    assert_eq!(computer.files_at_home(), before);
}

#[test]
fn a_folder_it_cannot_write_to_is_named_in_plain_words() {
    // A file where a folder should be stops everyone, also the root user of a container.
    for (blocked, folder) in [(".local", ".local/bin"), (".claude", ".claude/skills")] {
        let computer = Computer::new();
        fs::write(computer.home(blocked), "").unwrap();

        let run = computer.install();

        assert!(!run.status.success(), "{run:?}");
        let error = String::from_utf8(run.stderr).unwrap();
        let folder = computer.home(folder);
        assert!(
            error.contains(&format!("could not write to {}", folder.display())),
            "{error}"
        );
    }
}

#[test]
fn a_folder_that_is_not_on_the_path_comes_with_the_line_that_fixes_it() {
    for (shell, startup_file) in [("/bin/bash", ".bashrc"), ("/usr/bin/zsh", ".zshrc")] {
        let computer = Computer::new();
        let run = computer.install_with("SHELL", shell);
        let said = String::from_utf8(run.stdout).unwrap();
        assert!(said.contains("not on your PATH"), "{said}");

        // Paste the line it shows, then open a new terminal window and use the command.
        let line = said
            .lines()
            .find(|line| line.starts_with("  echo "))
            .unwrap_or_else(|| panic!("{said}"));
        let new_window =
            format!("{line}\n. \"$HOME/{startup_file}\"\nsynthetic-customers --version");
        let run = Command::new("/bin/sh")
            .args(["-c", &new_window])
            .env_clear()
            .env("HOME", computer.path("home"))
            .env("PATH", computer.path("bin"))
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8(run.stdout).unwrap(),
            "synthetic-customers 9.8.7\n"
        );
    }
}

#[test]
fn it_says_what_to_do_next_and_when_the_claude_command_is_missing() {
    let computer = Computer::new();
    let get_claude = "curl -fsSL https://claude.ai/install.sh | bash";

    let said = computer.install_ok();
    assert!(said.contains(get_claude), "{said}");
    assert!(said.contains("desktop app"), "{said}");
    assert!(said.contains("restart"), "{said}");

    computer.add_command("claude", "#!/bin/sh\n");
    let said = computer.install_ok();
    assert!(!said.contains(get_claude), "{said}");
    assert!(said.contains("restart"), "{said}");
}

#[test]
fn codex_gets_the_skill_only_when_it_is_on_this_computer() {
    let computer = Computer::new();
    computer.install_ok();
    assert!(!computer.home(".agents").exists());

    computer.add_command("codex", "#!/bin/sh\n");
    computer.install_ok();
    assert_eq!(
        computer.read(".agents/skills/synthetic-customers/SKILL.md"),
        "skill 9.8.7, in this release\n"
    );
}

#[test]
fn a_skill_copied_by_hand_to_the_older_codex_folder_is_updated_there() {
    let computer = Computer::new();
    let by_hand = ".codex/skills/synthetic-customers";
    fs::create_dir_all(computer.home(by_hand)).unwrap();
    fs::write(computer.home(by_hand).join("SKILL.md"), "older skill\n").unwrap();
    computer.add_command("codex", "#!/bin/sh\n");

    computer.install_ok();

    assert_eq!(
        computer.read(&format!("{by_hand}/SKILL.md")),
        "skill 9.8.7, in this release\n"
    );
    // Codex reads both folders, and would show the skill twice.
    assert!(!computer.home(".agents").exists());
}

#[test]
fn the_skill_goes_where_claude_code_was_told_to_keep_its_files() {
    let computer = Computer::new();

    let run = computer.install_with("CLAUDE_CONFIG_DIR", computer.home("work-claude"));

    assert!(run.status.success(), "{run:?}");
    assert_eq!(
        computer.read("work-claude/skills/synthetic-customers/SKILL.md"),
        "skill 9.8.7, in this release\n"
    );
    assert!(!computer.home(".claude").exists());
}

#[test]
fn the_windows_script_does_the_same_in_powershell() {
    let Some(pwsh) = find_command("pwsh") else {
        let on_github = env::var_os("GITHUB_ACTIONS").is_some();
        assert!(
            !on_github,
            "PowerShell is missing, so install.ps1 is not checked"
        );
        return;
    };
    let computer = Computer::new();
    computer.publish_for_windows("9.8.7", &says_version("9.8.7"));
    let tool = "AppData/Local/Programs/synthetic-customers/bin/synthetic-customers.exe";
    let install_ok = || {
        let run = computer.install_in_powershell(&pwsh);
        assert!(run.status.success(), "{run:?}");
        String::from_utf8(run.stdout).unwrap()
    };

    let said = install_ok();
    assert_eq!(computer.read(tool), says_version("9.8.7"));
    assert_eq!(
        computer.read(&format!("{SKILL}/SKILL.md")),
        "skill 9.8.7, in this release\n"
    );
    assert!(
        said.contains("Installed synthetic-customers 9.8.7"),
        "{said}"
    );
    assert!(said.contains("not on your PATH"), "{said}");
    assert!(
        said.contains("irm https://claude.ai/install.ps1 | iex"),
        "{said}"
    );

    let files = computer.files_at_home();
    let said = install_ok();
    assert!(said.contains("up to date"), "{said}");
    assert_eq!(computer.files_at_home(), files);

    fs::write(
        computer.home(SKILL).join("SKILL.md"),
        "my own instructions\n",
    )
    .unwrap();
    let said = install_ok();
    assert_eq!(
        computer.read(&format!("{SKILL}/SKILL.md")),
        "skill 9.8.7, in this release\n"
    );
    let (_, kept) = said.split_once("Your copy is kept in ").expect(&said);
    let kept = Path::new(kept.lines().next().unwrap());
    assert_eq!(
        fs::read_to_string(kept.join("SKILL.md")).unwrap(),
        "my own instructions\n"
    );

    let files = computer.files_at_home();
    computer.publish_for_windows("9.9.0", "#!/bin/sh\nexit 1\n");
    let run = computer.install_in_powershell(&pwsh);
    assert!(!run.status.success(), "{run:?}");
    let error = String::from_utf8(run.stderr).unwrap();
    assert!(error.contains("does not start"), "{error}");
    assert_eq!(computer.files_at_home(), files);
    assert_eq!(computer.read(tool), says_version("9.8.7"));
}

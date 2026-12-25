//! `install.sh`, the one command a newcomer pastes. It runs here as they run it, piped into `sh`,
//! in a throwaway home folder. A stand-in `curl` hands over a made-up release from a local folder
//! laid out like GitHub's, and the PATH holds only everyday commands: no git, no sudo, no network.
#![cfg(unix)]

use std::env;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

const TARGET: &str = "x86_64-unknown-linux-gnu";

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
const EVERYDAY: [&str; 19] = [
    "awk",
    "cat",
    "chmod",
    "cp",
    "cut",
    "date",
    "diff",
    "dirname",
    "grep",
    "gzip",
    "ls",
    "mkdir",
    "mktemp",
    "mv",
    "rm",
    "sh",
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
            let found = env::split_paths(&env::var_os("PATH").unwrap())
                .map(|folder| folder.join(name))
                .find(|file| file.is_file());
            // sha256sum is missing on some Macs and shasum on some Linux systems.
            if let Some(file) = found {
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
        fs::read_to_string(self.home(relative_to_home)).unwrap()
    }

    /// Puts a command on this computer's PATH.
    fn add_command(&self, name: &str, script: &str) {
        write_command(&self.path("bin").join(name), script);
    }

    /// Publishes a release as this repository does: the archive with the tool, its checksums, and
    /// the source of the tag, which GitHub offers for every release.
    fn publish(&self, version: &str, tool: &str) {
        let repo = self.path("github/edouard38000/synthetic-customers");
        let work = tempfile::tempdir().unwrap();

        let name = format!("synthetic-customers-{TARGET}");
        write_command(&work.path().join(&name).join("synthetic-customers"), tool);
        let release = repo.join("releases/latest/download");
        fs::create_dir_all(&release).unwrap();
        let archive = format!("{name}.tar.gz");
        pack(work.path(), &name, &release.join(&archive));
        let sum = Command::new("sh")
            .args(["-c", "sha256sum \"$1\" 2>/dev/null || shasum -a 256 \"$1\""])
            .args(["sh", &archive])
            .current_dir(&release)
            .output()
            .unwrap();
        fs::write(release.join("SHA256SUMS.txt"), sum.stdout).unwrap();

        for (folder, archive, note) in [
            (
                version,
                format!("refs/tags/v{version}.tar.gz"),
                "in this release",
            ),
            (
                "main",
                "refs/heads/main.tar.gz".to_string(),
                "not released yet",
            ),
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
            let archive = repo.join("archive").join(archive);
            fs::create_dir_all(archive.parent().unwrap()).unwrap();
            pack(work.path(), &source, &archive);
        }
    }

    /// Pastes the install command from the README.
    fn install(&self) -> Output {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("install.sh");
        Command::new("/bin/sh")
            .stdin(fs::File::open(script).unwrap())
            .env_clear()
            .env("HOME", self.path("home"))
            .env("PATH", self.path("bin"))
            .env("SHELL", "/bin/bash")
            .env("TMPDIR", self.path("tmp"))
            .env("GITHUB", self.path("github"))
            .output()
            .unwrap()
    }

    /// Installs, and gives what the script said.
    fn install_ok(&self) -> String {
        let run = self.install();
        assert!(run.status.success(), "{run:?}");
        String::from_utf8(run.stdout).unwrap()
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

fn write_command(file: &Path, script: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, script).unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}

fn pack(folder: &Path, name: &str, archive: &Path) {
    let done = Command::new("tar")
        .arg("-czf")
        .arg(archive)
        .arg("-C")
        .args([folder.as_os_str(), name.as_ref()])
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
    let skill = ".claude/skills/synthetic-customers";
    assert_eq!(
        computer.read(&format!("{skill}/SKILL.md")),
        "skill 9.8.7, in this release\n"
    );
    assert_eq!(
        computer.read(&format!("{skill}/reference/run-file.md")),
        "run file, in this release\n"
    );
}

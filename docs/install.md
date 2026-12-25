# Install

## With one command

macOS or Linux, in the Terminal:

```bash
curl -fsSL https://raw.githubusercontent.com/edouard38000/synthetic-customers/main/install.sh | sh
```

Windows, in PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://raw.githubusercontent.com/edouard38000/synthetic-customers/main/install.ps1 | iex"
```

The script works for your user only: no sudo, no administrator rights, no token, no git. It:

1. downloads the prebuilt tool for your computer from the
   [GitHub release](https://github.com/edouard38000/synthetic-customers/releases) and checks it
   against the release's `SHA256SUMS.txt`;
2. starts it once (`synthetic-customers --version`), and stops there with an explanation if it can't
   run on your computer;
3. copies it to `~/.local/bin`, or `%LOCALAPPDATA%\Programs\synthetic-customers\bin` on Windows;
4. copies the skill of the same release to `~/.claude/skills`, where Claude Code reads it, and to
   `~/.agents/skills` if the `codex` command is on your computer.

If anything goes wrong before step 3, nothing is installed. Paste the command again to update. If your copy of
the skill is different from the new one, because it is older or because you changed it, it is moved
next to the skills folder and the script says where. A skill folder that is a link is left alone.

To pick a release or a folder, set `SYNTHETIC_CUSTOMERS_VERSION` (e.g. `v0.1.0`) or
`SYNTHETIC_CUSTOMERS_INSTALL_DIR` before running the script. "Latest" means the latest full release:
pre-releases are only installed when named.

Not covered by prebuilt binaries yet: Linux on ARM, Alpine Linux, and Linux with a glibc (a system
library) older than Ubuntu 22.04's. [Build from source](#build-the-tool-from-source) there.

## By hand

### The tool

Download the file for your computer and `SHA256SUMS.txt` from the
[latest release](https://github.com/edouard38000/synthetic-customers/releases/latest), then unpack it
and copy `synthetic-customers` to a folder on your PATH (the list of folders your terminal looks for
commands in). For example, on a Mac with Apple Silicon:

```bash
curl -fsSLO https://github.com/edouard38000/synthetic-customers/releases/latest/download/synthetic-customers-aarch64-apple-darwin.tar.gz
curl -fsSLO https://github.com/edouard38000/synthetic-customers/releases/latest/download/SHA256SUMS.txt
shasum -a 256 --ignore-missing -c SHA256SUMS.txt
tar -xzf synthetic-customers-aarch64-apple-darwin.tar.gz
mkdir -p ~/.local/bin
cp synthetic-customers-aarch64-apple-darwin/synthetic-customers ~/.local/bin/
synthetic-customers --version
```

If the last line says "command not found", add the folder to your PATH and open a new terminal window:

```bash
echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.zshrc    # with bash: ~/.bash_profile on a Mac, ~/.bashrc on Linux
```

If you downloaded the files in a browser instead, macOS refuses to open the tool, because it isn't
signed with an Apple developer account. Allow it once:

```bash
xattr -d com.apple.quarantine ~/.local/bin/synthetic-customers
```

### The skill

Copy the folder `skills/synthetic-customers` of this repository to where Claude Code reads skills. On
macOS or Linux:

```bash
git clone https://github.com/edouard38000/synthetic-customers.git
mkdir -p ~/.claude/skills
cp -R synthetic-customers/skills/synthetic-customers ~/.claude/skills/
```

On Windows, in PowerShell:

```powershell
git clone https://github.com/edouard38000/synthetic-customers.git
New-Item -ItemType Directory -Force "$env:USERPROFILE\.claude\skills"
Copy-Item -Recurse synthetic-customers\skills\synthetic-customers "$env:USERPROFILE\.claude\skills\"
```

Without git, use "Code", then "Download ZIP" on the
[repository page](https://github.com/edouard38000/synthetic-customers).

Codex reads `~/.agents/skills` instead (not tested yet). If Claude Code is open, restart it so that it
finds the skill. The skill checks for the tool itself, and offers to install it if it is missing.

To have the skill in one project only, copy it to `.claude/skills/` inside that project, and install the
tool by hand as well: the script puts the skill in your home folder, where every project finds it.

### Build the tool from source

With [Rust](https://rustup.rs) installed:

```bash
cargo install --locked --git https://github.com/edouard38000/synthetic-customers
```

Then copy the skill as above.

## Making a release (maintainers)

Bump `version` in `Cargo.toml`, merge, then push a matching tag:

```bash
git tag v0.1.0 && git push origin v0.1.0
```

`.github/workflows/release.yml` builds the four binaries and publishes the release. A tag with a hyphen
(e.g. `v0.2.0-rc.1`) is marked as a pre-release. The install scripts take the skill from the source of
the same tag, so a change to the skill reaches people with the next release.

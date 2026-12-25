#!/bin/sh
# Install synthetic-customers on macOS or Linux: the command and its skill.
#
#   curl -fsSL https://raw.githubusercontent.com/edouard38000/synthetic-customers/main/install.sh | sh
#
# Downloads the prebuilt binary for this computer from the GitHub release,
# checks its SHA-256 checksum, starts it once, and copies it to ~/.local/bin
# (no sudo). Then copies the skill of the same release to ~/.claude/skills, and
# to ~/.agents/skills if Codex is on this computer. Run it again to update.
#
# Optional settings (environment variables):
#   SYNTHETIC_CUSTOMERS_VERSION      release tag to install, e.g. v0.1.0 (default: latest)
#   SYNTHETIC_CUSTOMERS_INSTALL_DIR  where to put the binary (default: ~/.local/bin)
#
# Needs no token or account; it only downloads public release files.

set -eu

REPO="edouard38000/synthetic-customers"
BIN="synthetic-customers"
TRY_AGAIN="Nothing was installed. Check your internet connection, then run the same command again."
FROM_SOURCE="You can build it from source instead. This needs Rust (https://rustup.rs):
  cargo install --locked --git https://github.com/$REPO
Then copy the skill by hand, as shown in https://github.com/$REPO/blob/main/docs/install.md"

say() { printf '%s\n' "$*"; }
fail() {
	printf 'install.sh: error: %s\n' "$*" >&2
	exit 1
}

need() {
	command -v "$1" >/dev/null 2>&1 || fail "this script needs '$1', which was not found"
}

download() {
	# download URL FILE
	if command -v curl >/dev/null 2>&1; then
		curl --proto '=https' --tlsv1.2 -fsSL --retry 3 -o "$2" "$1"
	elif command -v wget >/dev/null 2>&1; then
		wget -q -O "$2" "$1"
	else
		fail "this script needs curl or wget to download files"
	fi
}

sha256_of() {
	if command -v sha256sum >/dev/null 2>&1; then
		sha256sum "$1" | cut -d ' ' -f 1
	elif command -v shasum >/dev/null 2>&1; then
		shasum -a 256 "$1" | cut -d ' ' -f 1
	else
		fail "this script needs sha256sum or shasum to check the download"
	fi
}

detect_target() {
	os=$(uname -s)
	arch=$(uname -m)
	case "$os" in
	Darwin)
		# A Terminal running under Rosetta reports x86_64 on Apple Silicon;
		# install the native build anyway.
		if [ "$arch" = "x86_64" ] &&
			[ "$(sysctl -n sysctl.proc_translated 2>/dev/null || true)" = "1" ]; then
			arch="arm64"
		fi
		case "$arch" in
		arm64 | aarch64) echo "aarch64-apple-darwin" ;;
		x86_64) echo "x86_64-apple-darwin" ;;
		*) fail "unsupported Mac CPU: $arch" ;;
		esac
		;;
	Linux)
		case "$arch" in
		x86_64 | amd64) echo "x86_64-unknown-linux-gnu" ;;
		*)
			fail "no prebuilt binary for Linux on $arch yet.
$FROM_SOURCE"
			;;
		esac
		;;
	MINGW* | MSYS* | CYGWIN*)
		fail "on Windows, use install.ps1 in PowerShell instead (see the README)"
		;;
	*)
		fail "unsupported system: $os"
		;;
	esac
}

# Says in plain words why the downloaded command does not start.
does_not_start() {
	# does_not_start EXIT_CODE FILE_WITH_ITS_MESSAGE
	why=""
	# An old glibc is named in the message. A Linux without glibc can't start the file at all,
	# which the shell reports as 127.
	if [ "$(uname -s)" = "Linux" ] && { [ "$1" -eq 127 ] || grep -q GLIBC_ "$2"; }; then
		why="It needs glibc 2.35 or later, a system library that Ubuntu 22.04, Debian 12 and newer systems have.
Older systems and Alpine Linux do not have it.
"
	fi
	cat "$2" >&2
	fail "the downloaded $BIN does not start on this computer (exit code $1), so nothing was installed.
$why$FROM_SOURCE"
}

# Puts the new skill into a folder that skills are read from. A different copy that is already
# there may hold the person's own changes, so it is moved aside, never deleted.
copy_skill() {
	# copy_skill NEW_SKILL SKILLS_FOLDER
	dest="$2/$BIN"
	if [ -L "$dest" ]; then
		say "$dest is a link to another folder, so it was left as it is."
		return
	fi
	if diff -r "$1" "$dest" >/dev/null 2>&1; then
		say "The skill in $dest is already up to date."
		return
	fi
	if [ -e "$dest" ]; then
		# Next to the skills folder and not in it, where it would be loaded as a second skill.
		{ kept=$(mktemp -d "${2%/*}/$BIN-skill-kept-$(date +%Y-%m-%d)-XXXXXX") && mv "$dest" "$kept/"; } ||
			fail "could not move the skill you had out of $2, so it was left as it is"
		say "The skill you had was different from this one. Your copy is kept in $kept/$BIN"
	fi
	{ mkdir -p "$2" && cp -R "$1" "$dest"; } ||
		fail "could not write to $2, so the skill is not installed"
	say "Installed its skill in $2"
}

main() {
	need uname
	need tar
	need mktemp

	target=$(detect_target)
	version="${SYNTHETIC_CUSTOMERS_VERSION:-latest}"
	install_dir="${SYNTHETIC_CUSTOMERS_INSTALL_DIR:-$HOME/.local/bin}"
	claude_skills="${CLAUDE_CONFIG_DIR:-$HOME/.claude}/skills"
	archive="$BIN-$target.tar.gz"

	if [ "$version" = "latest" ]; then
		base="https://github.com/$REPO/releases/latest/download"
	else
		case "$version" in
		v*) ;;
		*) version="v$version" ;;
		esac
		base="https://github.com/$REPO/releases/download/$version"
	fi

	# Copied here first and renamed at the end, so a running copy is never left half-written.
	staged="$install_dir/$BIN.tmp"

	tmp=$(mktemp -d)
	trap 'rm -rf "$tmp" "$staged"' EXIT
	trap 'exit 130' INT
	trap 'exit 143' TERM

	say "Installing $BIN for you only (no sudo): a command in $install_dir and a skill in $claude_skills"
	say ""
	say "Downloading $BIN ($version) for $target..."
	download "$base/$archive" "$tmp/$archive" ||
		fail "could not download $base/$archive (is there a published release $version?)
$TRY_AGAIN"
	download "$base/SHA256SUMS.txt" "$tmp/SHA256SUMS.txt" ||
		fail "could not download the checksum file $base/SHA256SUMS.txt
$TRY_AGAIN"

	expected=$(awk -v f="$archive" '$2 == f || $2 == "*" f { print $1 }' "$tmp/SHA256SUMS.txt")
	[ -n "$expected" ] || fail "no checksum listed for $archive"
	actual=$(sha256_of "$tmp/$archive")
	if [ "$expected" != "$actual" ]; then
		fail "checksum mismatch for $archive (expected $expected, got $actual); nothing was installed"
	fi
	say "Checksum OK."

	tar -xzf "$tmp/$archive" -C "$tmp"
	src="$tmp/$BIN-$target/$BIN"
	[ -f "$src" ] || fail "the download did not contain $BIN"

	{ mkdir -p "$install_dir" && cp "$src" "$staged"; } ||
		fail "could not write to $install_dir, so nothing was installed"
	chmod 755 "$staged"
	code=0
	installed=$("$staged" --version 2>"$tmp/message") || code=$?
	[ "$code" -eq 0 ] || does_not_start "$code" "$tmp/message"
	installed=${installed##* }

	# The skill of the same release, from the source GitHub offers for its tag.
	source="https://github.com/$REPO/archive/refs/tags/v$installed.tar.gz"
	download "$source" "$tmp/source.tar.gz" ||
		fail "could not download the skill from $source
$TRY_AGAIN"
	tar -xzf "$tmp/source.tar.gz" -C "$tmp"
	skill="$tmp/$BIN-$installed/skills/$BIN"
	[ -f "$skill/SKILL.md" ] || fail "the download did not contain the skill, so nothing was installed"

	# Everything is here and works: from now on things change.
	say ""
	mv -f "$staged" "$install_dir/$BIN"
	say "Installed $BIN $installed in $install_dir"
	copy_skill "$skill" "$claude_skills"
	if command -v codex >/dev/null 2>&1; then
		codex_skills="$HOME/.agents/skills"
		# The README used to name this older folder: update that copy, so there are never two.
		if [ -e "$HOME/.codex/skills/$BIN" ]; then
			codex_skills="$HOME/.codex/skills"
		fi
		copy_skill "$skill" "$codex_skills"
	fi

	case ":${PATH:-}:" in
	*":$install_dir:"*) ;;
	*)
		rc=""
		case "${SHELL:-}" in
		*/zsh) rc="$HOME/.zshrc" ;;
		*/bash)
			if [ "$(uname -s)" = "Darwin" ]; then
				rc="$HOME/.bash_profile"
			else
				rc="$HOME/.bashrc"
			fi
			;;
		esac
		line="export PATH=\"$install_dir:\$PATH\""
		say ""
		if [ -n "$rc" ]; then
			say "$install_dir is not on your PATH yet (the folders your terminal looks for commands in). To add it, run:"
			say ""
			say "  echo '$line' >> \"$rc\""
		else
			say "$install_dir is not on your PATH yet. Add this line to your shell's startup file:"
			say ""
			say "  $line"
		fi
		say ""
		say "then open a new terminal window. Until then you can run it as:"
		say "  $install_dir/$BIN --help"
		;;
	esac

	if ! command -v claude >/dev/null 2>&1 && ! command -v codex >/dev/null 2>&1 &&
		[ ! -x "$install_dir/claude" ]; then
		say ""
		say "The 'claude' command was not found. $BIN needs it to ask the customers, and the"
		say "Claude desktop app alone does not install it. To install it, run:"
		say ""
		say "  curl -fsSL https://claude.ai/install.sh | bash"
		say ""
		say "then run 'claude' once to log in."
	fi

	say ""
	say "If Claude Code or Codex is open, restart it so that it finds the skill."
	say "Then describe your idea there in plain words, in English."
}

main "$@"

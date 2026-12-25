# Install synthetic-customers on Windows: the command and its skill.
#
#   powershell -ExecutionPolicy Bypass -c "irm https://raw.githubusercontent.com/edouard38000/synthetic-customers/main/install.ps1 | iex"
#
# Downloads the prebuilt binary from the GitHub release, checks its SHA-256
# checksum, starts it once, and copies it to
# %LOCALAPPDATA%\Programs\synthetic-customers\bin (no administrator rights
# needed). Then copies the skill of the same release to
# %USERPROFILE%\.claude\skills, and to %USERPROFILE%\.agents\skills if Codex is
# on this computer. Run it again to update.
#
# Optional settings (environment variables):
#   SYNTHETIC_CUSTOMERS_VERSION      release tag to install, e.g. v0.1.0 (default: latest)
#   SYNTHETIC_CUSTOMERS_INSTALL_DIR  where to put the binary
#
# Needs no token or account; it only downloads public release files.

function Install-SyntheticCustomers {
    # Set inside the function so running this through `iex` does not change
    # the caller's session.
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'  # Invoke-WebRequest is much faster without the progress bar
    $Repo = 'edouard38000/synthetic-customers'
    $Bin = 'synthetic-customers'
    $TryAgain = 'Nothing was installed. Check your internet connection, then run the same command again.'
    $FromSource = "You can build it from source instead. This needs Rust (https://rustup.rs):`n" +
        "  cargo install --locked --git https://github.com/$Repo`n" +
        "Then copy the skill by hand, as shown in https://github.com/$Repo/blob/main/docs/install.md"

    # The files in a folder with their checksums, to see if two folders are the same.
    function Get-FolderContent([string]$Folder) {
        $root = (Get-Item -LiteralPath $Folder).FullName
        $lines = Get-ChildItem -LiteralPath $root -Recurse -File | ForEach-Object {
            $_.FullName.Substring($root.Length) + ' ' + (Get-FileHash -LiteralPath $_.FullName).Hash
        }
        ($lines | Sort-Object) -join "`n"
    }

    # Puts the new skill into a folder that skills are read from. A different copy that is already
    # there may hold the person's own changes, so it is moved aside, never deleted.
    function Copy-Skill([string]$NewSkill, [string]$SkillsFolder) {
        $dest = Join-Path $SkillsFolder $Bin
        if (Test-Path -LiteralPath $dest) {
            if ((Get-Item -LiteralPath $dest -Force).LinkType) {
                Write-Host "$dest is a link to another folder, so it was left as it is."
                return
            }
            if ((Get-FolderContent $NewSkill) -eq (Get-FolderContent $dest)) {
                Write-Host "The skill in $dest is already up to date."
                return
            }
            # Next to the skills folder and not in it, where it would be loaded as a second skill.
            $kept = Join-Path (Split-Path -Parent $SkillsFolder) ("$Bin-skill-kept-" + (Get-Date -Format 'yyyy-MM-dd-HHmmss'))
            Move-Item -LiteralPath $dest -Destination $kept
            Write-Host "The skill you had was different from this one. Your copy is kept in $kept"
        }
        New-Item -ItemType Directory -Path $SkillsFolder -Force | Out-Null
        Copy-Item -LiteralPath $NewSkill -Destination $dest -Recurse
        Write-Host "Installed its skill in $SkillsFolder"
    }

    # Windows PowerShell 5.1 may default to old TLS versions that GitHub refuses.
    if ($PSVersionTable.PSVersion.Major -lt 6) {
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    }

    # Only x64 builds exist. Windows on ARM runs them through its x64 emulation.
    $arch = $env:PROCESSOR_ARCHITECTURE
    if ($env:PROCESSOR_ARCHITEW6432) { $arch = $env:PROCESSOR_ARCHITEW6432 }
    switch ($arch) {
        'AMD64' { }
        'ARM64' { Write-Host 'Windows on ARM: installing the x64 build, which runs under emulation on Windows 11.' }
        default { throw "No prebuilt binary for Windows on '$arch'.`n$FromSource" }
    }
    $target = 'x86_64-pc-windows-msvc'
    $archive = "$Bin-$target.zip"

    $version = $env:SYNTHETIC_CUSTOMERS_VERSION
    if (-not $version) { $version = 'latest' }
    if ($version -eq 'latest') {
        $base = "https://github.com/$Repo/releases/latest/download"
    } else {
        if (-not $version.StartsWith('v')) { $version = "v$version" }
        $base = "https://github.com/$Repo/releases/download/$version"
    }

    $installDir = $env:SYNTHETIC_CUSTOMERS_INSTALL_DIR
    if (-not $installDir) { $installDir = Join-Path $env:LOCALAPPDATA "Programs\$Bin\bin" }
    $claudeFolder = $env:CLAUDE_CONFIG_DIR
    if (-not $claudeFolder) { $claudeFolder = Join-Path $env:USERPROFILE '.claude' }
    $claudeSkills = Join-Path $claudeFolder 'skills'

    Write-Host "Installing $Bin for you only (no administrator rights): a command in $installDir and a skill in $claudeSkills"
    Write-Host ''

    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("$Bin-install-" + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $tmp -Force | Out-Null
    try {
        Write-Host "Downloading $Bin ($version) for $target..."
        $archivePath = Join-Path $tmp $archive
        $sumsPath = Join-Path $tmp 'SHA256SUMS.txt'
        try {
            Invoke-WebRequest -UseBasicParsing -Uri "$base/$archive" -OutFile $archivePath
            Invoke-WebRequest -UseBasicParsing -Uri "$base/SHA256SUMS.txt" -OutFile $sumsPath
        } catch {
            throw "Could not download from $base (is there a published release $version?): $($_.Exception.Message)`n$TryAgain"
        }

        $expected = $null
        foreach ($line in Get-Content -Path $sumsPath) {
            $parts = $line.Trim() -split '\s+', 2
            if ($parts.Count -eq 2 -and $parts[1].TrimStart('*') -eq $archive) { $expected = $parts[0].ToLowerInvariant() }
        }
        if (-not $expected) { throw "No checksum listed for $archive." }
        $actual = (Get-FileHash -Algorithm SHA256 -Path $archivePath).Hash.ToLowerInvariant()
        if ($expected -ne $actual) {
            throw "Checksum mismatch for $archive (expected $expected, got $actual). Nothing was installed."
        }
        Write-Host 'Checksum OK.'

        $extractDir = Join-Path $tmp 'x'
        Expand-Archive -Path $archivePath -DestinationPath $extractDir -Force
        $src = Join-Path $extractDir "$Bin-$target\$Bin.exe"
        if (-not (Test-Path -LiteralPath $src)) { throw "The download did not contain $Bin.exe." }

        $problem = $null
        try {
            $answer = & $src --version
            if ($LASTEXITCODE -ne 0) { $problem = "exit code $LASTEXITCODE" }
        } catch {
            $problem = $_.Exception.Message
        }
        if ($problem) {
            throw "The downloaded $Bin.exe does not start on this computer ($problem), so nothing was installed.`n$FromSource"
        }
        $installed = ($answer -split ' ')[-1]

        # The skill of the same release, from the source GitHub offers for its tag.
        $source = "https://github.com/$Repo/archive/refs/tags/v$installed.zip"
        $sourcePath = Join-Path $tmp 'source.zip'
        try {
            Invoke-WebRequest -UseBasicParsing -Uri $source -OutFile $sourcePath
        } catch {
            throw "Could not download the skill from $source ($($_.Exception.Message))`n$TryAgain"
        }
        $sourceDir = Join-Path $tmp 's'
        Expand-Archive -Path $sourcePath -DestinationPath $sourceDir -Force
        $skill = Join-Path $sourceDir "$Bin-$installed\skills\$Bin"
        if (-not (Test-Path -LiteralPath (Join-Path $skill 'SKILL.md'))) {
            throw 'The download did not contain the skill, so nothing was installed.'
        }

        # Everything is here and works: from now on things change.
        New-Item -ItemType Directory -Path $installDir -Force | Out-Null
        $dest = Join-Path $installDir "$Bin.exe"
        try {
            Copy-Item -LiteralPath $src -Destination $dest -Force
        } catch {
            throw "Could not write $dest. If $Bin is running, close it and try again. ($($_.Exception.Message))"
        }
        Write-Host ''
        Write-Host "Installed $Bin $installed in $installDir"
        Copy-Skill $skill $claudeSkills
        if (Get-Command codex -ErrorAction SilentlyContinue) {
            Copy-Skill $skill (Join-Path $env:USERPROFILE '.agents\skills')
        }
    } finally {
        Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
    }

    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    $onPath = @($userPath -split ';') + @($env:Path -split ';') |
        Where-Object { $_ -and ($_.TrimEnd('\') -ieq $installDir.TrimEnd('\')) }
    if (-not $onPath) {
        Write-Host ''
        Write-Host "$installDir is not on your PATH yet (the folders your terminal looks for commands in). To add it, run:"
        Write-Host ''
        $q = $installDir -replace "'", "''"
        $qDest = $dest -replace "'", "''"
        Write-Host "  [Environment]::SetEnvironmentVariable('Path', [Environment]::GetEnvironmentVariable('Path', 'User') + ';$q', 'User')"
        Write-Host ''
        Write-Host 'then open a new terminal window. Until then you can run it as:'
        Write-Host "  & '$qDest' --help"
    }

    if (-not (Get-Command claude, codex -ErrorAction SilentlyContinue)) {
        Write-Host ''
        Write-Host "The 'claude' command was not found. $Bin needs it to ask the customers, and the"
        Write-Host 'Claude desktop app alone does not install it. To install it, run:'
        Write-Host ''
        Write-Host '  irm https://claude.ai/install.ps1 | iex'
        Write-Host ''
        Write-Host "then run 'claude' once to log in."
    }

    Write-Host ''
    Write-Host 'If Claude Code or Codex is open, restart it so that it finds the skill.'
    Write-Host 'Then describe your idea there in plain words, in English.'
}

Install-SyntheticCustomers

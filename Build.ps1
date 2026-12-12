# Build the portable Windows release and optionally its x64 installer.
[CmdletBinding(DefaultParameterSetName = 'Editor')]
param(
    [Parameter(ParameterSetName = 'Plugin', Position = 0)]
    [ValidateSet('sql')][string]$Plugin,
    [Parameter(ParameterSetName = 'Editor')][switch]$Installer
)

$ErrorActionPreference = 'Stop'
$restartEditor = $false
Push-Location -LiteralPath $PSScriptRoot
try {
    if ($Plugin -eq 'sql') {
        $sqlSource = Join-Path (Split-Path -Parent $PSScriptRoot) 'nanobug-sql-plugin'
        $sqlManifest = Join-Path $sqlSource 'Cargo.toml'
        if (!(Test-Path -LiteralPath $sqlManifest -PathType Leaf)) {
            throw "Missing SQL plugin source at '$sqlSource'."
        }
        $targetDir = Join-Path $PSScriptRoot 'target'
        cargo build --release --locked --offline --manifest-path $sqlManifest --target-dir $targetDir --target wasm32-unknown-unknown
        if ($LASTEXITCODE -ne 0) { throw 'SQL plugin build failed.' }
        $sqlOutput = Join-Path $PSScriptRoot 'dist/language-plugins'
        New-Item -ItemType Directory -Path $sqlOutput -Force | Out-Null
        $sqlArchive = Join-Path $sqlOutput 'nanobug-sql-plugin.zip'
        $sqlCandidate = Join-Path $sqlOutput ('.sql-' + [Guid]::NewGuid().ToString('N') + '.zip')
        $sqlFiles = @(
            (Join-Path $sqlSource 'nanobug-plugin.toml')
            (Join-Path $sqlSource 'detect.js')
            (Join-Path $targetDir 'wasm32-unknown-unknown/release/nanobug_sql_plugin.wasm')
        )
        try {
            Compress-Archive -LiteralPath $sqlFiles -DestinationPath $sqlCandidate
            Add-Type -AssemblyName System.IO.Compression.FileSystem
            $archive = [IO.Compression.ZipFile]::OpenRead($sqlCandidate)
            try {
                if ($archive.Entries.Count -ne $sqlFiles.Count) { throw 'Unexpected SQL ZIP entries.' }
                foreach ($file in $sqlFiles) {
                    $entry = $archive.GetEntry([IO.Path]::GetFileName($file))
                    if (!$entry -or $entry.Length -ne (Get-Item -LiteralPath $file).Length) {
                        throw "Invalid SQL ZIP entry for $file."
                    }
                }
            } finally { $archive.Dispose() }
            if ([IO.File]::Exists($sqlArchive)) {
                [IO.File]::Replace($sqlCandidate, $sqlArchive, [NullString]::Value)
            } else {
                [IO.File]::Move($sqlCandidate, $sqlArchive)
            }
        } finally {
            if ([IO.File]::Exists($sqlCandidate)) { [IO.File]::Delete($sqlCandidate) }
        }
        Write-Output $sqlArchive
        return
    }
    # An explicit target applies the static CRT to the binaries and their native dependencies,
    # while build scripts and procedural macros keep the host toolchain's normal linkage.
    $targetDir = Join-Path $PSScriptRoot 'target'
    if ($Installer) {
        $releaseTarget = 'x86_64-pc-windows-msvc'
        $compiler = @(
            (Get-Command ISCC.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty Source)
            (Join-Path $targetDir 'packaging-tools/inno-setup/ISCC.exe')
            "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
            "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
        ) | Where-Object { $_ -and (Test-Path -LiteralPath $_ -PathType Leaf) } | Select-Object -First 1
        if (!$compiler) { throw 'Install Inno Setup 6.5 or later and make ISCC.exe available to build the installer.' }
        $metadata = cargo metadata --locked --offline --no-deps --format-version 1 | ConvertFrom-Json
        $appVersion = ($metadata.packages | Where-Object name -eq 'nanobug').version
        if ($LASTEXITCODE -ne 0 -or !$appVersion) { throw 'Could not read the Nanobug package version.' }
    } else {
        $releaseTarget = rustc --print host-tuple
        if ($LASTEXITCODE -ne 0 -or !$releaseTarget) { throw 'Could not determine the Windows build target.' }
    }
    $releaseDir = Join-Path $targetDir "$releaseTarget/release"
    $staticCrt = '-Ctarget-feature=+crt-static'
    $priorEncodedFlags = $env:CARGO_ENCODED_RUSTFLAGS
    $priorFlags = $env:RUSTFLAGS
    try {
        # Cargo gives these environment overrides priority over target-specific rustflags.
        if ($null -ne $priorEncodedFlags) {
            $env:CARGO_ENCODED_RUSTFLAGS = (@($priorEncodedFlags, $staticCrt) -ne '') -join [char]31
        } elseif ($null -ne $priorFlags) {
            $env:RUSTFLAGS = "$priorFlags $staticCrt".TrimStart()
        }
        cargo build --release --locked --offline --target $releaseTarget --target-dir $targetDir `
            --config "target.$releaseTarget.rustflags=['$staticCrt']" -p nanobug -p nanobug-plugin-runtime
        if ($LASTEXITCODE -ne 0) { throw 'Release build failed.' }
    } finally {
        $env:CARGO_ENCODED_RUSTFLAGS = $priorEncodedFlags
        $env:RUSTFLAGS = $priorFlags
    }
    $outputPath = Join-Path $PSScriptRoot 'dist'
    New-Item -ItemType Directory -Path $outputPath -Force | Out-Null
    $versionId = [Guid]::NewGuid().ToString('N')
    $stagePath = Join-Path $outputPath "package.new-$versionId"
    $targetPath = Join-Path $outputPath 'Nanobug.exe'
    $runtimePath = Join-Path $outputPath 'nanobug-plugin-runtime.exe'
    $stagedPath = Join-Path $stagePath 'Nanobug.exe'
    $runtimeStage = Join-Path $stagePath 'nanobug-plugin-runtime.exe'
    $launcherStage = Join-Path $stagePath '启动 Nanobug.cmd'
    $noticesStage = Join-Path $stagePath 'THIRD-PARTY-NOTICES.md'
    $archiveStage = Join-Path $stagePath 'Nanobug-Windows-Preview.zip'
    $releaseFiles = @($stagedPath, $runtimeStage, $launcherStage, $noticesStage)
    $packageOutputs = @($launcherStage, $noticesStage, $archiveStage)
    if ($Installer) {
        $installerBaseName = 'Nanobug-Windows-Setup-x64'
        $installerStage = Join-Path $stagePath "$installerBaseName.exe"
        $packageOutputs += $installerStage
    }

    New-Item -ItemType Directory -Path $stagePath | Out-Null
    try {
        Copy-Item -LiteralPath (Join-Path $releaseDir 'nanobug.exe') -Destination $stagedPath
        Copy-Item -LiteralPath (Join-Path $releaseDir 'nanobug-plugin-runtime.exe') -Destination $runtimeStage
        $launcher = "@echo off`r`nstart `"`" `"%~dp0Nanobug.exe`"`r`n"
        Set-Content -LiteralPath $launcherStage -Value $launcher -Encoding ascii

        # Keep the original notices with their assets and include the full text in each release.
        $noticeSources = [ordered]@{
            '[GPUI 0.3.0](https://github.com/zed-industries/gpui/tree/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9) including Nanobug Windows and D3D11 adaptations (Apache-2.0)' = 'vendor\gpui_platform_windows\LICENSE-APACHE'
            'Alibaba PuHuiTi 3.0' = 'assets\fonts\AlibabaPuHuiTi-3-Notice.txt'
            'Maple Mono'          = 'assets\fonts\MapleMono-OFL.txt'
            'Recursive'           = 'assets\fonts\Recursive-OFL.txt'
            'Material Icon Theme' = 'assets\icons\material\Material-Icon-Theme-MIT.txt'
            'Leader hint icons'   = 'assets\icons\Leader-Icons-Licenses.txt'
            'Markdown preview'    = 'assets\markdown\Markdown-Preview-Notices.txt'
            'Alacritty terminal (Apache-2.0)' = 'assets\terminal\Alacritty-APACHE-2.0.txt'
            'English Hunspell dictionary (SCOWL)' = 'assets\spelling\en_US-LICENSE.txt'
            '[Spellbook 0.4.2 source](https://crates.io/api/v1/crates/spellbook/0.4.2/download) (MPL-2.0)' = 'assets\spelling\Spellbook-MPL-2.0.txt'
        }
        $noticeSections = foreach ($source in $noticeSources.GetEnumerator()) {
            $notice = Get-Content -LiteralPath (Join-Path $PSScriptRoot $source.Value) -Raw -Encoding UTF8
            "## $($source.Key)`n`n~~~text`n$notice`n~~~"
        }
        $notices = (@('# Third-Party Notices') + $noticeSections) -join "`n`n"
        [IO.File]::WriteAllText($noticesStage, "$notices`n")

        # Package the staged files so earlier builds in dist cannot enter the ZIP.
        Compress-Archive -LiteralPath $releaseFiles -DestinationPath $archiveStage
        if ($Installer) {
            $manifest = Join-Path $PSScriptRoot 'packaging/windows/installer.iss'
            & $compiler /Q "/DAppVersion=$appVersion" "/DPayloadDir=$stagePath" "/O$stagePath" "/F$installerBaseName" $manifest
            if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $installerStage -PathType Leaf)) {
                throw 'Windows installer build failed.'
            }
        }

        # Use the normal window close path so the editor can resolve unsaved changes before the swap.
        $sessionId = (Get-Process -Id $PID).SessionId
        $editors = Get-Process -Name 'Nanobug','Nanobug.previous-*' -ErrorAction SilentlyContinue |
            Where-Object {
                $editorPath = $_.Path
                $_.SessionId -eq $sessionId -and $editorPath -and
                    [IO.Path]::GetDirectoryName($editorPath) -eq $outputPath -and
                    [IO.Path]::GetFileName($editorPath) -match '^Nanobug(?:\.previous-[0-9a-f]{32})?\.exe$'
            }
        foreach ($editor in $editors) {
            if ($editor.HasExited) { continue }
            $closeRequested = $editor.CloseMainWindow()
            if (-not $closeRequested -and -not $editor.HasExited) {
                throw "Could not close Nanobug (PID $($editor.Id)). The update was not installed."
            }
            Write-Host "Waiting for Nanobug (PID $($editor.Id)) to close. Confirm any prompts in its window."
            if (-not $editor.WaitForExit(60000)) {
                throw "Nanobug (PID $($editor.Id)) did not close within 60 seconds. The update was not installed."
            }
            $restartEditor = $true
        }

        # Keep the old executable pair available until the swap can no longer roll back.
        $previousPath = Join-Path $outputPath "Nanobug.previous-$versionId.exe"
        $runtimePrevious = Join-Path $outputPath "plugin-runtime.previous-$versionId.exe"
        $hadPrevious = Test-Path -LiteralPath $targetPath
        $hadRuntime = Test-Path -LiteralPath $runtimePath
        $runtimeSwitched = $false
        try {
            if ($hadPrevious) { Move-Item -LiteralPath $targetPath -Destination $previousPath }
            if ($hadRuntime) { Move-Item -LiteralPath $runtimePath -Destination $runtimePrevious }
            Move-Item -LiteralPath $runtimeStage -Destination $runtimePath
            $runtimeSwitched = $true
            Move-Item -LiteralPath $stagedPath -Destination $targetPath
        } catch {
            if ($runtimeSwitched) { Move-Item -LiteralPath $runtimePath -Destination $runtimeStage }
            if ($hadRuntime -and (Test-Path -LiteralPath $runtimePrevious) -and -not (Test-Path -LiteralPath $runtimePath)) {
                Move-Item -LiteralPath $runtimePrevious -Destination $runtimePath
            }
            if ($hadPrevious -and -not (Test-Path -LiteralPath $targetPath)) {
                Move-Item -LiteralPath $previousPath -Destination $targetPath
            }
            throw
        }
        foreach ($file in $packageOutputs) {
            Move-Item -LiteralPath $file -Destination $outputPath -Force
        }

        # Remove only the loose notice files shipped by earlier builds.
        $legacyNotices = @($noticeSources.Values | Split-Path -Leaf) + 'Lucide-ISC.txt'
        foreach ($file in $legacyNotices) {
            $legacyPath = Join-Path $outputPath $file
            if (Test-Path -LiteralPath $legacyPath -PathType Leaf) {
                Remove-Item -LiteralPath $legacyPath
            }
        }
    } finally {
        foreach ($file in (@($stagedPath, $runtimeStage) + $packageOutputs)) {
            if (Test-Path -LiteralPath $file -PathType Leaf) {
                Remove-Item -LiteralPath $file
            }
        }
        [IO.Directory]::Delete($stagePath)
    }

    # Retry backups left by earlier builds once Windows releases their executables.
    foreach ($backup in Get-ChildItem -LiteralPath $outputPath -File) {
        if ($backup.Name -match '^(?:Nanobug|plugin-runtime)\.previous-([0-9a-f]{32})\.exe$') {
            # A concurrent build can still need its backups while its staging directory exists.
            $backupStage = Join-Path $outputPath "package.new-$($Matches[1])"
            if (Test-Path -LiteralPath $backupStage -PathType Container) { continue }

            try {
                Remove-Item -LiteralPath $backup.FullName
            } catch [System.Management.Automation.ItemNotFoundException] {
                # Another build already removed this backup.
            } catch {
                Write-Warning "Could not remove '$($backup.FullName)'. Cleanup will retry on the next successful build. $_"
            }
        }
    }
} finally {
    Pop-Location
    # Reopen the installed editor, including when a failed swap restored the previous version.
    if ($restartEditor -and (Test-Path -LiteralPath $targetPath -PathType Leaf)) {
        Start-Process -FilePath $targetPath -WorkingDirectory $PSScriptRoot
    }
}
Write-Output $targetPath
if ($Installer) { Write-Output (Join-Path $outputPath "$installerBaseName.exe") }

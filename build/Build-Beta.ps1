<#
.SYNOPSIS
    Modern Beta release & modular installer build pipeline for RustCoreWatch.
    Runs the full 8-step verification & build pipeline:
    1. Renders high-DPI Dark/Light installer artwork
    2. Runs Anti-Cheat static audit, rustfmt --check, bundled UI JS check, and RustSec (cargo-audit)
    3. Runs Clippy (-D warnings) and Rust unit tests (--locked)
    4. Builds optimized Release binaries (locked deps)
    5. Runs live GUI smoke tests (--smoke-test default, --narrow, --maximized)
    6. Stages release directory (exe + optional agent/sensors + PawnIO)
    7. Packages Portable.zip, compiles Inno Setup 6.7+ installer, and writes SHA-256 checksums
    8. Runs Windows Defender behavioral + unexcluded MpCmdRun.exe scan & Event Log audit

.EXAMPLE
    .\build\Build-Beta.ps1
    .\build\Build-Beta.ps1 -Bump beta
    .\build\Build-Beta.ps1 -Bump patch
    .\build\Build-Beta.ps1 -SkipTests
    .\build\Build-Beta.ps1 -SkipInstaller
    .\build\Build-Beta.ps1 -SkipRustSec -SkipSmokeTests
#>
[CmdletBinding()]
param(
    [ValidateSet("none", "beta", "patch", "minor", "major")]
    [string]$Bump = "none",
    [switch]$SkipTests,
    [switch]$SkipBuild,
    [switch]$SkipInstaller,
    [switch]$SkipZip,
    [switch]$IncludeFleetAgent,
    [switch]$IncludeSensors,
    [switch]$SignRelease,
    [switch]$UpdateWinGet,
    [switch]$SkipDefenderAudit,
    [switch]$SkipRustSec,
    [switch]$SkipSmokeTests,
    [string]$IsccPath
)

$ErrorActionPreference = "Stop"
$BuildStartedAt = Get-Date

# Auto-locate Windows SDK rc.exe so tauri-winres never fails in plain PowerShell sessions.
if (-not $env:RC) {
    $kitsRoot = Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10\bin"
    if (Test-Path -LiteralPath $kitsRoot) {
        $rcExe = Get-ChildItem -Path $kitsRoot -Recurse -Filter "rc.exe" -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -like "*\x64\*" } |
            Sort-Object FullName -Descending |
            Select-Object -First 1 -ExpandProperty FullName
        if ($rcExe) {
            $env:RC = $rcExe
            $env:PATH = "$(Split-Path -Parent $rcExe);$env:PATH"
        }
    }
}

$StepPercents = @(0, 3, 18, 42, 72, 82, 86, 95, 100)
function Format-Elapsed {
    param([double]$Seconds)
    $ts = [TimeSpan]::FromSeconds([Math]::Max(0, [int][Math]::Round($Seconds)))
    return ("{0:D2}:{1:D2}" -f [int][Math]::Floor($ts.TotalMinutes), $ts.Seconds)
}
function Show-BuildStepProgress {
    param([int]$Step, [string]$Message)
    $pct = $StepPercents[[Math]::Min($Step - 1, $StepPercents.Count - 1)]
    $elapsed = ((Get-Date) - $BuildStartedAt).TotalSeconds
    $etaStr = if ($pct -gt 0) {
        "~$(Format-Elapsed (($elapsed * (100 - $pct)) / $pct)) left"
    } else {
        "calculating..."
    }
    Write-Progress -Activity "RustCoreWatch Beta Build" -Status "[$Step/8] $Message ($pct% | Elapsed $(Format-Elapsed $elapsed) | Est. $etaStr)" -PercentComplete $pct
    Write-Host ("[{0}/8 | {1,2}% | Elapsed {2} | Est. {3}] {4}" -f $Step, $pct, (Format-Elapsed $elapsed), $etaStr, $Message) -ForegroundColor Gray
}

$ProjectRoot = Split-Path -Parent $PSScriptRoot
$BuildDir    = $PSScriptRoot
$DistRoot    = Join-Path $ProjectRoot "dist"
$signScript = Join-Path $BuildDir "Sign-ReleaseFile.ps1"
$featureArgs = @()
$buildBins = @('--bin', 'RustCoreWatch')
if ($IncludeFleetAgent) {
    if (-not (Test-Path -LiteralPath (Join-Path $ProjectRoot 'src/bin/corewatch_agent.rs') -PathType Leaf)) {
        throw 'The optional fleet agent source is required for -IncludeFleetAgent.'
    }
    $featureArgs = @('--features', 'fleet-agent')
    $buildBins += @('--bin', 'corewatch-agent')
}
if ($UpdateWinGet -and (-not $SignRelease -or $SkipInstaller)) {
    throw "-UpdateWinGet requires a signed installer build."
}
if ($SignRelease) {
    if ($SkipBuild -or $SkipTests -or $SkipSmokeTests -or $SkipRustSec -or $SkipInstaller -or $SkipDefenderAudit) {
        throw "Signed releases require a fresh build, RustSec audit, Clippy/unit tests, smoke tests, installer, and Windows Defender audit."
    }
    & $signScript -CheckConfiguration
} else {
    $DistRoot = Join-Path $DistRoot "dev"
}

# 1. Read canonical version from Cargo.toml (and optionally bump across Cargo.toml, Cargo.lock, tauri.conf.json)
$cargoPath = Join-Path $ProjectRoot "Cargo.toml"
$cargoRaw  = Get-Content -LiteralPath $cargoPath -Raw
if ($cargoRaw -notmatch '(?m)^version\s*=\s*"([^"]+)"') {
    throw "Could not parse package version from Cargo.toml."
}
$AppVersion = $Matches[1]
$verNums = ($AppVersion -replace '-.*$', '').Split('.')
$major = if ($verNums.Count -ge 1) { [int]$verNums[0] } else { 1 }
$minor = if ($verNums.Count -ge 2) { [int]$verNums[1] } else { 0 }
$patch = if ($verNums.Count -ge 3) { [int]$verNums[2] } else { 0 }
$betaNum = if ($AppVersion -match 'beta\.(\d+)') { [int]$Matches[1] } else { 0 }

if ($Bump -ne "none") {
    $oldVersion = $AppVersion
    switch ($Bump) {
        "beta" {
            if ($AppVersion -match '-beta\.(\d+)$') {
                $betaNum = [int]$Matches[1] + 1
                $AppVersion = "$major.$minor.$patch-beta.$betaNum"
            } else {
                $patch += 1; $betaNum = 1
                $AppVersion = "$major.$minor.$patch-beta.1"
            }
        }
        "patch" {
            if ($AppVersion -match '-beta\.') {
                $betaNum = 0
                $AppVersion = "$major.$minor.$patch"
            } else {
                $patch += 1; $betaNum = 0
                $AppVersion = "$major.$minor.$patch"
            }
        }
        "minor" {
            $minor += 1; $patch = 0; $betaNum = 0
            $AppVersion = "$major.$minor.0"
        }
        "major" {
            $major += 1; $minor = 0; $patch = 0; $betaNum = 0
            $AppVersion = "$major.0.0"
        }
    }
    Write-Host "Bumping version: $oldVersion -> $AppVersion" -ForegroundColor Yellow
    $cargoUpdated = [regex]::Replace($cargoRaw, '(?m)^version\s*=\s*"[^"]+"', "version = `"$AppVersion`"", 1)
    [System.IO.File]::WriteAllText($cargoPath, $cargoUpdated, [System.Text.UTF8Encoding]::new($false))

    $tauriConfPath = Join-Path $ProjectRoot "tauri.conf.json"
    if (Test-Path -LiteralPath $tauriConfPath) {
        $tauriRaw = Get-Content -LiteralPath $tauriConfPath -Raw
        $tauriUpdated = [regex]::Replace($tauriRaw, '"version"\s*:\s*"[^"]+"', "`"version`": `"$AppVersion`"", 1)
        [System.IO.File]::WriteAllText($tauriConfPath, $tauriUpdated, [System.Text.UTF8Encoding]::new($false))
    }

    $cargoLockPath = Join-Path $ProjectRoot "Cargo.lock"
    if (Test-Path -LiteralPath $cargoLockPath) {
        $lockRaw = Get-Content -LiteralPath $cargoLockPath -Raw
        $lockUpdated = [regex]::Replace(
            $lockRaw,
            '(name\s*=\s*"corewatch-rust"\r?\nversion\s*=\s*)"[^"]+"',
            "`${1}`"$AppVersion`"",
            1
        )
        [System.IO.File]::WriteAllText($cargoLockPath, $lockUpdated, [System.Text.UTF8Encoding]::new($false))
    }
}
$VersionInfo = "$major.$minor.$patch.$betaNum"

$gitBranch = "unknown"
$gitSha    = "nogit"
$gitDirty  = $false
try {
    $b = (& git -C $ProjectRoot rev-parse --abbrev-ref HEAD 2>$null)
    if ($LASTEXITCODE -eq 0 -and $b) { $gitBranch = $b.Trim() }
    $s = (& git -C $ProjectRoot rev-parse --short HEAD 2>$null)
    if ($LASTEXITCODE -eq 0 -and $s) { $gitSha = $s.Trim() }
    $st = (& git -C $ProjectRoot status --porcelain 2>$null)
    if ($LASTEXITCODE -eq 0 -and $st) { $gitDirty = $true }
} catch {}

$StageDir      = Join-Path $DistRoot "RustCoreWatch-$AppVersion"
$ZipPath       = Join-Path $DistRoot "RustCoreWatch-$AppVersion-Portable.zip"
$SetupExePath  = Join-Path $DistRoot "RustCoreWatch-$AppVersion-Setup.exe"
$ChecksumsPath = Join-Path $DistRoot "RustCoreWatch-$AppVersion-SHA256SUMS.txt"

Write-Host "=================================================================" -ForegroundColor Cyan
Write-Host "  RustCoreWatch Beta Release Builder  v$AppVersion" -ForegroundColor Cyan
Write-Host "  Git: $gitBranch @ $gitSha$(if ($gitDirty) { ' (working tree changes)' } else { ' (clean)' })" -ForegroundColor DarkCyan
Write-Host "=================================================================" -ForegroundColor Cyan

# 2. Refresh crisp 8-size icons\icon.ico & generate modern Dark/Light wizard PNG artwork
Add-Type -AssemblyName System.Drawing
$SourcePng = Join-Path $ProjectRoot "images\Icon.png"
if (-not (Test-Path -LiteralPath $SourcePng)) {
    throw "Missing source icon: $SourcePng"
}

function New-WizardSideBanner {
    param(
        [string]$OutPath,
        [string]$IconPath,
        [string]$VersionText,
        [bool]$DarkMode
    )
    # 328x628 (2x crisp DPI for modern Inno Setup 6.7+)
    $w = 328; $h = 628
    $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode     = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::ClearTypeGridFit

    try {
        $rect = New-Object System.Drawing.Rectangle(0, 0, $w, $h)
        $cTop = if ($DarkMode) { [System.Drawing.Color]::FromArgb(255, 13, 18, 30) } else { [System.Drawing.Color]::FromArgb(255, 233, 240, 250) }
        $cBot = if ($DarkMode) { [System.Drawing.Color]::FromArgb(255, 24, 35, 56) } else { [System.Drawing.Color]::FromArgb(255, 212, 226, 246) }
        $grad = New-Object System.Drawing.Drawing2D.LinearGradientBrush($rect, $cTop, $cBot, 90.0)
        $g.FillRectangle($grad, $rect)
        $grad.Dispose()

        # Subtle top & right accent border
        $accentA = [System.Drawing.Color]::FromArgb(255, 56, 189, 248)
        $accentB = [System.Drawing.Color]::FromArgb(255, 59, 130, 246)
        $topBarRect = New-Object System.Drawing.Rectangle(0, 0, $w, 6)
        $topGrad = New-Object System.Drawing.Drawing2D.LinearGradientBrush($topBarRect, $accentA, $accentB, 0.0)
        $g.FillRectangle($topGrad, $topBarRect)
        $topGrad.Dispose()

        # Subtle ambient radial glow behind logo
        $gp = New-Object System.Drawing.Drawing2D.GraphicsPath
        $gp.AddEllipse(44, 52, 240, 240)
        $glow = New-Object System.Drawing.Drawing2D.PathGradientBrush($gp)
        $glow.CenterColor = if ($DarkMode) { [System.Drawing.Color]::FromArgb(72, 56, 189, 248) } else { [System.Drawing.Color]::FromArgb(55, 49, 130, 206) }
        $glow.SurroundColors = @([System.Drawing.Color]::FromArgb(0, 56, 189, 248))
        $g.FillEllipse($glow, 44, 52, 240, 240)
        $glow.Dispose()
        $gp.Dispose()

        # Draw centered app icon
        $iconImg = [System.Drawing.Image]::FromFile($IconPath)
        try {
            $g.DrawImage($iconImg, 94, 96, 140, 140)
        } finally {
            $iconImg.Dispose()
        }

        # Typography
        $fgMain  = if ($DarkMode) { [System.Drawing.Color]::FromArgb(255, 247, 250, 252) } else { [System.Drawing.Color]::FromArgb(255, 15, 23, 42) }
        $fgSub   = if ($DarkMode) { [System.Drawing.Color]::FromArgb(255, 148, 163, 184) } else { [System.Drawing.Color]::FromArgb(255, 71, 85, 105) }
        $fgPill  = if ($DarkMode) { [System.Drawing.Color]::FromArgb(255, 125, 211, 252) } else { [System.Drawing.Color]::FromArgb(255, 29, 78, 216) }
        $pillBg  = if ($DarkMode) { [System.Drawing.Color]::FromArgb(46, 56, 189, 248) } else { [System.Drawing.Color]::FromArgb(30, 37, 99, 235) }
        $pillPenColor = if ($DarkMode) { [System.Drawing.Color]::FromArgb(120, 56, 189, 248) } else { [System.Drawing.Color]::FromArgb(110, 37, 99, 235) }

        $sfCenter = New-Object System.Drawing.StringFormat
        $sfCenter.Alignment = [System.Drawing.StringAlignment]::Center

        $fTitle = New-Object System.Drawing.Font("Segoe UI", 18, [System.Drawing.FontStyle]::Bold)
        $bMain  = New-Object System.Drawing.SolidBrush($fgMain)
        $g.DrawString("RUSTCOREWATCH", $fTitle, $bMain, [System.Drawing.RectangleF]::new(12, 258, ($w - 24), 34), $sfCenter)
        $fTitle.Dispose(); $bMain.Dispose()

        # Version pill
        $pillW = $w - 152
        $pillRect = New-Object System.Drawing.Rectangle(76, 300, $pillW, 28)
        $bPillBg  = New-Object System.Drawing.SolidBrush($pillBg)
        $pPill    = New-Object System.Drawing.Pen($pillPenColor, 1.5)
        $g.FillRectangle($bPillBg, $pillRect)
        $g.DrawRectangle($pPill, $pillRect)
        $fVer = New-Object System.Drawing.Font("Segoe UI Semibold", 10, [System.Drawing.FontStyle]::Bold)
        $bPillFg = New-Object System.Drawing.SolidBrush($fgPill)
        $g.DrawString("v$VersionText", $fVer, $bPillFg, [System.Drawing.RectangleF]::new(76, 304, $pillW, 22), $sfCenter)
        $bPillBg.Dispose(); $pPill.Dispose(); $fVer.Dispose(); $bPillFg.Dispose()

        # Feature bullets
        $fFeat = New-Object System.Drawing.Font("Segoe UI", 10, [System.Drawing.FontStyle]::Regular)
        $bSub  = New-Object System.Drawing.SolidBrush($fgSub)
        $feats = @(
            "Zero-.NET Pure-Rust Telemetry Engine",
            "Thermal Lab, Historian & USB AIO HID",
            "Unified Automation Scenes & Micro-HUD",
            "Remote Fleet Agent & Plugin SDK",
            "Standalone Native Hardware RGB"
        )
        $y = 376
        foreach ($line in $feats) {
            $g.DrawString($line, $fFeat, $bSub, [System.Drawing.RectangleF]::new(18, $y, ($w - 36), 24), $sfCenter)
            $y += 30
        }
        $fFeat.Dispose()

        # Footer note
        $fFoot = New-Object System.Drawing.Font("Segoe UI", 8.5, [System.Drawing.FontStyle]::Regular)
        $g.DrawString("Windows 10 / 11 (x64)", $fFoot, $bSub, [System.Drawing.RectangleF]::new(12, ($h - 42), ($w - 24), 22), $sfCenter)
        $fFoot.Dispose(); $bSub.Dispose(); $sfCenter.Dispose()

        $bmp.Save($OutPath, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $g.Dispose()
        $bmp.Dispose()
    }
}

function New-WizardSmallIcon {
    param([string]$OutPath, [string]$IconPath, [bool]$DarkMode)
    $sz = 110
    $bmp = New-Object System.Drawing.Bitmap($sz, $sz, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode     = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    try {
        $bg = if ($DarkMode) { [System.Drawing.Color]::FromArgb(255, 20, 25, 35) } else { [System.Drawing.Color]::FromArgb(255, 244, 247, 251) }
        $g.Clear($bg)
        $iconImg = [System.Drawing.Image]::FromFile($IconPath)
        try {
            $inner = $sz - 18
            $g.DrawImage($iconImg, 9, 9, $inner, $inner)
        } finally {
            $iconImg.Dispose()
        }
        $bmp.Save($OutPath, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $g.Dispose()
        $bmp.Dispose()
    }
}

function Invoke-SmokeTest {
    param(
        [Parameter(Mandatory)][string]$ExePath,
        [Parameter(Mandatory)][string]$Label,
        [string[]]$Arguments = @('--smoke-test'),
        [int]$TimeoutSeconds = 135
    )

    $outFile = Join-Path $env:TEMP ("cw-smoke-out-" + [guid]::NewGuid().ToString("N").Substring(0, 8) + ".log")
    $errFile = Join-Path $env:TEMP ("cw-smoke-err-" + [guid]::NewGuid().ToString("N").Substring(0, 8) + ".log")
    $proc = $null
    try {
        Write-Host ("  -> Running Smoke Test ({0}): {1} {2}" -f $Label, (Split-Path -Leaf $ExePath), ($Arguments -join ' ')) -ForegroundColor DarkCyan
        $proc = Start-Process -FilePath $ExePath -ArgumentList $Arguments -RedirectStandardOutput $outFile -RedirectStandardError $errFile -PassThru
        # Cache native Handle upfront so .ExitCode is never $null on Windows PowerShell 5.1 after WaitForExit
        $null = $proc.Handle
        if (-not $proc.WaitForExit($TimeoutSeconds * 1000)) {
            try { $proc.Kill() } catch {}
            throw "Smoke Test ($Label) timed out after ${TimeoutSeconds}s."
        }
        $proc.WaitForExit()

        $stdout = if (Test-Path -LiteralPath $outFile) { (Get-Content -LiteralPath $outFile -Raw -ErrorAction SilentlyContinue) } else { "" }
        $stderr = if (Test-Path -LiteralPath $errFile) { (Get-Content -LiteralPath $errFile -Raw -ErrorAction SilentlyContinue) } else { "" }
        if ($stdout -and $stdout.Trim()) { Write-Host ("     [stdout] {0}" -f $stdout.Trim()) -ForegroundColor Gray }
        if ($stderr -and $stderr.Trim()) { Write-Host ("     [stderr] {0}" -f $stderr.Trim()) -ForegroundColor Yellow }

        if ($proc.ExitCode -ne 0) {
            throw "Smoke Test ($Label) failed with exit code $($proc.ExitCode)."
        }
        Write-Host ("  [OK] Smoke Test ({0}) passed." -f $Label) -ForegroundColor Green
    } finally {
        if ($proc) { $proc.Dispose() }
        Remove-Item -LiteralPath $outFile, $errFile -Force -ErrorAction SilentlyContinue
    }
}

Show-BuildStepProgress -Step 1 -Message "Rendering high-DPI Dark & Light installer artwork..."
New-WizardSideBanner -OutPath (Join-Path $BuildDir "wizard-side-dark.png")    -IconPath $SourcePng -VersionText $AppVersion -DarkMode $true
New-WizardSideBanner -OutPath (Join-Path $BuildDir "wizard-side-light.png")   -IconPath $SourcePng -VersionText $AppVersion -DarkMode $false
New-WizardSmallIcon  -OutPath (Join-Path $BuildDir "wizard-header-dark.png")  -IconPath $SourcePng -DarkMode $true
New-WizardSmallIcon  -OutPath (Join-Path $BuildDir "wizard-header-light.png") -IconPath $SourcePng -DarkMode $false

# 3. Static & Security Audits, Clippy, Unit Tests, Release Build & Smoke Tests
Push-Location $ProjectRoot
try {
    Show-BuildStepProgress -Step 2 -Message "Running Anti-Cheat, formatting, JS, and RustSec audits..."

    # Anti-Cheat Static Audit (always runs — zero-injection & Safe Mode verification)
    & (Join-Path $BuildDir "Test-AntiCheatAudit.ps1") -ProjectRoot $ProjectRoot

    if (-not $SkipTests) {
        $rsFiles = @(Get-ChildItem -LiteralPath (Join-Path $ProjectRoot "src") -Filter "*.rs" -File -Recurse | ForEach-Object { $_.FullName })
        if ($rsFiles.Count -gt 0) {
            Write-Host ("  -> Checking rustfmt (--edition 2024) across {0} Rust file(s)..." -f $rsFiles.Count) -ForegroundColor DarkCyan
            & rustfmt --edition 2024 --check @rsFiles
            if ($LASTEXITCODE -ne 0) { throw "rustfmt --check failed with exit code $LASTEXITCODE" }
            Write-Host "  [OK] rustfmt check clean." -ForegroundColor Green
        }

        $nodeCmd = Get-Command node -ErrorAction SilentlyContinue
        $nodeExe = if ($nodeCmd) { $nodeCmd.Source } elseif (Test-Path -LiteralPath "C:\Program Files\nodejs\node.exe") { "C:\Program Files\nodejs\node.exe" } else { $null }
        if ($nodeExe) {
            $jsFiles = @(Get-ChildItem -LiteralPath (Join-Path $ProjectRoot "ui") -Filter "*.js" -File)
            Write-Host ("  -> Checking syntax of {0} bundled UI JavaScript file(s)..." -f $jsFiles.Count) -ForegroundColor DarkCyan
            foreach ($script in $jsFiles) {
                & $nodeExe --check $script.FullName
                if ($LASTEXITCODE -ne 0) { throw "node --check failed on $($script.Name) (exit $LASTEXITCODE)" }
            }
            Write-Host "  [OK] Bundled UI JavaScript syntax clean." -ForegroundColor Green
        } else {
            Write-Host "  [WARN] node not found on PATH — skipping bundled UI JavaScript syntax check." -ForegroundColor Yellow
        }
    } else {
        Write-Host "  -> Skipping rustfmt & UI JavaScript syntax checks (-SkipTests)." -ForegroundColor Yellow
    }

    if (-not $SkipRustSec) {
        if (-not (Get-Command cargo-audit -ErrorAction SilentlyContinue)) {
            Write-Host "  -> cargo-audit not found; installing cargo-audit 0.23.0 (--locked)..." -ForegroundColor Yellow
            & cargo install cargo-audit --version 0.23.0 --locked
            if ($LASTEXITCODE -ne 0) { throw "Failed to install cargo-audit (exit code $LASTEXITCODE)" }
        }
        Write-Host "  -> Running RustSec dependency audit (cargo audit --file Cargo.lock)..." -ForegroundColor DarkCyan
        & cargo audit --file (Join-Path $ProjectRoot "Cargo.lock")
        if ($LASTEXITCODE -ne 0) { throw "RustSec dependency audit (cargo audit) failed with exit code $LASTEXITCODE" }
        Write-Host "  [OK] RustSec dependency audit clean." -ForegroundColor Green
    } else {
        Write-Host "  -> Skipping RustSec dependency audit (-SkipRustSec)." -ForegroundColor Yellow
    }

    if (-not $SkipTests) {
        Show-BuildStepProgress -Step 3 -Message "Running cargo clippy & cargo test (--locked)..."
        & cargo clippy --all-targets --locked @featureArgs -- -D warnings
        if ($LASTEXITCODE -ne 0) { throw "cargo clippy failed with exit code $LASTEXITCODE" }
        & cargo test --locked @featureArgs
        if ($LASTEXITCODE -ne 0) { throw "cargo test failed with exit code $LASTEXITCODE" }
    } else {
        Write-Host "[3/8] Skipping clippy & unit tests (-SkipTests)." -ForegroundColor Yellow
    }

    # 4. Build optimized Release binaries (RustCoreWatch + corewatch-agent)
    if (-not $SkipBuild) {
        Show-BuildStepProgress -Step 4 -Message "Building optimized release binaries..."
        & cargo build --locked --release @featureArgs @buildBins
        if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed with exit code $LASTEXITCODE" }
    } else {
        Write-Host "[4/8] Skipping cargo build --release (-SkipBuild)." -ForegroundColor Yellow
    }
} finally {
    Pop-Location
}

$ReleaseExe = Join-Path $ProjectRoot "target\release\RustCoreWatch.exe"
$AgentExe   = Join-Path $ProjectRoot "target\release\corewatch-agent.exe"
if (-not (Test-Path -LiteralPath $ReleaseExe)) {
    throw "Release binary not found at $ReleaseExe"
}

if (-not $SkipSmokeTests -and -not $SkipTests) {
    Show-BuildStepProgress -Step 5 -Message "Running live GUI smoke tests (--smoke-test)..."
    Invoke-SmokeTest -ExePath $ReleaseExe -Label "Default" -Arguments @('--smoke-test')
    Invoke-SmokeTest -ExePath $ReleaseExe -Label "Narrow 480x720" -Arguments @('--smoke-test', '--narrow')
    Invoke-SmokeTest -ExePath $ReleaseExe -Label "Maximized" -Arguments @('--smoke-test', '--maximized')
} else {
    Write-Host "[5/8] Skipping live GUI smoke tests ($(if ($SkipSmokeTests) { '-SkipSmokeTests' } else { '-SkipTests' }))." -ForegroundColor Yellow
}

# 5. Stage Release Directory (RustCoreWatch + corewatch-agent + proven LHM Hardware Sensor Helper)
Show-BuildStepProgress -Step 6 -Message "Staging release directory: $StageDir"
if (Test-Path -LiteralPath $DistRoot) {
    Get-ChildItem -LiteralPath $DistRoot -Directory -Filter ".stale-*" -ErrorAction SilentlyContinue | ForEach-Object {
        try { Remove-Item -LiteralPath $_.FullName -Recurse -Force -ErrorAction Stop } catch {}
    }
}
if (Test-Path -LiteralPath $StageDir) {
    $stagePrefix = ([System.IO.Path]::GetFullPath($StageDir)).TrimEnd('\') + '\'
    foreach ($procName in @('RustCoreWatch', 'CoreWatchSensorHelper', 'corewatch-agent')) {
        Get-Process -Name $procName -ErrorAction SilentlyContinue | ForEach-Object {
            $pPath = $null
            try { $pPath = $_.MainModule.FileName } catch {}
            if ($pPath -and $pPath.StartsWith($stagePrefix, [System.StringComparison]::OrdinalIgnoreCase)) {
                Write-Host "  -> Stopping running $procName (PID $($_.Id)) from staging directory..." -ForegroundColor Yellow
                try {
                    Stop-Process -Id $_.Id -Force -ErrorAction Stop
                    Start-Sleep -Milliseconds 300
                } catch {}
            }
        }
    }
    try {
        Remove-Item -LiteralPath $StageDir -Recurse -Force -ErrorAction Stop
    } catch {
        # On Windows NTFS, a running (even elevated) .exe/.dll cannot be deleted, but it CAN be moved out of the way.
        $staleDir = Join-Path $DistRoot (".stale-" + (Get-Date -Format "yyyyMMdd-HHmmss"))
        $null = New-Item -ItemType Directory -Path $staleDir -Force
        $movedAny = $false
        $idx = 0
        foreach ($file in @(Get-ChildItem -LiteralPath $StageDir -Recurse -File -Force -ErrorAction SilentlyContinue)) {
            try {
                Remove-Item -LiteralPath $file.FullName -Force -ErrorAction Stop
            } catch {
                $idx++
                $dest = Join-Path $staleDir ("{0}_{1}" -f $idx, $file.Name)
                try {
                    Move-Item -LiteralPath $file.FullName -Destination $dest -Force -ErrorAction Stop
                    $movedAny = $true
                } catch {}
            }
        }
        if ($movedAny) {
            Write-Host "  -> Moved locked running binary out of staging to $staleDir (will auto-clean once closed)." -ForegroundColor Yellow
        }
        # Remove any now-empty subdirectories inside $StageDir (deepest first).
        Get-ChildItem -LiteralPath $StageDir -Recurse -Directory -Force -ErrorAction SilentlyContinue |
            Sort-Object { $_.FullName.Length } -Descending | ForEach-Object {
                try { Remove-Item -LiteralPath $_.FullName -Force -ErrorAction Stop } catch {}
            }
        # Try removing $StageDir itself; if a running process holds $StageDir as its working directory,
        # reuse the now-empty directory in place as long as no files remain inside it.
        try {
            Remove-Item -LiteralPath $StageDir -Recurse -Force -ErrorAction Stop
        } catch {
            $remainingFiles = @(Get-ChildItem -LiteralPath $StageDir -Recurse -File -Force -ErrorAction SilentlyContinue)
            if ($remainingFiles.Count -gt 0) {
                throw "Could not clear staging directory '$StageDir' — locked file(s) remain: $($remainingFiles.Name -join ', '). Original error: $($_.Exception.Message)"
            }
            Write-Host "  -> Staging directory is held as a process working directory; reusing empty folder in place." -ForegroundColor Yellow
        }
    }
}
if (-not (Test-Path -LiteralPath $StageDir)) {
    $null = New-Item -ItemType Directory -Path $StageDir -Force
}
Copy-Item -LiteralPath $ReleaseExe -Destination (Join-Path $StageDir "RustCoreWatch.exe") -Force
$HasAgent = $false
if ($IncludeFleetAgent -and (Test-Path -LiteralPath $AgentExe)) {
    Copy-Item -LiteralPath $AgentExe -Destination (Join-Path $StageDir "corewatch-agent.exe") -Force
    $HasAgent = $true
}
$HasSensors = $false
$prepSensors = Join-Path $ProjectRoot "prepare-sensors.ps1"
if ($IncludeSensors -and (Test-Path -LiteralPath $prepSensors)) {
    try {
        & $prepSensors -Release
    } catch {
        Write-Warning "prepare-sensors.ps1 reported: $_"
    }
}
$sensorsSrc = Join-Path $ProjectRoot "target\release\sensors"
if ($IncludeSensors -and (Test-Path -LiteralPath $sensorsSrc)) {
    Copy-Item -LiteralPath $sensorsSrc -Destination (Join-Path $StageDir "sensors") -Recurse -Force
    $HasSensors = $true
}
$pawnioSrc = Join-Path $ProjectRoot "assets\pawnio"
if (Test-Path -LiteralPath $pawnioSrc) {
    Copy-Item -LiteralPath $pawnioSrc -Destination (Join-Path $StageDir "pawnio") -Recurse -Force
}

$buildInfo = [ordered]@{
    product     = "RustCoreWatch"
    version     = $AppVersion
    gitBranch   = $gitBranch
    gitSha      = $gitSha
    gitDirty    = $gitDirty
    builtUtc    = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
    pureRust    = $true
    agent       = $HasAgent
    arch        = "x64"
}
($buildInfo | ConvertTo-Json -Depth 3) + "`n" | Set-Content -LiteralPath (Join-Path $StageDir "build-info.json") -Encoding UTF8

$readmeTxt = @"
RustCoreWatch v$AppVersion (Windows x64)
============================================================
Native Rust + Win32 + WebView2 System Telemetry, Hardware RGB,
Diagnostics, Operations & Developer Workbench.

Quick Tips:
- On first launch, the in-app Setup Wizard lets you configure theme,
  dashboard layout, telemetry, Admin/User launch mode, and visible tabs.
- Press Ctrl+K for the Quick Command Palette (50+ actions).
- Press Ctrl+, for Settings (Launch Privilege Mode, General,
  Font Size, Directories, Telemetry, Privacy & Reports).
- Click Modules in the header bar to show/hide sections or apply presets.
- To enable CPU die temperatures and SMBus DRAM RGB control, install
  the signed PawnIO driver (winget install namazso.PawnIO) and choose
  Administrator mode in Setup or Settings -> General.

Project & Releases:
https://rustcorewatch.com
https://github.com/jonathan820612/RustCoreWatch-Host-Engine
"@
$readmeTxt | Set-Content -LiteralPath (Join-Path $StageDir "README.txt") -Encoding UTF8

# 6. Package Portable ZIP & Compile Modern Modular Installer (Inno Setup 6.7+)
$artifacts = New-Object System.Collections.Generic.List[string]

if ($SignRelease) {
    Get-ChildItem -LiteralPath $StageDir -File -Filter '*.exe' | ForEach-Object {
        & $signScript -Path $_.FullName
    }
}

if (-not $SkipZip) {
    Show-BuildStepProgress -Step 7 -Message "Packaging Portable ZIP: $ZipPath"
    if (Test-Path -LiteralPath $ZipPath) { Remove-Item -LiteralPath $ZipPath -Force }
    Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $ZipPath -CompressionLevel Optimal -Force
    $artifacts.Add($ZipPath)
}

if (-not $SkipInstaller) {
    $iscc = if ($IsccPath) { (Get-Item -LiteralPath $IsccPath).FullName } else { @(
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
    ) | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1 }

    if (-not $iscc) {
        throw "Inno Setup 6 (ISCC.exe) was not found. Install Inno Setup 6.7+ or pass -SkipInstaller."
    }

    Show-BuildStepProgress -Step 7 -Message "Compiling modular installer via Inno Setup ($iscc)..."
    $issPath = Join-Path $BuildDir "RustCoreWatch.iss"
    $setupArgs = @("/O$DistRoot", "/DMyAppVersion=$AppVersion", "/DMyVersionInfo=$VersionInfo", "/DStageDir=$StageDir")
    if ($HasAgent) { $setupArgs += "/DHasFleetAgent" }
    if ($HasSensors) { $setupArgs += "/DHasSensors" }
    & $iscc @setupArgs $issPath
    if ($LASTEXITCODE -ne 0) {
        throw "ISCC.exe failed with exit code $LASTEXITCODE"
    }
    if (-not (Test-Path -LiteralPath $SetupExePath)) {
        throw "Expected installer not found at $SetupExePath"
    }
    if ($SignRelease) {
        & $signScript -Path $SetupExePath
    }
    $artifacts.Add($SetupExePath)
}

# 7. Write SHA-256 Checksums & sync WinGet manifests
$sumLines = New-Object System.Collections.Generic.List[string]
$setupSha256 = $null
foreach ($file in $artifacts) {
    $hash = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
    $name = Split-Path -Leaf $file
    $sumLines.Add("$hash  $name")
    if ($file -eq $SetupExePath) { $setupSha256 = $hash.ToUpperInvariant() }
}
if ($sumLines.Count -gt 0) {
    $sumLines | Set-Content -LiteralPath $ChecksumsPath -Encoding ASCII
}
$wingetDir = Join-Path $ProjectRoot "manifests\winget"
$wingetInst = Join-Path $wingetDir "CoreWatch.RustCoreWatch.installer.yaml"
if ($UpdateWinGet -and $setupSha256 -and (Test-Path -LiteralPath $wingetInst)) {
    $wg = Get-Content -LiteralPath $wingetInst -Raw
    $wg = [regex]::Replace($wg, '(?m)^PackageVersion:\s*.*$', "PackageVersion: $AppVersion")
    $wg = [regex]::Replace($wg, '(?m)^(\s*InstallerUrl:\s*).*$', "`${1}https://github.com/jonathan820612/RustCoreWatch-Host-Engine/releases/download/v$AppVersion/RustCoreWatch-$AppVersion-Setup.exe")
    $wg = [regex]::Replace($wg, '(?m)^(\s*InstallerSha256:\s*).*$', "`${1}$setupSha256")
    [System.IO.File]::WriteAllText($wingetInst, $wg, [System.Text.UTF8Encoding]::new($false))
}
foreach ($wgFile in @("CoreWatch.RustCoreWatch.yaml", "CoreWatch.RustCoreWatch.locale.en-US.yaml")) {
    $p = Join-Path $wingetDir $wgFile
    if ($UpdateWinGet -and (Test-Path -LiteralPath $p)) {
        $raw = Get-Content -LiteralPath $p -Raw
        $raw = [regex]::Replace($raw, '(?m)^PackageVersion:\s*.*$', "PackageVersion: $AppVersion")
        $raw = [regex]::Replace($raw, '(?m)^(\s*ReleaseNotesUrl:\s*).*$', "`${1}https://github.com/jonathan820612/RustCoreWatch-Host-Engine/releases/tag/v$AppVersion")
        [System.IO.File]::WriteAllText($p, $raw, [System.Text.UTF8Encoding]::new($false))
    }
}

if (-not $SkipDefenderAudit) {
    Show-BuildStepProgress -Step 8 -Message "Running Windows Defender & behavioral trigger audit..."
    $auditTargets = New-Object System.Collections.Generic.List[string]
    $stagedExe = Join-Path $StageDir "RustCoreWatch.exe"
    if (Test-Path -LiteralPath $stagedExe) { $auditTargets.Add($stagedExe) }
    foreach ($file in $artifacts) { $auditTargets.Add($file) }
    & (Join-Path $BuildDir "Test-DefenderAudit.ps1") -Paths $auditTargets.ToArray() -ProjectRoot $ProjectRoot -Since $BuildStartedAt
} else {
    Write-Host "[8/8] Skipping Windows Defender audit (-SkipDefenderAudit)." -ForegroundColor Yellow
}

Write-Progress -Activity "RustCoreWatch Beta Build" -Completed
$totalElapsed = Format-Elapsed (((Get-Date) - $BuildStartedAt).TotalSeconds)
Write-Host "`n=================================================================" -ForegroundColor Green
Write-Host "  RustCoreWatch v$AppVersion Beta Build Complete! (Total time: $totalElapsed)" -ForegroundColor Green
foreach ($file in $artifacts) {
    $item = Get-Item -LiteralPath $file
    $mb = [math]::Round($item.Length / 1MB, 2)
    Write-Host ("  - {0} ({1} MB)" -f $item.Name, $mb) -ForegroundColor White
}
if (Test-Path -LiteralPath $ChecksumsPath) {
    Write-Host ("  - {0}" -f (Split-Path -Leaf $ChecksumsPath)) -ForegroundColor Gray
}
Write-Host "=================================================================" -ForegroundColor Green

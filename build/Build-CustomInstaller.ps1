<#
.SYNOPSIS
    Interactive Custom Installer Builder for RustCoreWatch (WPF GUI).
    Lets you visually pick and choose which modules, presets, companion tools,
    and launch defaults to package into a custom Inno Setup installer.
#>
$ErrorActionPreference = "Stop"

# WPF requires Single-Threaded Apartment (STA). Re-launch hidden in STA mode if needed.
if ([System.Threading.Thread]::CurrentThread.ApartmentState -ne [System.Threading.ApartmentState]::STA) {
    Start-Process -FilePath "powershell.exe" `
        -ArgumentList @("-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-STA", "-File", "`"$PSCommandPath`"") `
        -WindowStyle Hidden
    exit 0
}

# Hide any attached console window so only the GUI is shown (keep handles intact for child processes).
try {
    Add-Type -Name Win32ConsoleHide -Namespace CoreWatchBuilder -MemberDefinition @'
        [System.Runtime.InteropServices.DllImport("kernel32.dll")]
        public static extern System.IntPtr GetConsoleWindow();
        [System.Runtime.InteropServices.DllImport("user32.dll")]
        public static extern bool ShowWindow(System.IntPtr hWnd, int nCmdShow);
'@ -ErrorAction SilentlyContinue
    $consoleHwnd = [CoreWatchBuilder.Win32ConsoleHide]::GetConsoleWindow()
    if ($consoleHwnd -ne [System.IntPtr]::Zero) {
        $null = [CoreWatchBuilder.Win32ConsoleHide]::ShowWindow($consoleHwnd, 0)
    }
} catch {}

$BuildDir = $PSScriptRoot
$ProjectRoot = Split-Path -Parent $BuildDir
$CargoTomlPath = Join-Path $ProjectRoot "Cargo.toml"
$CatalogPath = Join-Path $ProjectRoot "docs\modules-catalog.json"
$BaseIssPath = Join-Path $BuildDir "RustCoreWatch.iss"
$CustomDistRoot = Join-Path $ProjectRoot "dist\custom"

if (-not (Test-Path -LiteralPath $CargoTomlPath)) { throw "Cargo.toml not found at $CargoTomlPath" }
if (-not (Test-Path -LiteralPath $CatalogPath)) { throw "modules-catalog.json not found at $CatalogPath" }
if (-not (Test-Path -LiteralPath $BaseIssPath)) { throw "RustCoreWatch.iss not found at $BaseIssPath" }

# Read UTF-8 explicitly (PowerShell 5.1 defaults Get-Content to Windows-1252 without BOM)
$cargoRaw = [System.IO.File]::ReadAllText($CargoTomlPath, [System.Text.Encoding]::UTF8)
if ($cargoRaw -notmatch '(?m)^version\s*=\s*"([^"]+)"') {
    throw "Could not parse package version from Cargo.toml."
}
$AppVersion = $Matches[1]
$verNums = ($AppVersion -replace '-.*$', '').Split('.')
$major = if ($verNums.Count -ge 1) { [int]$verNums[0] } else { 1 }
$minor = if ($verNums.Count -ge 2) { [int]$verNums[1] } else { 0 }
$patch = if ($verNums.Count -ge 3) { [int]$verNums[2] } else { 0 }
$betaNum = if ($AppVersion -match 'beta\.(\d+)') { [int]$Matches[1] } else { 0 }
$VersionInfo = "$major.$minor.$patch.$betaNum"

$Catalog = ([System.IO.File]::ReadAllText($CatalogPath, [System.Text.Encoding]::UTF8)) | ConvertFrom-Json
$AllModules = @($Catalog.modules)
$AllModuleIds = @($AllModules | ForEach-Object { [string]$_.id })

$CompPathMap = @{
    "netmanager"    = "tabs\top\netmanager"
    "tasksports"    = "tabs\top\tasksports"
    "diagx"         = "tabs\top\diagx"
    "github"        = "tabs\dev\github"
    "jira"          = "tabs\dev\jira"
    "wsl"           = "tabs\dev\wsl"
    "docker"        = "tabs\dev\docker"
    "sshcerts"      = "tabs\dev\sshcerts"
    "homelab"       = "tabs\dev\homelab"
    "alerts"        = "tabs\ops\alerts"
    "snapshots"     = "tabs\ops\snapshots"
    "backupsync"    = "tabs\ops\backupsync"
    "battery"       = "tabs\ops\battery"
    "phonelink"     = "tabs\ops\phonelink"
    "security"      = "tabs\ops\security"
    "creatorstudio" = "tabs\gaming\creatorstudio"
    "gameblackbox"  = "tabs\gaming\gameblackbox"
    "gameprofiles"  = "tabs\gaming\gameprofiles"
    "steamprofile"  = "tabs\gaming\steamprofile"
    "gamepad"       = "tabs\gaming\gamepad"
    "gamingdevices" = "tabs\gaming\gamingdevices"
    "rgbstudio"     = "tabs\gaming\rgbstudio"
    "profiles"      = "tabs\system\profiles"
    "startup"       = "tabs\system\startup"
    "sharing"       = "tabs\system\sharing"
    "apps"          = "tabs\system\apps"
    "diskmap"       = "tabs\system\diskmap"
    "writewatch"    = "tabs\system\writewatch"
    "devices"       = "tabs\system\devices"
    "organizer"     = "tabs\system\organizer"
    "thermal"       = "tabs\system\thermal"
    "boardmap"      = "tabs\system\boardmap"
    "plugins"       = "tabs\system\plugins"
    "winsystem"     = "tabs\system\winsystem"
}

$GroupFolderDefs = @(
    [ordered]@{ Key = "tabs\top";    Desc = "Top-Level Suites" },
    [ordered]@{ Key = "tabs\gaming"; Desc = "Gaming & RGB" },
    [ordered]@{ Key = "tabs\ops";    Desc = "Ops & Guard" },
    [ordered]@{ Key = "tabs\system"; Desc = "System & Hardware" },
    [ordered]@{ Key = "tabs\dev";    Desc = "Dev & Work" }
)

# Shared helper & build engine scriptblock (dot-sourced in both UI thread and background build runspace)
$BuildEngineScript = {
    function Get-PresetModuleIds {
        param([string]$PresetName, [string[]]$FullIds)
        if ([string]::IsNullOrWhiteSpace($PresetName)) { return @($FullIds) }
        switch ($PresetName.ToLowerInvariant()) {
            "minimal"    { return @() }
            "essentials" { return @("netmanager", "tasksports", "diagx", "alerts", "snapshots", "backupsync", "battery", "security", "profiles", "startup", "apps", "diskmap", "organizer", "rgbstudio", "winsystem") }
            "gamer"      { return @("netmanager", "tasksports", "diagx", "steamprofile", "gameprofiles", "gameblackbox", "gamepad", "gamingdevices", "rgbstudio", "thermal", "boardmap", "alerts", "profiles", "apps", "winsystem") }
            "creator"    { return @("creatorstudio", "netmanager", "tasksports", "diagx", "thermal", "rgbstudio", "profiles", "diskmap", "writewatch", "organizer", "backupsync", "alerts", "homelab", "apps", "winsystem") }
            "developer"  { return @("netmanager", "tasksports", "diagx", "github", "jira", "wsl", "docker", "sshcerts", "homelab", "alerts", "backupsync", "profiles", "startup", "apps", "diskmap", "winsystem") }
            "itpro"      { return @("netmanager", "tasksports", "diagx", "homelab", "sshcerts", "alerts", "snapshots", "backupsync", "security", "profiles", "startup", "sharing", "apps", "diskmap", "writewatch", "devices", "thermal", "boardmap", "winsystem") }
            "full"       { return @($FullIds) }
            default      { return @($FullIds) }
        }
    }

    function ConvertTo-StackCode {
        param([string[]]$SelectedIds, [string[]]$FullIds)
        $selectedSet = New-Object System.Collections.Generic.HashSet[string]
        foreach ($id in $SelectedIds) {
            if ($id) { $null = $selectedSet.Add($id) }
        }
        $disabled = @($FullIds | Where-Object { -not $selectedSet.Contains($_) })
        $payloadObj = [ordered]@{ v = 1; disabled = $disabled }
        $json = $payloadObj | ConvertTo-Json -Compress
        $bytes = [System.Text.Encoding]::UTF8.GetBytes($json)
        $b64 = [Convert]::ToBase64String($bytes).Replace('+', '-').Replace('/', '_').TrimEnd('=')
        return "RCW1-$b64"
    }

    function ConvertFrom-StackCode {
        param([string]$Code, [string[]]$FullIds)
        $trimmed = ([string]$Code).Trim()
        if (-not $trimmed.StartsWith("RCW1-")) {
            throw "Invalid Stack Code: must start with 'RCW1-'."
        }
        $b64 = $trimmed.Substring(5).Replace('-', '+').Replace('_', '/')
        switch ($b64.Length % 4) {
            2 { $b64 += "==" }
            3 { $b64 += "=" }
        }
        $bytes = [Convert]::FromBase64String($b64)
        $json = [System.Text.Encoding]::UTF8.GetString($bytes)
        $parsed = $json | ConvertFrom-Json
        if ($null -eq $parsed -or $parsed.v -ne 1 -or $null -eq $parsed.disabled) {
            throw "Unsupported Stack Code payload."
        }
        $disabledSet = New-Object System.Collections.Generic.HashSet[string]
        foreach ($d in $parsed.disabled) {
            if ($d) { $null = $disabledSet.Add([string]$d) }
        }
        return @($FullIds | Where-Object { -not $disabledSet.Contains($_) })
    }

    function Get-SafeTag {
        param([string]$RawTag)
        $clean = ([string]$RawTag).Trim() -replace '[^A-Za-z0-9_-]', '-'
        $clean = ($clean -replace '-{2,}', '-').Trim('-')
        if ([string]::IsNullOrWhiteSpace($clean)) { return "Custom" }
        return $clean
    }

    function Resolve-RcPath {
        $kitsRoot = Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10\bin"
        if (Test-Path -LiteralPath $kitsRoot) {
            $rc = Get-ChildItem -Path $kitsRoot -Recurse -Filter "rc.exe" -ErrorAction SilentlyContinue |
                Where-Object { $_.FullName -like "*\x64\*" } |
                Sort-Object FullName -Descending |
                Select-Object -First 1 -ExpandProperty FullName
            if ($rc) { return $rc }
        }
        $cmd = Get-Command "rc.exe" -ErrorAction SilentlyContinue
        if ($cmd) { return $cmd.Source }
        return $null
    }

    function Format-BuildDuration {
        param([double]$Seconds)
        $s = [Math]::Max(0, [int][Math]::Round($Seconds))
        $ts = [TimeSpan]::FromSeconds($s)
        if ($ts.TotalHours -ge 1) { return ("{0}:{1:D2}:{2:D2}" -f [int]$ts.TotalHours, $ts.Minutes, $ts.Seconds) }
        return ("{0:D2}:{1:D2}" -f [int][Math]::Floor($ts.TotalMinutes), $ts.Seconds)
    }

    function Get-BuilderTimings {
        param([string]$DistRoot)
        $defaults = [ordered]@{ CargoWarmSec = 25.0; CargoColdSec = 135.0; ZipSec = 6.0; IsccSec = 12.0 }
        $path = Join-Path $DistRoot ".builder-timings.json"
        if (Test-Path -LiteralPath $path) {
            try {
                $raw = [System.IO.File]::ReadAllText($path, [System.Text.Encoding]::UTF8) | ConvertFrom-Json
                if ($raw.CargoWarmSec -gt 1) { $defaults.CargoWarmSec = [double]$raw.CargoWarmSec }
                if ($raw.CargoColdSec -gt 5) { $defaults.CargoColdSec = [double]$raw.CargoColdSec }
                if ($raw.ZipSec -gt 0.5)     { $defaults.ZipSec       = [double]$raw.ZipSec }
                if ($raw.IsccSec -gt 1)      { $defaults.IsccSec      = [double]$raw.IsccSec }
            } catch {}
        }
        return $defaults
    }

    function Save-BuilderTimings {
        param([string]$DistRoot, [System.Collections.IDictionary]$Timings)
        try {
            if (-not (Test-Path -LiteralPath $DistRoot)) {
                $null = New-Item -ItemType Directory -Path $DistRoot -Force
            }
            $path = Join-Path $DistRoot ".builder-timings.json"
            ($Timings | ConvertTo-Json -Depth 2) | Set-Content -LiteralPath $path -Encoding UTF8
        } catch {}
    }

    function Set-BuildStage {
        param(
            [hashtable]$ProgressState,
            [string]$Stage,
            [double]$MinPct,
            [double]$MaxPct,
            [double]$EstSec,
            [string]$SubStatus = ""
        )
        if ($null -eq $ProgressState) { return }
        $ProgressState.Stage = $Stage
        $ProgressState.StageStartUtc = [DateTime]::UtcNow
        $ProgressState.StageMinPct = $MinPct
        $ProgressState.StageMaxPct = $MaxPct
        $ProgressState.StageEstSec = [Math]::Max(1.0, $EstSec)
        $ProgressState.SubStepStartUtc = [DateTime]::UtcNow
        $ProgressState.SubIndeterminate = $true
        $ProgressState.SubPercent = 0.0
        $ProgressState.SubProcInfo = ""
        $ProgressState.SubStatus = if ([string]::IsNullOrWhiteSpace($SubStatus)) { $Stage } else { $SubStatus }
        if ($MinPct -gt $ProgressState.Percent) { $ProgressState.Percent = $MinPct }
    }

    function Update-SubStepProcessActivity {
        param(
            [System.Diagnostics.Process]$Proc,
            [string]$Kind,
            [hashtable]$ProgressState,
            [ref]$PrevCpuMs
        )
        if ($null -eq $ProgressState) { return }
        $fmtMem = {
            param([double]$Bytes)
            $mb = $Bytes / 1MB
            if ($mb -ge 1024.0) { return ("{0:N2} GB RAM" -f ($mb / 1024.0)) }
            return ("{0:N0} MB RAM" -f $mb)
        }
        try {
            if ($Kind -eq "cargo") {
                $linkProcs = @()
                try { $linkProcs += [System.Diagnostics.Process]::GetProcessesByName("link") } catch {}
                try { $linkProcs += [System.Diagnostics.Process]::GetProcessesByName("lld-link") } catch {}
                if ($linkProcs.Count -gt 0) {
                    if (-not [bool]$ProgressState.LinkingStarted) {
                        $ProgressState.LinkingStarted = $true
                        $ProgressState.SubStepStartUtc = [DateTime]::UtcNow
                    }
                    $ProgressState.SubStatus = "MSVC link.exe linking RustCoreWatch.exe..."
                    $ProgressState.SubIndeterminate = $true
                    $linkBump = 4.0 + (([double]$ProgressState.StageMaxPct - 4.0) * 0.90)
                    if ($linkBump -gt [double]$ProgressState.Percent) { $ProgressState.Percent = $linkBump }
                    $totMem = 0.0; $totCpu = 0.0
                    foreach ($lp in $linkProcs) {
                        try {
                            $totMem += [double]$lp.WorkingSet64
                            $totCpu += $lp.TotalProcessorTime.TotalMilliseconds
                        } catch {} finally {
                            try { $lp.Dispose() } catch {}
                        }
                    }
                    $cpuDelta = $totCpu - [double]$PrevCpuMs.Value
                    $PrevCpuMs.Value = $totCpu
                    $cpuLabel = if ($cpuDelta -gt 40.0) { "CPU active" } else { "I/O wait" }
                    $ProgressState.SubProcInfo = "link.exe | $cpuLabel | $(& $fmtMem $totMem)"
                    return
                }

                $rProcs = @()
                try { $rProcs = @([System.Diagnostics.Process]::GetProcessesByName("rustc")) } catch {}
                if ($rProcs.Count -gt 0) {
                    $totMem = 0.0; $totCpu = 0.0
                    foreach ($rp in $rProcs) {
                        try {
                            $totMem += [double]$rp.WorkingSet64
                            $totCpu += $rp.TotalProcessorTime.TotalMilliseconds
                        } catch {} finally {
                            try { $rp.Dispose() } catch {}
                        }
                    }
                    $cpuDelta = $totCpu - [double]$PrevCpuMs.Value
                    $PrevCpuMs.Value = $totCpu
                    $cpuLabel = if ($cpuDelta -gt 40.0) { "CPU active" } else { "I/O wait" }
                    $lbl = if ($rProcs.Count -gt 1) { "$($rProcs.Count)x rustc" } else { "rustc.exe" }
                    if ([bool]$ProgressState.CompilingMain) {
                        $ProgressState.SubStatus = "rustc.exe optimizing & ThinLTO codegen (opt-level 3)..."
                        $ProgressState.SubIndeterminate = $true
                    }
                    $ProgressState.SubProcInfo = "$lbl | $cpuLabel | $(& $fmtMem $totMem)"
                    return
                }
            }

            if ($null -ne $Proc -and -not $Proc.HasExited) {
                $Proc.Refresh()
                $totCpu = $Proc.TotalProcessorTime.TotalMilliseconds
                $cpuDelta = $totCpu - [double]$PrevCpuMs.Value
                $PrevCpuMs.Value = $totCpu
                $cpuLabel = if ($cpuDelta -gt 40.0) { "CPU active" } else { "Working" }
                $leaf = try { "$($Proc.ProcessName).exe" } catch { "process" }
                $ProgressState.SubProcInfo = "$leaf | $cpuLabel | $(& $fmtMem ([double]$Proc.WorkingSet64))"
            }
        } catch {}
    }

    function Update-ProcessPathFromRegistry {
        $parts = New-Object System.Collections.Generic.List[string]
        $seen = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
        $sources = @(
            [Environment]::GetEnvironmentVariable("Path", "Machine"),
            [Environment]::GetEnvironmentVariable("Path", "User"),
            (Join-Path $env:USERPROFILE ".cargo\bin"),
            $env:PATH
        )
        $rcPath = Resolve-RcPath
        if ($rcPath) {
            $env:RC = $rcPath
            $rcDir = Split-Path -Parent $rcPath
            if ($rcDir -and $seen.Add($rcDir)) { $parts.Add($rcDir) }
        }
        foreach ($src in $sources) {
            if ([string]::IsNullOrWhiteSpace($src)) { continue }
            foreach ($p in ($src -split ';')) {
                $t = $p.Trim()
                if (-not [string]::IsNullOrWhiteSpace($t) -and $seen.Add($t)) {
                    $parts.Add($t)
                }
            }
        }
        $env:PATH = ($parts -join ';')
    }

    function Resolve-IsccPath {
        $candidates = @(
            "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
            "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
            "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
        )
        foreach ($c in $candidates) {
            if (Test-Path -LiteralPath $c) { return $c }
        }
        $cmd = Get-Command "ISCC.exe" -ErrorAction SilentlyContinue
        if ($cmd) { return $cmd.Source }
        return $null
    }

    function Resolve-CargoPath {
        $cmd = Get-Command "cargo.exe" -ErrorAction SilentlyContinue
        if ($cmd) { return $cmd.Source }
        $fallback = Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"
        if (Test-Path -LiteralPath $fallback) { return $fallback }
        return $null
    }

    function Resolve-RustcPath {
        $cmd = Get-Command "rustc.exe" -ErrorAction SilentlyContinue
        if ($cmd) { return $cmd.Source }
        $fallback = Join-Path $env:USERPROFILE ".cargo\bin\rustc.exe"
        if (Test-Path -LiteralPath $fallback) { return $fallback }
        return $null
    }

    function Resolve-RustupPath {
        $cmd = Get-Command "rustup.exe" -ErrorAction SilentlyContinue
        if ($cmd) { return $cmd.Source }
        $fallback = Join-Path $env:USERPROFILE ".cargo\bin\rustup.exe"
        if (Test-Path -LiteralPath $fallback) { return $fallback }
        return $null
    }

    function Resolve-WingetPath {
        $cmd = Get-Command "winget.exe" -ErrorAction SilentlyContinue
        if ($cmd) { return $cmd.Source }
        $fallback = Join-Path $env:LOCALAPPDATA "Microsoft\WindowsApps\winget.exe"
        if (Test-Path -LiteralPath $fallback) { return $fallback }
        return $null
    }

    function Get-BuilderPrerequisites {
        Update-ProcessPathFromRegistry

        # 1. Rust Compiler (1.85+ required for Rust Edition 2024) + Cargo
        $cargoPath = Resolve-CargoPath
        $rustcPath = Resolve-RustcPath
        $rustupPath = Resolve-RustupPath
        $rustInstalled = $false
        $rustOk = $false
        $rustNeedsUpdate = $false
        $rustVerStr = ""
        if ($cargoPath -and $rustcPath) {
            try {
                $verOut = (& $rustcPath --version 2>$null | Out-String).Trim()
                if ($verOut -match 'rustc\s+(\d+)\.(\d+)\.(\d+)') {
                    $rustInstalled = $true
                    $rMaj = [int]$Matches[1]
                    $rMin = [int]$Matches[2]
                    $rPat = [int]$Matches[3]
                    $rustVerStr = "$rMaj.$rMin.$rPat"
                    if ($rMaj -gt 1 -or ($rMaj -eq 1 -and $rMin -ge 85)) {
                        $rustOk = $true
                    } else {
                        $rustNeedsUpdate = $true
                    }
                }
            } catch {}
        }
        $rustLabel = if ($rustOk) {
            "Ready (v$rustVerStr)"
        } elseif ($rustNeedsUpdate) {
            "Update needed (v$rustVerStr found, 1.85+ required)"
        } elseif ($rustupPath) {
            "Toolchain setup needed"
        } else {
            "Not installed"
        }

        # 2. Microsoft C++ Build Tools (MSVC linker) + Windows 10/11 SDK
        $hasLinker = $false
        $vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
        if (Test-Path -LiteralPath $vswhere) {
            try {
                $vsInstall = (& $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>$null | Select-Object -First 1)
                if (-not [string]::IsNullOrWhiteSpace($vsInstall)) {
                    $hasLinker = $true
                }
            } catch {}
        }
        if (-not $hasLinker) {
            $vcRoots = @(
                (Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio"),
                (Join-Path $env:ProgramFiles "Microsoft Visual Studio")
            )
            foreach ($root in $vcRoots) {
                if (Test-Path -LiteralPath $root) {
                    $foundLink = Get-ChildItem -Path $root -Filter "link.exe" -Recurse -Depth 6 -ErrorAction SilentlyContinue |
                        Where-Object { $_.FullName -match 'VC\\Tools\\MSVC\\.+\\bin\\Hostx64\\x64\\link\.exe$' } |
                        Select-Object -First 1
                    if ($foundLink) {
                        $hasLinker = $true
                        break
                    }
                }
            }
        }

        $hasWindowsSdk = $false
        $sdkLibRoot = Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10\Lib"
        if (Test-Path -LiteralPath $sdkLibRoot) {
            $sdkDir = Get-ChildItem -Path $sdkLibRoot -Directory -ErrorAction SilentlyContinue |
                Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName "um\x64\kernel32.lib") } |
                Select-Object -First 1
            if ($sdkDir) { $hasWindowsSdk = $true }
        }

        $msvcOk = ($hasLinker -and $hasWindowsSdk)
        $msvcLabel = if ($msvcOk) {
            "Ready"
        } elseif ($hasLinker -and -not $hasWindowsSdk) {
            "Windows SDK missing"
        } elseif (-not $hasLinker -and $hasWindowsSdk) {
            "C++ compiler/linker missing"
        } else {
            "Not installed"
        }

        # 3. Inno Setup 6 (6.7+ required for Windows 11 dynamic light/dark PNG artwork)
        $isccPath = Resolve-IsccPath
        $isccOk = $false
        $isccNeedsUpdate = $false
        $isccVerStr = ""
        if ($isccPath) {
            try {
                $isccDir = Split-Path -Parent $isccPath
                $uninsPath = Join-Path $isccDir "unins000.exe"
                if (Test-Path -LiteralPath $uninsPath) {
                    $pv = ((Get-Item -LiteralPath $uninsPath).VersionInfo.ProductVersion).Trim()
                    if ($pv -match '^(\d+)\.(\d+)(?:\.(\d+))?') {
                        $isccVerStr = $Matches[0]
                    }
                }
                if (-not $isccVerStr) {
                    $regPaths = @(
                        "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Inno Setup 6_is1",
                        "HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Inno Setup 6_is1",
                        "HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Inno Setup 6_is1"
                    )
                    foreach ($rp in $regPaths) {
                        if (Test-Path -LiteralPath $rp) {
                            $dv = (Get-ItemProperty -LiteralPath $rp -Name DisplayVersion -ErrorAction SilentlyContinue).DisplayVersion
                            if ($dv -match '^(\d+)\.(\d+)(?:\.(\d+))?') {
                                $isccVerStr = $Matches[0]
                                break
                            }
                        }
                    }
                }
            } catch {}

            if ($isccVerStr -match '^(\d+)\.(\d+)') {
                $iMaj = [int]$Matches[1]
                $iMin = [int]$Matches[2]
                if ($iMaj -gt 6 -or ($iMaj -eq 6 -and $iMin -ge 7)) {
                    $isccOk = $true
                } else {
                    $isccNeedsUpdate = $true
                }
            } else {
                # Portable/custom Inno Setup 6 install without uninstall metadata
                $isccOk = $true
            }
        }
        $isccLabel = if ($isccOk) {
            if ($isccVerStr) { "Ready (v$isccVerStr)" } else { "Ready" }
        } elseif ($isccNeedsUpdate) {
            "Update needed (v$isccVerStr found, 6.7+ required)"
        } else {
            "Not installed"
        }

        $wingetPath = Resolve-WingetPath
        $missing = New-Object System.Collections.Generic.List[string]
        if (-not $rustOk) { $missing.Add("Rust Compiler (1.85+)") }
        if (-not $msvcOk) { $missing.Add("Microsoft C++ Build Tools & Windows SDK") }
        if (-not $isccOk) { $missing.Add("Inno Setup 6") }

        return [pscustomobject]@{
            RustOk          = $rustOk
            RustInstalled   = $rustInstalled
            RustNeedsUpdate = $rustNeedsUpdate
            RustVersion     = $rustVerStr
            RustLabel       = $rustLabel
            CargoPath       = $cargoPath
            RustupPath      = $rustupPath
            MsvcOk          = $msvcOk
            HasLinker       = $hasLinker
            HasWindowsSdk   = $hasWindowsSdk
            MsvcLabel       = $msvcLabel
            IsccOk          = $isccOk
            IsccNeedsUpdate = $isccNeedsUpdate
            IsccPath        = $isccPath
            IsccVersion     = $isccVerStr
            IsccLabel       = $isccLabel
            WingetPath      = $wingetPath
            WingetOk        = [bool]$wingetPath
            AllReady        = ($rustOk -and $msvcOk -and $isccOk)
            MissingNames    = @($missing)
        }
    }

    function Invoke-HiddenProcess {
        param(
            [string]$FilePath,
            [string[]]$Arguments,
            [string]$WorkingDirectory,
            [System.Collections.Concurrent.ConcurrentQueue[string]]$LogQueue,
            [scriptblock]$OnLine = $null,
            [hashtable]$ProgressState = $null,
            [string]$ActivityKind = ""
        )
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = $FilePath
        $psi.Arguments = (($Arguments | ForEach-Object {
            if ($_ -match '\s|"') { '"' + ($_ -replace '"', '\"') + '"' } else { $_ }
        }) -join ' ')
        $psi.WorkingDirectory = $WorkingDirectory
        $psi.UseShellExecute = $false
        $psi.CreateNoWindow = $true
        $psi.RedirectStandardInput = $true
        $psi.RedirectStandardOutput = $true
        $psi.RedirectStandardError = $true

        $proc = New-Object System.Diagnostics.Process
        $proc.StartInfo = $psi

        $tail = New-Object System.Collections.Generic.List[string]
        $firstErrors = New-Object System.Collections.Generic.List[string]
        $cleanLine = {
            param([string]$Raw)
            if ($null -eq $Raw) { return "" }
            # Strip ANSI escape codes and control chars from winget/cargo output
            $s = [regex]::Replace($Raw, '\x1B\[[0-9;?]*[ -/]*[@-~]', '')
            $s = $s.Trim()
            # Ignore pure spinner / progress bar frames from winget
            if ($s -match '^[\-\|\\/\s\u2588\u2591\u2592\u2593\u2500-\u257F]+$' -or $s -match '^\d+(\.\d+)?\s*(KB|MB|GB)\s*/\s*\d+') {
                return ""
            }
            return $s
        }
        $recordLine = {
            param([string]$Text)
            if ([string]::IsNullOrWhiteSpace($Text)) { return }
            $LogQueue.Enqueue($Text)
            if ($null -ne $OnLine) {
                try { & $OnLine $Text } catch {}
            }
            $tail.Add($Text)
            if ($tail.Count -gt 10) { $tail.RemoveAt(0) }
            if ($firstErrors.Count -lt 6 -and $Text -match '(?i)(^error[:\[]|linker .* not found|cannot find|edition2024|not recognized|fatal error)') {
                $firstErrors.Add($Text)
            }
        }
        $prevCpuMs = 0.0
        $pollSw = [System.Diagnostics.Stopwatch]::StartNew()
        try {
            $null = $proc.Start()
            if ($null -ne $ProgressState) {
                try { $ProgressState.ActivePid = $proc.Id } catch {}
            }
            try { $proc.StandardInput.Close() } catch {}

            $outTask = $proc.StandardOutput.ReadLineAsync()
            $errTask = $proc.StandardError.ReadLineAsync()
            $outDone = $false
            $errDone = $false

            while (-not ($outDone -and $errDone)) {
                $progressed = $false
                if (-not $outDone -and $outTask.IsCompleted) {
                    $line = $outTask.GetAwaiter().GetResult()
                    if ($null -eq $line) {
                        $outDone = $true
                    } else {
                        & $recordLine (& $cleanLine $line)
                        $outTask = $proc.StandardOutput.ReadLineAsync()
                    }
                    $progressed = $true
                }
                if (-not $errDone -and $errTask.IsCompleted) {
                    $line = $errTask.GetAwaiter().GetResult()
                    if ($null -eq $line) {
                        $errDone = $true
                    } else {
                        & $recordLine (& $cleanLine $line)
                        $errTask = $proc.StandardError.ReadLineAsync()
                    }
                    $progressed = $true
                }
                if ($null -ne $ProgressState -and $pollSw.ElapsedMilliseconds -ge 1000) {
                    $pollSw.Restart()
                    Update-SubStepProcessActivity -Proc $proc -Kind $ActivityKind -ProgressState $ProgressState -PrevCpuMs ([ref]$prevCpuMs)
                }
                if (-not $progressed) {
                    Start-Sleep -Milliseconds 30
                }
            }

            $proc.WaitForExit()
            return [pscustomobject]@{
                ExitCode    = $proc.ExitCode
                Tail        = @($tail)
                FirstErrors = @($firstErrors)
            }
        } finally {
            if ($null -ne $ProgressState) {
                try { $ProgressState.ActivePid = 0 } catch {}
            }
            $proc.Dispose()
        }
    }

    function Invoke-InstallPrerequisites {
        param(
            [string]$WorkingDirectory,
            [System.Collections.Concurrent.ConcurrentQueue[string]]$LogQueue,
            [hashtable]$ProgressState = $null
        )
        $Log = { param($m) $LogQueue.Enqueue($m) }
        $prereq = Get-BuilderPrerequisites
        if ($prereq.AllReady) {
            & $Log "All required build tools are already installed and ready."
            if ($null -ne $ProgressState) { $ProgressState.Percent = 100; $ProgressState.Stage = "All requirements ready!" }
            return $prereq
        }

        if (-not $prereq.WingetOk) {
            throw "Windows Package Manager (winget) was not found on this PC. Please install 'App Installer' from the Microsoft Store first, then click Re-check."
        }
        $winget = $prereq.WingetPath
        & $Log "Installing missing build tools: $($prereq.MissingNames -join ', ')..."

        # Step 1: Rust Compiler (1.85+)
        Set-BuildStage -ProgressState $ProgressState -Stage "[1/3] Checking / installing Rust Compiler..." -MinPct 5 -MaxPct 30 -EstSec 60
        if (-not $prereq.RustOk) {
            $rustup = Resolve-RustupPath
            if (-not $rustup) {
                & $Log "[1/3] Installing Rust installer (Rustlang.Rustup) via Windows Package Manager..."
                $rRes = Invoke-HiddenProcess -FilePath $winget -Arguments @(
                    "install", "--id", "Rustlang.Rustup", "-e", "--source", "winget",
                    "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity"
                ) -WorkingDirectory $WorkingDirectory -LogQueue $LogQueue -ProgressState $ProgressState -ActivityKind "install"
                if ($rRes.ExitCode -ne 0 -and $rRes.ExitCode -ne -1978335189) {
                    & $Log "Rustup install exited with code $($rRes.ExitCode). Checking if rustup is available..."
                }
                Update-ProcessPathFromRegistry
                $rustup = Resolve-RustupPath
            }
            if ($rustup) {
                & $Log "Configuring stable Rust compiler (x86_64-pc-windows-msvc)..."
                $tRes = Invoke-HiddenProcess -FilePath $rustup -Arguments @("toolchain", "install", "stable-x86_64-pc-windows-msvc") -WorkingDirectory $WorkingDirectory -LogQueue $LogQueue -ProgressState $ProgressState -ActivityKind "install"
                $null = Invoke-HiddenProcess -FilePath $rustup -Arguments @("default", "stable-x86_64-pc-windows-msvc") -WorkingDirectory $WorkingDirectory -LogQueue $LogQueue -ProgressState $ProgressState -ActivityKind "install"
                if ($tRes.ExitCode -ne 0) {
                    & $Log "Warning: rustup toolchain setup returned exit code $($tRes.ExitCode)."
                }
            } else {
                & $Log "Warning: rustup.exe was not found after installation."
            }
        } else {
            & $Log "[1/3] Rust Compiler already ready (v$($prereq.RustVersion))."
        }

        # Step 2: Microsoft C++ Build Tools & Windows SDK
        Set-BuildStage -ProgressState $ProgressState -Stage "[2/3] Checking / installing C++ Build Tools & Windows SDK..." -MinPct 30 -MaxPct 80 -EstSec 240
        if (-not $prereq.MsvcOk) {
            & $Log "[2/3] Installing Microsoft C++ Build Tools & Windows SDK (this may take 3-8 minutes; accept the Windows permission prompt if shown)..."
            $vcArgs = @(
                "install", "--id", "Microsoft.VisualStudio.2022.BuildTools", "-e", "--source", "winget",
                "--force", "--accept-package-agreements", "--accept-source-agreements",
                "--override", "--wait --passive --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
            )
            $vcRes = Invoke-HiddenProcess -FilePath $winget -Arguments $vcArgs -WorkingDirectory $WorkingDirectory -LogQueue $LogQueue -ProgressState $ProgressState -ActivityKind "install"
            if ($vcRes.ExitCode -ne 0 -and $vcRes.ExitCode -ne 3010 -and $vcRes.ExitCode -ne -1978335189) {
                & $Log "Microsoft C++ Build Tools installer returned exit code $($vcRes.ExitCode)."
            } elseif ($vcRes.ExitCode -eq 3010) {
                & $Log "Microsoft C++ Build Tools installed (Windows noted a restart may be helpful if anything does not detect immediately)."
            }
        } else {
            & $Log "[2/3] Microsoft C++ Build Tools & Windows SDK already ready."
        }

        # Step 3: Inno Setup 6
        Set-BuildStage -ProgressState $ProgressState -Stage "[3/3] Checking / installing Inno Setup 6..." -MinPct 80 -MaxPct 98 -EstSec 30
        if (-not $prereq.IsccOk) {
            & $Log "[3/3] Installing Inno Setup 6 (JRSoftware.InnoSetup)..."
            $isccArgs = @(
                "install", "--id", "JRSoftware.InnoSetup", "-e", "--source", "winget",
                "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity"
            )
            if ($prereq.IsccNeedsUpdate) { $isccArgs += "--force" }
            $iRes = Invoke-HiddenProcess -FilePath $winget -Arguments $isccArgs -WorkingDirectory $WorkingDirectory -LogQueue $LogQueue -ProgressState $ProgressState -ActivityKind "install"
            if ($iRes.ExitCode -ne 0 -and $iRes.ExitCode -ne -1978335189) {
                & $Log "Inno Setup 6 install exited with code $($iRes.ExitCode)."
            }
        } else {
            & $Log "[3/3] Inno Setup 6 already ready."
        }

        Update-ProcessPathFromRegistry
        $after = Get-BuilderPrerequisites
        if ($after.AllReady) {
            & $Log "All required build tools are now installed and ready!"
            if ($null -ne $ProgressState) { $ProgressState.Percent = 100; $ProgressState.Stage = "All requirements installed!" }
        } else {
            & $Log "Still missing after setup: $($after.MissingNames -join ', '). If a tool just finished installing, try restarting this window or restarting Windows."
            if ($null -ne $ProgressState) { $ProgressState.Percent = 100; $ProgressState.Stage = "Setup finished (review missing items)" }
        }
        return $after
    }

    function Ensure-WizardArtwork {
        param(
            [hashtable]$Ctx,
            [System.Collections.Concurrent.ConcurrentQueue[string]]$LogQueue
        )
        $sideDark  = Join-Path $Ctx.BuildDir "wizard-side-dark.png"
        $sideLight = Join-Path $Ctx.BuildDir "wizard-side-light.png"
        $headDark  = Join-Path $Ctx.BuildDir "wizard-header-dark.png"
        $headLight = Join-Path $Ctx.BuildDir "wizard-header-light.png"

        $allExist = (Test-Path -LiteralPath $sideDark) -and (Test-Path -LiteralPath $sideLight) -and `
                    (Test-Path -LiteralPath $headDark) -and (Test-Path -LiteralPath $headLight)
        if ($allExist) { return }

        $sourcePng = Join-Path $Ctx.ProjectRoot "images\Icon.png"
        if (-not (Test-Path -LiteralPath $sourcePng)) {
            $sourcePng = Join-Path $Ctx.ProjectRoot "icons\icon.png"
        }
        if (-not (Test-Path -LiteralPath $sourcePng)) {
            throw "Missing source icon for installer artwork: expected images\Icon.png"
        }

        $LogQueue.Enqueue("Generating Light & Dark installer artwork PNGs (first-time setup on this PC)...")
        Add-Type -AssemblyName System.Drawing

        $renderSide = {
            param([string]$OutPath, [string]$IconPath, [string]$VersionText, [bool]$DarkMode)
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

                $accentA = [System.Drawing.Color]::FromArgb(255, 56, 189, 248)
                $accentB = [System.Drawing.Color]::FromArgb(255, 59, 130, 246)
                $topBarRect = New-Object System.Drawing.Rectangle(0, 0, $w, 6)
                $topGrad = New-Object System.Drawing.Drawing2D.LinearGradientBrush($topBarRect, $accentA, $accentB, 0.0)
                $g.FillRectangle($topGrad, $topBarRect)
                $topGrad.Dispose()

                $gp = New-Object System.Drawing.Drawing2D.GraphicsPath
                $gp.AddEllipse(44, 52, 240, 240)
                $glow = New-Object System.Drawing.Drawing2D.PathGradientBrush($gp)
                $glow.CenterColor = if ($DarkMode) { [System.Drawing.Color]::FromArgb(72, 56, 189, 248) } else { [System.Drawing.Color]::FromArgb(55, 49, 130, 206) }
                $glow.SurroundColors = @([System.Drawing.Color]::FromArgb(0, 56, 189, 248))
                $g.FillEllipse($glow, 44, 52, 240, 240)
                $glow.Dispose()
                $gp.Dispose()

                $iconImg = [System.Drawing.Image]::FromFile($IconPath)
                try { $g.DrawImage($iconImg, 94, 96, 140, 140) } finally { $iconImg.Dispose() }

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

                $fFoot = New-Object System.Drawing.Font("Segoe UI", 8.5, [System.Drawing.FontStyle]::Regular)
                $g.DrawString("Windows 10 / 11 (x64)", $fFoot, $bSub, [System.Drawing.RectangleF]::new(12, ($h - 42), ($w - 24), 22), $sfCenter)
                $fFoot.Dispose(); $bSub.Dispose(); $sfCenter.Dispose()

                $bmp.Save($OutPath, [System.Drawing.Imaging.ImageFormat]::Png)
            } finally {
                $g.Dispose()
                $bmp.Dispose()
            }
        }

        $renderSmall = {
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
                } finally { $iconImg.Dispose() }
                $bmp.Save($OutPath, [System.Drawing.Imaging.ImageFormat]::Png)
            } finally {
                $g.Dispose()
                $bmp.Dispose()
            }
        }

        if (-not (Test-Path -LiteralPath $sideDark))  { & $renderSide  $sideDark  $sourcePng $Ctx.AppVersion $true }
        if (-not (Test-Path -LiteralPath $sideLight)) { & $renderSide  $sideLight $sourcePng $Ctx.AppVersion $false }
        if (-not (Test-Path -LiteralPath $headDark))  { & $renderSmall $headDark  $sourcePng $true }
        if (-not (Test-Path -LiteralPath $headLight)) { & $renderSmall $headLight $sourcePng $false }
    }

    function New-CustomIssScript {
        param(
            [hashtable]$Ctx,
            [string]$OutputIssFile,
            [string]$SafeTag,
            [string]$BuildMode,
            [string[]]$SelectedIds,
            [bool]$WithFleetAgent,
            [bool]$WithSensors,
            [bool]$AdminDefault
        )

        $raw = [System.IO.File]::ReadAllText($Ctx.BaseIssPath, [System.Text.Encoding]::UTF8)
        $selectedSet = New-Object System.Collections.Generic.HashSet[string]
        foreach ($id in $SelectedIds) {
            if ($Ctx.AllModuleIds -contains $id) { $null = $selectedSet.Add($id) }
        }
        $count = $selectedSet.Count

        $iconPath = Join-Path $Ctx.ProjectRoot "icons\icon.ico"
        $sideLight = Join-Path $Ctx.BuildDir "wizard-side-light.png"
        $sideDark  = Join-Path $Ctx.BuildDir "wizard-side-dark.png"
        $headLight = Join-Path $Ctx.BuildDir "wizard-header-light.png"
        $headDark  = Join-Path $Ctx.BuildDir "wizard-header-dark.png"

        $raw = [regex]::Replace($raw, '(?m)^OutputDir=.*$', "OutputDir=$($Ctx.CustomDistRoot)")
        $raw = [regex]::Replace($raw, '(?m)^OutputBaseFilename=.*$', "OutputBaseFilename=RustCoreWatch-{#MyAppVersion}-$SafeTag-Setup")
        $raw = [regex]::Replace($raw, '(?m)^SetupIconFile=.*$', "SetupIconFile=$iconPath")
        $raw = [regex]::Replace($raw, '(?m)^WizardImageFile=.*$', "WizardImageFile=$sideLight")
        $raw = [regex]::Replace($raw, '(?m)^WizardImageFileDynamicDark=.*$', "WizardImageFileDynamicDark=$sideDark")
        $raw = [regex]::Replace($raw, '(?m)^WizardSmallImageFile=.*$', "WizardSmallImageFile=$headLight")
        $raw = [regex]::Replace($raw, '(?m)^WizardSmallImageFileDynamicDark=.*$', "WizardSmallImageFileDynamicDark=$headDark")

        $modeDesc = if ($BuildMode -eq "baked") { "Custom Installer" } else { "Custom Preset" }
        $raw = [regex]::Replace(
            $raw,
            '(?m)^SelectComponentsDesc=.*$',
            "SelectComponentsDesc=$modeDesc ($SafeTag) - $count module(s) selected."
        )

        if ($AdminDefault) {
            $raw = $raw -replace '(Name: "priv_user";[^\r\n]*Flags: exclusive)(?! unchecked)', '$1 unchecked'
            $raw = $raw -replace '(Name: "priv_admin";[^\r\n]*Flags: exclusive) unchecked', '$1'
        }

        if ($BuildMode -eq "baked") {
            $typesBlock = "[Types]`r`n" +
                "Name: `"custom_baked`"; Description: `"$SafeTag Selection ($count Module(s))`"`r`n" +
                "Name: `"custom`"; Description: `"Choose Modules Manually`"; Flags: iscustom`r`n`r`n"
            $raw = [regex]::Replace($raw, '(?s)\[Types\].*?(?=\[Components\])', $typesBlock)

            $compLines = New-Object System.Collections.Generic.List[string]
            $compLines.Add("[Components]")
            $compLines.Add("Name: `"core`"; Description: `"RustCoreWatch Core Engine & Live Telemetry Dashboard (Required)`"; Types: custom_baked custom; Flags: fixed")
            $compLines.Add("")
            if ($count -gt 0) {
                $compLines.Add("Name: `"tabs`"; Description: `"Selected Feature Tabs & Modules ($count)`"; Types: custom_baked")
                foreach ($grp in $Ctx.GroupFolderDefs) {
                    $grpMods = @($Ctx.AllModules | Where-Object {
                        $selectedSet.Contains([string]$_.id) -and
                        $Ctx.CompPathMap.ContainsKey([string]$_.id) -and
                        $Ctx.CompPathMap[[string]$_.id].StartsWith($grp.Key + "\")
                    })
                    if ($grpMods.Count -gt 0) {
                        $compLines.Add("Name: `"$($grp.Key)`"; Description: `"$($grp.Desc)`"; Types: custom_baked")
                        foreach ($m in $grpMods) {
                            $cPath = $Ctx.CompPathMap[[string]$m.id]
                            $cDesc = ([string]$m.name).Replace('"', "'")
                            $compLines.Add("Name: `"$cPath`"; Description: `"$cDesc`"; Types: custom_baked")
                        }
                    }
                }
                $compLines.Add("")
            }
            if ($WithFleetAgent -or $WithSensors) {
                $compLines.Add("Name: `"extras`"; Description: `"Optional Hardware Sensors & Companion Tools`"; Types: custom_baked")
                if ($WithSensors) {
                    $compLines.Add("#ifdef HasSensors")
                    $compLines.Add("Name: `"extras\sensors`"; Description: `"Full Hardware Sensor & Fan Control Helper (Legacy LibreHardwareMonitor)`"; Types: custom_baked")
                    $compLines.Add("#endif")
                }
                if ($WithFleetAgent) {
                    $compLines.Add("#ifdef HasFleetAgent")
                    $compLines.Add("Name: `"extras\agent`"; Description: `"CoreWatch Remote Fleet Companion Agent (corewatch-agent.exe)`"; Types: custom_baked")
                    $compLines.Add("#endif")
                }
                $compLines.Add("")
            }
            $compBlock = ($compLines -join "`r`n") + "`r`n"
            $raw = [regex]::Replace($raw, '(?s)\[Components\].*?(?=\[Tasks\])', $compBlock)

            $appendLines = New-Object System.Collections.Generic.List[string]
            foreach ($m in $Ctx.AllModules) {
                $id = [string]$m.id
                if ($selectedSet.Contains($id) -and $Ctx.CompPathMap.ContainsKey($id)) {
                    $cPath = $Ctx.CompPathMap[$id]
                    $appendLines.Add("    AppendModuleIfSelected('$cPath', '$id', ModList, NotFirst);")
                    if ($id -eq "apps") {
                        $appendLines.Add("    AppendModuleIfSelected('$cPath', 'updates', ModList, NotFirst);")
                        $appendLines.Add("    AppendModuleIfSelected('$cPath', 'appstore', ModList, NotFirst);")
                    }
                }
            }
            $appendBlock = if ($appendLines.Count -gt 0) { ($appendLines -join "`r`n") } else { "    { Core-only build: no optional modules selected }" }
            $raw = [regex]::Replace(
                $raw,
                '(?s)(    NotFirst := False;\r?\n).*?(?=\r?\n    if not WizardIsComponentSelected\(''extras\\sensors''\))',
                "`$1$appendBlock`r`n"
            )
        } else {
            $raw = [regex]::Replace(
                $raw,
                '(\[Types\]\r?\n)',
                "`$1Name: `"custom_preset`"; Description: `"$SafeTag Custom Preset ($count Pre-Selected Module(s))`"`r`n"
            )
            $raw = [regex]::Replace(
                $raw,
                '(Name: "(?:core|tabs|tabs\\top|tabs\\dev|tabs\\ops|tabs\\gaming|tabs\\system|extras|extras\\agent)";[^\r\n]*Types: )',
                '$1custom_preset '
            )
            foreach ($id in $selectedSet) {
                if ($Ctx.CompPathMap.ContainsKey($id)) {
                    $escaped = [regex]::Escape($Ctx.CompPathMap[$id])
                    $raw = [regex]::Replace(
                        $raw,
                        "(Name: `"$escaped`";[^\r\n]*Types: )",
                        '$1custom_preset '
                    )
                }
            }
        }

        [System.IO.File]::WriteAllText($OutputIssFile, $raw, [System.Text.UTF8Encoding]::new($false))
    }

    function Invoke-CustomBuild {
        param(
            [hashtable]$Ctx,
            [string[]]$SelectedIds,
            [string]$BuildMode,
            [string]$RawTag,
            [bool]$WithFleetAgent,
            [bool]$WithSensors,
            [bool]$WithPawnIo,
            [bool]$WithPortableZip,
            [bool]$AdminDefault,
            [System.Collections.Concurrent.ConcurrentQueue[string]]$LogQueue,
            [hashtable]$ProgressState = $null
        )

        $Log = { param($m) $LogQueue.Enqueue($m) }
        Update-ProcessPathFromRegistry
        $prereq = Get-BuilderPrerequisites
        if (-not $prereq.AllReady) {
            $missingBullets = ($prereq.MissingNames | ForEach-Object { "  - $_" }) -join "`n"
            throw "This PC is missing required build tools:`n$missingBullets`n`nClick 'Install Missing Requirements' in the right panel to install them automatically, then try building again."
        }

        $timings = Get-BuilderTimings $Ctx.CustomDistRoot
        $releaseExe = Join-Path $Ctx.ProjectRoot "target\release\RustCoreWatch.exe"
        $agentExe   = Join-Path $Ctx.ProjectRoot "target\release\corewatch-agent.exe"
        $isWarm = (Test-Path -LiteralPath $releaseExe)
        $cargoEst = if ($isWarm) { [double]$timings.CargoWarmSec } else { [double]$timings.CargoColdSec }
        $zipEst   = if ($WithPortableZip) { [double]$timings.ZipSec } else { 0.0 }
        $isccEst  = [double]$timings.IsccSec
        $stageEst = 4.0
        $totalEst = $cargoEst + $stageEst + $zipEst + $isccEst + 2.0

        if ($null -ne $ProgressState) {
            $ProgressState.TotalEstSec = $totalEst
            $ProgressState.CratesCompiled = 0
        }
        $cargoMax = if ($WithPortableZip) { 70.0 } else { 74.0 }
        $stageMax = if ($WithPortableZip) { 76.0 } else { 80.0 }
        $zipMax   = if ($WithPortableZip) { 84.0 } else { 80.0 }

        Set-BuildStage -ProgressState $ProgressState -Stage "Preparing custom build configuration..." -MinPct 1 -MaxPct 4 -EstSec 2

        $safeTag = Get-SafeTag $RawTag
        $selectedOrdered = @($Ctx.AllModuleIds | Where-Object { $SelectedIds -contains $_ })
        $stackCode = ConvertTo-StackCode $selectedOrdered $Ctx.AllModuleIds

        if (-not (Test-Path -LiteralPath $Ctx.CustomDistRoot)) {
            $null = New-Item -ItemType Directory -Path $Ctx.CustomDistRoot -Force
        }

        $stageDir = Join-Path $Ctx.CustomDistRoot "RustCoreWatch-$($Ctx.AppVersion)-$safeTag"
        $issOut   = Join-Path $Ctx.CustomDistRoot "RustCoreWatch-$($Ctx.AppVersion)-$safeTag.iss"
        $setupOut = Join-Path $Ctx.CustomDistRoot "RustCoreWatch-$($Ctx.AppVersion)-$safeTag-Setup.exe"
        $zipOut   = Join-Path $Ctx.CustomDistRoot "RustCoreWatch-$($Ctx.AppVersion)-$safeTag-Portable.zip"
        $sumsOut  = Join-Path $Ctx.CustomDistRoot "SHA256SUMS.txt"

        & $Log "Preparing custom build '$safeTag' (Mode: $BuildMode, Modules: $($selectedOrdered.Count)/$($Ctx.AllModuleIds.Count))..."
        & $Log "Stack Code: $stackCode"

        $cargoExe = $prereq.CargoPath
        $cargoArgs = @("build", "--release", "--locked", "--bin", "RustCoreWatch")
        if ($WithFleetAgent) {
            $cargoArgs += @("--features", "fleet-agent", "--bin", "corewatch-agent")
        }
        Set-BuildStage -ProgressState $ProgressState -Stage "Compiling release binary (cargo build)..." -MinPct 4 -MaxPct $cargoMax -EstSec $cargoEst -SubStatus "Starting cargo build --release..."
        $cargoSw = [System.Diagnostics.Stopwatch]::StartNew()
        $cargoOnLine = {
            param([string]$line)
            if ($null -eq $ProgressState) { return }
            if ($line -match '^\s*Compiling\s+([^\s]+)') {
                $crate = $Matches[1]
                $ProgressState.CratesCompiled = [int]$ProgressState.CratesCompiled + 1
                if ($crate -eq 'corewatch-rust') {
                    $ProgressState.CompilingMain = $true
                    $ProgressState.LinkingStarted = $false
                    $ProgressState.SubStepStartUtc = [DateTime]::UtcNow
                    $ProgressState.Stage = "Compiling & linking RustCoreWatch.exe..."
                    $ProgressState.SubStatus = "rustc.exe optimizing & ThinLTO codegen (opt-level 3)..."
                    $ProgressState.SubIndeterminate = $true
                    $bump = 4.0 + (($cargoMax - 4.0) * 0.72)
                    if ($bump -gt $ProgressState.Percent) { $ProgressState.Percent = $bump }
                } else {
                    $ProgressState.Stage = "Compiling $crate ($($ProgressState.CratesCompiled) crate(s))..."
                    $ProgressState.SubStatus = "Compiling crate #$($ProgressState.CratesCompiled): $crate"
                    $ProgressState.SubIndeterminate = $false
                    $ProgressState.SubPercent = [Math]::Min(95.0, ($ProgressState.CratesCompiled / 320.0) * 100.0)
                }
            } elseif ($line -match '^\s*Finished\b') {
                $ProgressState.Stage = "Release binary compiled."
                $ProgressState.SubStatus = "Release binary ready."
                $ProgressState.SubIndeterminate = $false
                $ProgressState.SubPercent = 100.0
                $ProgressState.Percent = $cargoMax
            }
        }
        & $Log "Running: $cargoExe $($cargoArgs -join ' ')"
        $cargoRes = Invoke-HiddenProcess -FilePath $cargoExe -Arguments $cargoArgs -WorkingDirectory $Ctx.ProjectRoot -LogQueue $LogQueue -OnLine $cargoOnLine -ProgressState $ProgressState -ActivityKind "cargo"
        $cargoSw.Stop()
        if ($cargoRes.ExitCode -ne 0) {
            $lines = New-Object System.Collections.Generic.List[string]
            foreach ($e in $cargoRes.FirstErrors) { $lines.Add($e) }
            if ($lines.Count -eq 0) {
                foreach ($t in $cargoRes.Tail) { $lines.Add($t) }
            }
            $joined = $lines -join "`n"
            $hint = ""
            if ($joined -match 'link\.exe|linker') {
                $hint = "`n`nHint: The Microsoft C++ linker (link.exe) was not found. Click 'Install Missing Requirements' to install Microsoft C++ Build Tools & Windows SDK."
            }
            $detail = if ($lines.Count -gt 0) { "`n`n$joined" } else { "" }
            throw "Build failed (cargo exit code $($cargoRes.ExitCode))$detail$hint"
        }
        if (-not (Test-Path -LiteralPath $releaseExe)) {
            throw "Release binary not found at $releaseExe"
        }
        if ($cargoSw.Elapsed.TotalSeconds -gt 2) {
            if ($isWarm) {
                $timings.CargoWarmSec = [Math]::Round(($timings.CargoWarmSec * 0.6) + ($cargoSw.Elapsed.TotalSeconds * 0.4), 1)
            } else {
                $timings.CargoColdSec = [Math]::Round(($timings.CargoColdSec * 0.6) + ($cargoSw.Elapsed.TotalSeconds * 0.4), 1)
            }
        }

        Set-BuildStage -ProgressState $ProgressState -Stage "Staging files, artwork & Inno Setup script..." -MinPct $cargoMax -MaxPct $stageMax -EstSec $stageEst

        if (Test-Path -LiteralPath $stageDir) {
            Remove-Item -LiteralPath $stageDir -Recurse -Force
        }
        $null = New-Item -ItemType Directory -Path $stageDir -Force

        Copy-Item -LiteralPath $releaseExe -Destination (Join-Path $stageDir "RustCoreWatch.exe") -Force
        if ($WithFleetAgent -and (Test-Path -LiteralPath $agentExe)) {
            Copy-Item -LiteralPath $agentExe -Destination (Join-Path $stageDir "corewatch-agent.exe") -Force
        }

        $hasSensorsStaged = $false
        if ($WithSensors) {
            $sensorsSrc = Join-Path $Ctx.ProjectRoot "target\release\sensors"
            if (Test-Path -LiteralPath $sensorsSrc) {
                Copy-Item -LiteralPath $sensorsSrc -Destination (Join-Path $stageDir "sensors") -Recurse -Force
                $hasSensorsStaged = $true
            } else {
                & $Log "Note: target\release\sensors not found; skipping Legacy Sensor Helper."
            }
        }

        if ($WithPawnIo) {
            $pawnioSrc = Join-Path $Ctx.ProjectRoot "assets\pawnio"
            if (Test-Path -LiteralPath $pawnioSrc) {
                Copy-Item -LiteralPath $pawnioSrc -Destination (Join-Path $stageDir "pawnio") -Recurse -Force
            }
        }

        $installedList = New-Object System.Collections.Generic.List[string]
        foreach ($id in $selectedOrdered) {
            $installedList.Add($id)
            if ($id -eq "apps") {
                $installedList.Add("updates")
                $installedList.Add("appstore")
            }
        }

        $installedManifest = [ordered]@{
            schemaVersion    = 2
            version          = $Ctx.AppVersion
            installType      = if ($BuildMode -eq "baked") { "custom_baked" } else { "custom_preset" }
            customTag        = $safeTag
            stackCode        = $stackCode
            installedModules = @($installedList)
        }
        ($installedManifest | ConvertTo-Json -Depth 4) + "`n" | Set-Content -LiteralPath (Join-Path $stageDir "installed-modules.json") -Encoding UTF8

        $customManifest = [ordered]@{
            product           = "RustCoreWatch"
            version           = $Ctx.AppVersion
            tag               = $safeTag
            mode              = $BuildMode
            stackCode         = $stackCode
            moduleCount       = $selectedOrdered.Count
            selectedModules   = $selectedOrdered
            includeFleetAgent = $WithFleetAgent
            includeSensors    = $hasSensorsStaged
            includePawnIo     = $WithPawnIo
            defaultAdmin      = $AdminDefault
            builtUtc          = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
        }
        ($customManifest | ConvertTo-Json -Depth 4) + "`n" | Set-Content -LiteralPath (Join-Path $stageDir "custom-build-manifest.json") -Encoding UTF8

        $buildInfo = [ordered]@{
            product   = "RustCoreWatch"
            version   = $Ctx.AppVersion
            customTag = $safeTag
            builtUtc  = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
            pureRust  = $true
            agent     = ($WithFleetAgent -and (Test-Path -LiteralPath (Join-Path $stageDir "corewatch-agent.exe")))
            arch      = "x64"
        }
        ($buildInfo | ConvertTo-Json -Depth 3) + "`n" | Set-Content -LiteralPath (Join-Path $stageDir "build-info.json") -Encoding UTF8

        "RustCoreWatch v$($Ctx.AppVersion) ($safeTag Custom Build)`r`nStack Code: $stackCode`r`nSelected Modules ($($selectedOrdered.Count)): $($selectedOrdered -join ', ')`r`n" |
            Set-Content -LiteralPath (Join-Path $stageDir "README.txt") -Encoding UTF8

        Ensure-WizardArtwork -Ctx $Ctx -LogQueue $LogQueue

        & $Log "Generating custom Inno Setup script: $issOut"
        New-CustomIssScript `
            -Ctx $Ctx `
            -OutputIssFile $issOut `
            -SafeTag $safeTag `
            -BuildMode $BuildMode `
            -SelectedIds $selectedOrdered `
            -WithFleetAgent ($WithFleetAgent -and (Test-Path -LiteralPath (Join-Path $stageDir "corewatch-agent.exe"))) `
            -WithSensors $hasSensorsStaged `
            -AdminDefault $AdminDefault

        $artifacts = New-Object System.Collections.Generic.List[string]
        if ($WithPortableZip) {
            Set-BuildStage -ProgressState $ProgressState -Stage "Packaging Portable .zip archive..." -MinPct $stageMax -MaxPct $zipMax -EstSec $timings.ZipSec
            $zipSw = [System.Diagnostics.Stopwatch]::StartNew()
            & $Log "Packaging Portable ZIP: $zipOut"
            if (Test-Path -LiteralPath $zipOut) { Remove-Item -LiteralPath $zipOut -Force }
            Compress-Archive -Path (Join-Path $stageDir "*") -DestinationPath $zipOut -CompressionLevel Optimal -Force
            $zipSw.Stop()
            if ($zipSw.Elapsed.TotalSeconds -gt 0.5) {
                $timings.ZipSec = [Math]::Round(($timings.ZipSec * 0.6) + ($zipSw.Elapsed.TotalSeconds * 0.4), 1)
            }
            $artifacts.Add($zipOut)
        }

        $iscc = Resolve-IsccPath
        if (-not $iscc) {
            throw "Inno Setup 6 (ISCC.exe) was not found. Install it via: winget install JRSoftware.InnoSetup"
        }

        Set-BuildStage -ProgressState $ProgressState -Stage "Compiling Inno Setup installer (LZMA2)..." -MinPct $zipMax -MaxPct 96 -EstSec $isccEst -SubStatus "Compiling installer script..."
        $isccSw = [System.Diagnostics.Stopwatch]::StartNew()
        $isccOnLine = {
            param([string]$line)
            if ($null -eq $ProgressState) { return }
            if ($line -match '^\s*Compressing\s+(.+)$') {
                $leaf = Split-Path -Leaf ($Matches[1].Trim())
                $ProgressState.Stage = "Compressing installer: $leaf"
                $ProgressState.SubStatus = "Compressing: $leaf"
                $ProgressState.SubIndeterminate = $true
            } elseif ($line -match 'Successful compile') {
                $ProgressState.Stage = "Installer compiled."
                $ProgressState.SubStatus = "Installer compiled."
                $ProgressState.SubIndeterminate = $false
                $ProgressState.SubPercent = 100.0
                $ProgressState.Percent = 96
            }
        }
        & $Log "Compiling installer with Inno Setup ($iscc)..."
        $setupArgs = @(
            "/DMyAppVersion=$($Ctx.AppVersion)",
            "/DMyVersionInfo=$($Ctx.VersionInfo)",
            "/DStageDir=$stageDir"
        )
        if ($WithFleetAgent -and (Test-Path -LiteralPath (Join-Path $stageDir "corewatch-agent.exe"))) {
            $setupArgs += "/DHasFleetAgent"
        }
        if ($hasSensorsStaged) {
            $setupArgs += "/DHasSensors"
        }
        $setupArgs += $issOut

        $isccRes = Invoke-HiddenProcess -FilePath $iscc -Arguments $setupArgs -WorkingDirectory $Ctx.BuildDir -LogQueue $LogQueue -OnLine $isccOnLine -ProgressState $ProgressState -ActivityKind "iscc"
        $isccSw.Stop()
        if ($isccRes.ExitCode -ne 0) {
            $errLines = New-Object System.Collections.Generic.List[string]
            foreach ($e in $isccRes.FirstErrors) { $errLines.Add($e) }
            foreach ($t in $isccRes.Tail) {
                if (-not $errLines.Contains($t)) { $errLines.Add($t) }
            }
            $detail = if ($errLines.Count -gt 0) { "`n`n" + ($errLines -join "`n") } else { "" }
            throw "ISCC.exe failed with exit code $($isccRes.ExitCode)$detail"
        }
        if (-not (Test-Path -LiteralPath $setupOut)) {
            throw "Expected custom installer not found at $setupOut"
        }
        if ($isccSw.Elapsed.TotalSeconds -gt 1) {
            $timings.IsccSec = [Math]::Round(($timings.IsccSec * 0.6) + ($isccSw.Elapsed.TotalSeconds * 0.4), 1)
        }
        $artifacts.Add($setupOut)

        Set-BuildStage -ProgressState $ProgressState -Stage "Computing SHA-256 checksums..." -MinPct 96 -MaxPct 99 -EstSec 1
        $sumLines = New-Object System.Collections.Generic.List[string]
        foreach ($f in $artifacts) {
            $h = (Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash.ToLowerInvariant()
            $sumLines.Add("$h  $(Split-Path -Leaf $f)")
        }
        $sumLines | Set-Content -LiteralPath $sumsOut -Encoding ASCII
        Save-BuilderTimings $Ctx.CustomDistRoot $timings
        if ($null -ne $ProgressState) {
            $ProgressState.Percent = 100
            $ProgressState.Stage = "Build complete!"
        }

        & $Log "SUCCESS! Custom installer built: $setupOut"
        return [ordered]@{
            IssPath   = $issOut
            StageDir  = $stageDir
            SetupPath = $setupOut
            ZipPath   = if ($WithPortableZip) { $zipOut } else { $null }
            StackCode = $stackCode
        }
    }
}

. $BuildEngineScript

$BuilderContext = @{
    BuildDir        = $BuildDir
    ProjectRoot     = $ProjectRoot
    BaseIssPath     = $BaseIssPath
    CustomDistRoot  = $CustomDistRoot
    AppVersion      = $AppVersion
    VersionInfo     = $VersionInfo
    AllModules      = $AllModules
    AllModuleIds    = $AllModuleIds
    CompPathMap     = $CompPathMap
    GroupFolderDefs = $GroupFolderDefs
}

# ==============================================================================
# Interactive WPF GUI
# ==============================================================================
Add-Type -AssemblyName PresentationFramework, PresentationCore, WindowsBase

[xml]$xaml = @"
<Window xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
        xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
        Title="RustCoreWatch - Interactive Custom Installer Builder"
        Width="1120" Height="840" MinWidth="960" MinHeight="720"
        WindowStartupLocation="CenterScreen"
        Background="#0F172A" Foreground="#E2E8F0" FontFamily="Segoe UI, Segoe UI Emoji, Segoe UI Symbol">
    <Window.Resources>
        <Style TargetType="Button">
            <Setter Property="Background" Value="#1E293B"/>
            <Setter Property="Foreground" Value="#E2E8F0"/>
            <Setter Property="BorderBrush" Value="#334155"/>
            <Setter Property="BorderThickness" Value="1"/>
            <Setter Property="Padding" Value="10,5"/>
            <Setter Property="Margin" Value="0,0,6,0"/>
            <Setter Property="Cursor" Value="Hand"/>
        </Style>
        <Style TargetType="TextBox">
            <Setter Property="Background" Value="#0B1220"/>
            <Setter Property="Foreground" Value="#F8FAFC"/>
            <Setter Property="BorderBrush" Value="#334155"/>
            <Setter Property="BorderThickness" Value="1"/>
            <Setter Property="Padding" Value="6,4"/>
            <Setter Property="CaretBrush" Value="#38BDF8"/>
        </Style>
        <Style TargetType="CheckBox">
            <Setter Property="Foreground" Value="#E2E8F0"/>
            <Setter Property="Margin" Value="0,3,0,3"/>
            <Setter Property="Cursor" Value="Hand"/>
        </Style>
        <Style TargetType="RadioButton">
            <Setter Property="Foreground" Value="#E2E8F0"/>
            <Setter Property="Margin" Value="0,3,0,3"/>
            <Setter Property="Cursor" Value="Hand"/>
        </Style>
    </Window.Resources>
    <Grid Margin="14">
        <Grid.RowDefinitions>
            <RowDefinition Height="Auto"/>
            <RowDefinition Height="Auto"/>
            <RowDefinition Height="Auto"/>
            <RowDefinition Height="*"/>
            <RowDefinition Height="Auto"/>
        </Grid.RowDefinitions>

        <!-- Header -->
        <Grid Grid.Row="0" Margin="0,0,0,10">
            <Grid.ColumnDefinitions>
                <ColumnDefinition Width="*"/>
                <ColumnDefinition Width="Auto"/>
            </Grid.ColumnDefinitions>
            <StackPanel Grid.Column="0" Orientation="Vertical" Margin="0,0,14,0">
                <TextBlock x:Name="TitleText" Text="RustCoreWatch Custom Installer Builder" FontSize="19" FontWeight="Bold" Foreground="#38BDF8" TextTrimming="CharacterEllipsis"/>
                <TextBlock Text="Choose which features you want included, then build your own custom RustCoreWatch installer." FontSize="12" Foreground="#94A3B8" Margin="0,2,0,0" TextWrapping="Wrap"/>
            </StackPanel>
            <StackPanel Grid.Column="1" Orientation="Horizontal" HorizontalAlignment="Right" VerticalAlignment="Center">
                <Border Background="#1E293B" BorderBrush="#334155" BorderThickness="1" CornerRadius="4" Padding="10,5" Margin="0,0,10,0">
                    <TextBlock x:Name="CountBadge" Text="33 / 33 modules selected" FontWeight="SemiBold" Foreground="#38BDF8"/>
                </Border>
                <TextBlock Text="Share Code:" FontWeight="SemiBold" VerticalAlignment="Center" Foreground="#94A3B8" Margin="0,0,6,0"/>
                <TextBox x:Name="StackCodeBox" Width="175" FontFamily="Consolas" VerticalContentAlignment="Center" ToolTip="Copy or paste this code to reuse or share your exact module selection"/>
                <Button x:Name="BtnImportStack" Content="Load" Margin="6,0,0,0" ToolTip="Load a saved selection code"/>
                <Button x:Name="BtnCopyStack" Content="Copy" Margin="6,0,0,0" ToolTip="Copy selection code to clipboard"/>
            </StackPanel>
        </Grid>

        <!-- Presets Bar -->
        <Border Grid.Row="1" Background="#1E293B" BorderBrush="#334155" BorderThickness="1" CornerRadius="5" Padding="8" Margin="0,0,0,8">
            <WrapPanel VerticalAlignment="Center">
                <TextBlock Text="Presets:" FontWeight="SemiBold" VerticalAlignment="Center" Foreground="#94A3B8" Margin="2,0,10,0"/>
                <Button x:Name="BtnPresetMinimal" Content="Core Only (0)"/>
                <Button x:Name="BtnPresetEssentials" Content="Home &amp; Essentials"/>
                <Button x:Name="BtnPresetGamer" Content="Gamer &amp; RGB"/>
                <Button x:Name="BtnPresetCreator" Content="Creator &amp; Streamer"/>
                <Button x:Name="BtnPresetDev" Content="Developer"/>
                <Button x:Name="BtnPresetItPro" Content="IT / Homelab"/>
                <Button x:Name="BtnPresetFull" Content="Full Suite (All)" Background="#0369A1" BorderBrush="#38BDF8" FontWeight="SemiBold"/>
            </WrapPanel>
        </Border>

        <!-- Search Row -->
        <Border Grid.Row="2" Background="#1E293B" BorderBrush="#334155" BorderThickness="1" CornerRadius="5" Padding="8" Margin="0,0,0,10">
            <DockPanel>
                <TextBlock Text="Search Modules:" FontWeight="SemiBold" VerticalAlignment="Center" Foreground="#94A3B8" Margin="2,0,8,0" DockPanel.Dock="Left"/>
                <TextBox x:Name="SearchBox" VerticalContentAlignment="Center" ToolTip="Filter modules by name, ID, or description"/>
            </DockPanel>
        </Border>

        <!-- Main Body -->
        <Grid Grid.Row="3">
            <Grid.ColumnDefinitions>
                <ColumnDefinition Width="*"/>
                <ColumnDefinition Width="330"/>
            </Grid.ColumnDefinitions>

            <!-- Module Checklist -->
            <Border Grid.Column="0" Background="#111827" BorderBrush="#334155" BorderThickness="1" CornerRadius="5" Padding="8" Margin="0,0,10,0">
                <ScrollViewer VerticalScrollBarVisibility="Auto">
                    <StackPanel x:Name="ModulesHost"/>
                </ScrollViewer>
            </Border>

            <!-- Installer & Build Options -->
            <Border Grid.Column="1" Background="#1E293B" BorderBrush="#334155" BorderThickness="1" CornerRadius="5" Padding="12">
                <ScrollViewer VerticalScrollBarVisibility="Auto">
                    <StackPanel>
                        <!-- Required Build Tools Checker & 1-Click Installer -->
                        <Border Background="#0F172A" BorderBrush="#334155" BorderThickness="1" CornerRadius="4" Padding="9" Margin="0,0,0,12">
                            <StackPanel>
                                <DockPanel Margin="0,0,0,6">
                                    <TextBlock Text="Required Build Tools" FontSize="12.5" FontWeight="Bold" Foreground="#38BDF8" VerticalAlignment="Center" DockPanel.Dock="Left"/>
                                    <Button x:Name="BtnRecheckDeps" Content="Re-check" FontSize="10.5" Padding="7,2" Margin="0" DockPanel.Dock="Right" HorizontalAlignment="Right" ToolTip="Check again for installed build tools"/>
                                </DockPanel>
                                <Grid Margin="0,2,0,2">
                                    <Grid.ColumnDefinitions>
                                        <ColumnDefinition Width="Auto"/>
                                        <ColumnDefinition Width="*"/>
                                    </Grid.ColumnDefinitions>
                                    <TextBlock x:Name="DotRust" Text="&#x25CF;" FontSize="12" Margin="0,0,6,0" VerticalAlignment="Center" Foreground="#94A3B8"/>
                                    <TextBlock x:Name="TxtRustStatus" Grid.Column="1" Text="Rust Compiler (1.85+): Checking..." FontSize="11" Foreground="#CBD5E1" TextWrapping="Wrap"/>
                                </Grid>
                                <Grid Margin="0,2,0,2">
                                    <Grid.ColumnDefinitions>
                                        <ColumnDefinition Width="Auto"/>
                                        <ColumnDefinition Width="*"/>
                                    </Grid.ColumnDefinitions>
                                    <TextBlock x:Name="DotMsvc" Text="&#x25CF;" FontSize="12" Margin="0,0,6,0" VerticalAlignment="Center" Foreground="#94A3B8"/>
                                    <TextBlock x:Name="TxtMsvcStatus" Grid.Column="1" Text="C++ Build Tools &amp; SDK: Checking..." FontSize="11" Foreground="#CBD5E1" TextWrapping="Wrap"/>
                                </Grid>
                                <Grid Margin="0,2,0,6">
                                    <Grid.ColumnDefinitions>
                                        <ColumnDefinition Width="Auto"/>
                                        <ColumnDefinition Width="*"/>
                                    </Grid.ColumnDefinitions>
                                    <TextBlock x:Name="DotIscc" Text="&#x25CF;" FontSize="12" Margin="0,0,6,0" VerticalAlignment="Center" Foreground="#94A3B8"/>
                                    <TextBlock x:Name="TxtIsccStatus" Grid.Column="1" Text="Inno Setup 6: Checking..." FontSize="11" Foreground="#CBD5E1" TextWrapping="Wrap"/>
                                </Grid>
                                <Button x:Name="BtnInstallDeps" Content="Install Missing Requirements" Margin="0,2,0,0" Padding="10,6" FontWeight="SemiBold" HorizontalContentAlignment="Center" Background="#D97706" BorderBrush="#F59E0B" Foreground="#FFFFFF" ToolTip="Automatically download and install any missing build tools using Windows Package Manager (winget)"/>
                            </StackPanel>
                        </Border>

                        <TextBlock Text="Setup Checklist" FontSize="13" FontWeight="Bold" Foreground="#38BDF8" Margin="0,0,0,4"/>
                        <CheckBox x:Name="ChkHideUnselected" IsChecked="True">
                            <TextBlock Text="Only show selected modules during Setup" TextWrapping="Wrap"/>
                        </CheckBox>
                        <TextBlock Text="Uncheck if you want the installer to keep all other modules available as optional checkboxes." FontSize="11" Foreground="#94A3B8" Margin="20,0,0,0" TextWrapping="Wrap"/>

                        <TextBlock Text="Installer Name" FontSize="13" FontWeight="Bold" Foreground="#38BDF8" Margin="0,12,0,4"/>
                        <TextBox x:Name="OutputTagBox" Text="Custom"/>
                        <TextBlock x:Name="PreviewFilename" Text="Output: RustCoreWatch-Setup.exe" FontSize="11" Foreground="#94A3B8" Margin="0,3,0,0" TextWrapping="Wrap"/>

                        <TextBlock Text="Optional Extras &amp; Sensors" FontSize="13" FontWeight="Bold" Foreground="#38BDF8" Margin="0,12,0,4"/>
                        <CheckBox x:Name="ChkAgent">
                            <TextBlock Text="Remote PC Monitor Agent (for Homelab / Multi-PC)" TextWrapping="Wrap"/>
                        </CheckBox>
                        <CheckBox x:Name="ChkSensors">
                            <TextBlock Text="Extra Motherboard Sensor Helper (optional fallback)" TextWrapping="Wrap"/>
                        </CheckBox>
                        <CheckBox x:Name="ChkPawnIo" IsChecked="True">
                            <TextBlock Text="Motherboard &amp; RAM Sensor Driver (PawnIO)" TextWrapping="Wrap"/>
                        </CheckBox>

                        <TextBlock Text="Startup Permissions" FontSize="13" FontWeight="Bold" Foreground="#38BDF8" Margin="0,12,0,4"/>
                        <CheckBox x:Name="ChkAdmin">
                            <TextBlock Text="Run as Administrator by default (needed for fan &amp; hardware controls)" TextWrapping="Wrap"/>
                        </CheckBox>

                        <TextBlock Text="Extra Output" FontSize="13" FontWeight="Bold" Foreground="#38BDF8" Margin="0,12,0,4"/>
                        <CheckBox x:Name="ChkZip">
                            <TextBlock Text="Also create a no-install Portable .zip" TextWrapping="Wrap"/>
                        </CheckBox>
                    </StackPanel>
                </ScrollViewer>
            </Border>
        </Grid>

        <!-- Bottom Progress + Log + Actions -->
        <Grid Grid.Row="4" Margin="0,10,0,0">
            <Grid.RowDefinitions>
                <RowDefinition Height="Auto"/>
                <RowDefinition Height="164"/>
                <RowDefinition Height="Auto"/>
            </Grid.RowDefinitions>
            <Border x:Name="BuildProgressCard" Grid.Row="0" Background="#1E293B" BorderBrush="#334155" BorderThickness="1" CornerRadius="4" Padding="9,7" Margin="0,0,0,8">
                <StackPanel>
                    <DockPanel Margin="0,0,0,5">
                        <TextBlock x:Name="TxtBuildStage" Text="Ready to build" FontSize="11.5" FontWeight="SemiBold" Foreground="#CBD5E1" TextTrimming="CharacterEllipsis" DockPanel.Dock="Left"/>
                        <StackPanel Orientation="Horizontal" DockPanel.Dock="Right" HorizontalAlignment="Right">
                            <TextBlock x:Name="TxtBuildEta" Text="Elapsed 00:00  |  Est. --" FontSize="11" Foreground="#94A3B8" Margin="0,0,10,0" VerticalAlignment="Center"/>
                            <TextBlock x:Name="TxtBuildPercent" Text="0%" FontSize="12" FontWeight="Bold" Foreground="#38BDF8" MinWidth="36" TextAlignment="Right" VerticalAlignment="Center"/>
                        </StackPanel>
                    </DockPanel>
                    <ProgressBar x:Name="BuildProgressBar" Height="11" Minimum="0" Maximum="100" Value="0" Background="#0F172A" Foreground="#38BDF8" BorderBrush="#334155" BorderThickness="1"/>
                </StackPanel>
            </Border>
            <Border Grid.Row="1" Background="#0B1220" BorderBrush="#334155" BorderThickness="1" CornerRadius="4" Margin="0,0,0,8">
                <Grid>
                    <Grid.RowDefinitions>
                        <RowDefinition Height="*"/>
                        <RowDefinition Height="Auto"/>
                    </Grid.RowDefinitions>
                    <TextBox x:Name="LogBox" Grid.Row="0" IsReadOnly="True" TextWrapping="Wrap" VerticalScrollBarVisibility="Auto" FontFamily="Consolas" FontSize="11.5" Background="Transparent" BorderThickness="0" Padding="6,4"/>
                    <Border x:Name="SubStatusStrip" Grid.Row="1" Background="#111C2F" BorderBrush="#26354D" BorderThickness="0,1,0,0" Padding="8,5" Visibility="Collapsed">
                        <StackPanel>
                            <DockPanel>
                                <StackPanel Orientation="Horizontal" DockPanel.Dock="Left" VerticalAlignment="Center">
                                    <TextBlock x:Name="TxtSubPulse" Text="&#x25CF;" FontSize="10" Foreground="#38BDF8" Margin="0,0,6,0" VerticalAlignment="Center"/>
                                    <TextBlock x:Name="TxtSubStatus" Text="Working..." FontSize="11" Foreground="#CBD5E1" TextTrimming="CharacterEllipsis" VerticalAlignment="Center"/>
                                </StackPanel>
                                <TextBlock x:Name="TxtSubMeta" Text="In step: 00:00" FontSize="10.5" FontFamily="Consolas" Foreground="#94A3B8" DockPanel.Dock="Right" HorizontalAlignment="Right" VerticalAlignment="Center" Margin="10,0,0,0"/>
                            </DockPanel>
                            <ProgressBar x:Name="SubProgressBar" Height="4" Minimum="0" Maximum="100" Value="0" IsIndeterminate="True" Background="#0B1220" Foreground="#38BDF8" BorderThickness="0" Margin="0,4,0,0"/>
                        </StackPanel>
                    </Border>
                </Grid>
            </Border>
            <DockPanel Grid.Row="2">
                <TextBlock x:Name="IsccStatusText" DockPanel.Dock="Left" VerticalAlignment="Center" Foreground="#94A3B8" FontSize="11.5"/>
                <StackPanel Orientation="Horizontal" DockPanel.Dock="Right" HorizontalAlignment="Right">
                    <Button x:Name="BtnOpenOut" Content="Open Output Folder"/>
                    <Button x:Name="BtnBuild" Content="Build Custom Installer" Background="#0284C7" BorderBrush="#38BDF8" FontWeight="Bold" Padding="16,7"/>
                </StackPanel>
            </DockPanel>
        </Grid>
    </Grid>
</Window>
"@

$reader = New-Object System.Xml.XmlNodeReader $xaml
$window = [Windows.Markup.XamlReader]::Load($reader)

$TitleText       = $window.FindName("TitleText")
$CountBadge      = $window.FindName("CountBadge")
$SearchBox       = $window.FindName("SearchBox")
$StackCodeBox    = $window.FindName("StackCodeBox")
$ModulesHost       = $window.FindName("ModulesHost")
$ChkHideUnselected = $window.FindName("ChkHideUnselected")
$OutputTagBox      = $window.FindName("OutputTagBox")
$PreviewFilename = $window.FindName("PreviewFilename")
$ChkAgent        = $window.FindName("ChkAgent")
$ChkSensors      = $window.FindName("ChkSensors")
$ChkPawnIo       = $window.FindName("ChkPawnIo")
$ChkAdmin        = $window.FindName("ChkAdmin")
$ChkZip          = $window.FindName("ChkZip")
$LogBox          = $window.FindName("LogBox")
$SubStatusStrip  = $window.FindName("SubStatusStrip")
$TxtSubPulse     = $window.FindName("TxtSubPulse")
$TxtSubStatus    = $window.FindName("TxtSubStatus")
$TxtSubMeta      = $window.FindName("TxtSubMeta")
$SubProgressBar  = $window.FindName("SubProgressBar")
$BuildProgressBar = $window.FindName("BuildProgressBar")
$TxtBuildStage    = $window.FindName("TxtBuildStage")
$TxtBuildEta      = $window.FindName("TxtBuildEta")
$TxtBuildPercent  = $window.FindName("TxtBuildPercent")
$IsccStatusText  = $window.FindName("IsccStatusText")
$BtnBuild        = $window.FindName("BtnBuild")
$BtnOpenOut      = $window.FindName("BtnOpenOut")
$DotRust         = $window.FindName("DotRust")
$TxtRustStatus   = $window.FindName("TxtRustStatus")
$DotMsvc         = $window.FindName("DotMsvc")
$TxtMsvcStatus   = $window.FindName("TxtMsvcStatus")
$DotIscc         = $window.FindName("DotIscc")
$TxtIsccStatus   = $window.FindName("TxtIsccStatus")
$BtnInstallDeps  = $window.FindName("BtnInstallDeps")
$BtnRecheckDeps  = $window.FindName("BtnRecheckDeps")

$TitleText.Text = "RustCoreWatch Custom Installer Builder v$AppVersion"
$OutputTagBox.Text = "Custom"
$ChkPawnIo.IsChecked = $true
$ChkHideUnselected.IsChecked = $true

$brushOk      = [Windows.Media.BrushConverter]::new().ConvertFromString("#22C55E")
$brushWarn    = [Windows.Media.BrushConverter]::new().ConvertFromString("#F59E0B")
$brushErr     = [Windows.Media.BrushConverter]::new().ConvertFromString("#EF4444")
$brushProgRun = [Windows.Media.BrushConverter]::new().ConvertFromString("#38BDF8")
$brushReadyBg = [Windows.Media.BrushConverter]::new().ConvertFromString("#14532D")
$brushReadyBd = [Windows.Media.BrushConverter]::new().ConvertFromString("#22C55E")
$brushNeedBg  = [Windows.Media.BrushConverter]::new().ConvertFromString("#B45309")
$brushNeedBd  = [Windows.Media.BrushConverter]::new().ConvertFromString("#F59E0B")

$UpdateProgressUi = {
    param([hashtable]$psState)
    if ($null -eq $psState) { return }
    $elapsedSec = ([DateTime]::UtcNow - $psState.StartedAtUtc).TotalSeconds
    $stageElapsed = ([DateTime]::UtcNow - $psState.StageStartUtc).TotalSeconds
    $minPct = [double]$psState.StageMinPct
    $maxPct = [double]$psState.StageMaxPct
    $stageEst = [Math]::Max(1.0, [double]$psState.StageEstSec)
    $frac = [Math]::Min(0.95, $stageElapsed / $stageEst)
    $interp = $minPct + (($maxPct - $minPct) * $frac)
    $pct = [Math]::Max([double]$psState.Percent, $interp)
    $pct = [Math]::Min([Math]::Max(0.0, $pct), 99.0)
    $psState.Percent = $pct
    $pctInt = [int][Math]::Round($pct)
    $BuildProgressBar.Value = $pct
    $TxtBuildPercent.Text = "$pctInt%"
    $TxtBuildStage.Text = [string]$psState.Stage
    $totalEst = [double]$psState.TotalEstSec
    $etaSec = if ($totalEst -gt $elapsedSec) {
        $totalEst - $elapsedSec
    } elseif ($pct -gt 5) {
        [Math]::Max(0.0, ($elapsedSec * (100.0 - $pct)) / $pct)
    } else {
        0.0
    }
    $etaLabel = if ($etaSec -gt 0.5) { "~$(Format-BuildDuration $etaSec) left" } else { "finishing..." }
    $TxtBuildEta.Text = "Elapsed $(Format-BuildDuration $elapsedSec)  |  Est. $etaLabel"

    if ($null -ne $SubStatusStrip) {
        $subText = [string]$psState.SubStatus
        if ([string]::IsNullOrWhiteSpace($subText)) { $subText = [string]$psState.Stage }
        $TxtSubStatus.Text = $subText
        $subStart = if ($null -ne $psState.SubStepStartUtc) { $psState.SubStepStartUtc } else { $psState.StageStartUtc }
        $subSec = ([DateTime]::UtcNow - $subStart).TotalSeconds
        $meta = "In step: $(Format-BuildDuration $subSec)"
        $procInfo = [string]$psState.SubProcInfo
        if (-not [string]::IsNullOrWhiteSpace($procInfo)) {
            $meta = "$meta | $procInfo"
        }
        $TxtSubMeta.Text = $meta
        $isIndet = [bool]$psState.SubIndeterminate
        $SubProgressBar.IsIndeterminate = $isIndet
        if (-not $isIndet) {
            $SubProgressBar.Value = [Math]::Min(100.0, [Math]::Max(0.0, [double]$psState.SubPercent))
        }
        $TxtSubPulse.Opacity = ([Math]::Sin($elapsedSec * 4.5) * 0.32) + 0.68
    }
}

$symCheck = [string][char]0x2713
$symCross = [string][char]0x2717

$script:LastPrereqs = $null
$RefreshPrerequisites = {
    $p = Get-BuilderPrerequisites
    $script:LastPrereqs = $p

    $DotRust.Text = if ($p.RustOk) { $symCheck } else { $symCross }
    $DotRust.Foreground = if ($p.RustOk) { $brushOk } else { $brushWarn }
    $TxtRustStatus.Text = "Rust Compiler (1.85+): $($p.RustLabel)"

    $DotMsvc.Text = if ($p.MsvcOk) { $symCheck } else { $symCross }
    $DotMsvc.Foreground = if ($p.MsvcOk) { $brushOk } else { $brushWarn }
    $TxtMsvcStatus.Text = "C++ Build Tools & SDK: $($p.MsvcLabel)"

    $DotIscc.Text = if ($p.IsccOk) { $symCheck } else { $symCross }
    $DotIscc.Foreground = if ($p.IsccOk) { $brushOk } else { $brushWarn }
    $TxtIsccStatus.Text = "Inno Setup 6: $($p.IsccLabel)"

    if ($p.AllReady) {
        $BtnInstallDeps.Content = "All Requirements Ready $symCheck"
        $BtnInstallDeps.IsEnabled = $false
        $BtnInstallDeps.Background = $brushReadyBg
        $BtnInstallDeps.BorderBrush = $brushReadyBd
        $IsccStatusText.Text = "All build tools ready (Rust v$($p.RustVersion) | C++ Build Tools | Inno Setup 6)"
        $IsccStatusText.Foreground = $brushOk
    } else {
        $BtnInstallDeps.Content = "Install Missing Requirements ($($p.MissingNames.Count))"
        $BtnInstallDeps.IsEnabled = ($null -eq $script:BuildState -and $null -eq $script:InstallState)
        $BtnInstallDeps.Background = $brushNeedBg
        $BtnInstallDeps.BorderBrush = $brushNeedBd
        $IsccStatusText.Text = "Missing: $($p.MissingNames -join ', ') - click 'Install Missing Requirements' to set up automatically."
        $IsccStatusText.Foreground = $brushWarn
    }
}

$AppendLog = {
    param([string]$Line)
    $ts = (Get-Date).ToString("HH:mm:ss")
    $LogBox.AppendText("[$ts] $Line`r`n")
    $LogBox.ScrollToEnd()
}

$ModuleCheckboxes = @{}
$GroupContainers = @()

$SyncSelectionUi = {
    $selected = @($ModuleCheckboxes.Keys | Where-Object { $ModuleCheckboxes[$_].IsChecked -eq $true })
    $CountBadge.Text = "$($selected.Count) / $($AllModuleIds.Count) modules selected"
    $StackCodeBox.Text = ConvertTo-StackCode $selected $AllModuleIds
}

$SyncOutputPreview = {
    $tag = Get-SafeTag $OutputTagBox.Text
    $PreviewFilename.Text = "Output: dist\custom\RustCoreWatch-$AppVersion-$tag-Setup.exe"
}

$brushCardBg = [Windows.Media.BrushConverter]::new().ConvertFromString("#1E293B")
$brushBorder = [Windows.Media.BrushConverter]::new().ConvertFromString("#334155")
$brushAccent = [Windows.Media.BrushConverter]::new().ConvertFromString("#38BDF8")

$groups = $AllModules | Group-Object -Property group
foreach ($grp in $groups) {
    $card = New-Object Windows.Controls.Border
    $card.Background = $brushCardBg
    $card.BorderBrush = $brushBorder
    $card.BorderThickness = New-Object Windows.Thickness(1)
    $card.CornerRadius = New-Object Windows.CornerRadius(4)
    $card.Padding = New-Object Windows.Thickness(10, 8, 10, 8)
    $card.Margin = New-Object Windows.Thickness(0, 0, 0, 8)

    $stack = New-Object Windows.Controls.StackPanel
    $hdr = New-Object Windows.Controls.DockPanel
    $hdr.Margin = New-Object Windows.Thickness(0, 0, 0, 6)

    $grpTitle = New-Object Windows.Controls.TextBlock
    $grpTitle.Text = [string]$grp.Name
    $grpTitle.FontWeight = "Bold"
    $grpTitle.FontSize = 13
    $grpTitle.Foreground = $brushAccent
    $grpTitle.VerticalAlignment = "Center"
    [Windows.Controls.DockPanel]::SetDock($grpTitle, [Windows.Controls.Dock]::Left)

    $btnPanel = New-Object Windows.Controls.StackPanel
    $btnPanel.Orientation = "Horizontal"
    [Windows.Controls.DockPanel]::SetDock($btnPanel, [Windows.Controls.Dock]::Right)
    $btnPanel.HorizontalAlignment = "Right"

    $btnAll = New-Object Windows.Controls.Button
    $btnAll.Content = "All"
    $btnAll.Padding = New-Object Windows.Thickness(8, 2, 8, 2)
    $btnAll.FontSize = 11

    $btnNone = New-Object Windows.Controls.Button
    $btnNone.Content = "None"
    $btnNone.Padding = New-Object Windows.Thickness(8, 2, 8, 2)
    $btnNone.FontSize = 11
    $btnNone.Margin = New-Object Windows.Thickness(0)

    $null = $btnPanel.Children.Add($btnAll)
    $null = $btnPanel.Children.Add($btnNone)
    $null = $hdr.Children.Add($grpTitle)
    $null = $hdr.Children.Add($btnPanel)
    $null = $stack.Children.Add($hdr)

    $grid = New-Object Windows.Controls.Primitives.UniformGrid
    $grid.Columns = 2

    $grpIds = New-Object System.Collections.Generic.List[string]
    foreach ($m in $grp.Group) {
        $id = [string]$m.id
        $grpIds.Add($id)

        $lbl = New-Object Windows.Controls.TextBlock
        $lbl.Text = "$($m.icon) $($m.name)"
        $lbl.TextTrimming = [Windows.TextTrimming]::CharacterEllipsis
        $lbl.VerticalAlignment = "Center"

        $cb = New-Object Windows.Controls.CheckBox
        $cb.Content = $lbl
        $cb.HorizontalContentAlignment = "Stretch"
        $cb.ToolTip = "$($m.name)`n$($m.description)`nID: $id"
        $cb.Margin = New-Object Windows.Thickness(0, 3, 12, 3)
        $cb.IsChecked = $true
        $cb.Tag = @{ Id = $id; SearchText = ("$($m.name) $($m.shortName) $id $($m.description)").ToLowerInvariant() }
        $cb.Add_Checked({ & $SyncSelectionUi })
        $cb.Add_Unchecked({ & $SyncSelectionUi })
        $ModuleCheckboxes[$id] = $cb
        $null = $grid.Children.Add($cb)
    }

    $btnAll.Tag = @($grpIds)
    $btnNone.Tag = @($grpIds)
    $btnAll.Add_Click({
        param($s, $e)
        foreach ($gid in $s.Tag) { $ModuleCheckboxes[$gid].IsChecked = $true }
        & $SyncSelectionUi
    })
    $btnNone.Add_Click({
        param($s, $e)
        foreach ($gid in $s.Tag) { $ModuleCheckboxes[$gid].IsChecked = $false }
        & $SyncSelectionUi
    })

    $null = $stack.Children.Add($grid)
    $card.Child = $stack
    $null = $ModulesHost.Children.Add($card)
    $GroupContainers += [ordered]@{ Card = $card; Grid = $grid }
}

$ApplySelection = {
    param([string[]]$Ids, [string]$TagName = "")
    $set = New-Object System.Collections.Generic.HashSet[string]
    foreach ($id in $Ids) { $null = $set.Add($id) }
    foreach ($id in $ModuleCheckboxes.Keys) {
        $ModuleCheckboxes[$id].IsChecked = $set.Contains($id)
    }
    if (-not [string]::IsNullOrWhiteSpace($TagName)) {
        $OutputTagBox.Text = $TagName
        & $SyncOutputPreview
    }
    & $SyncSelectionUi
}

$window.FindName("BtnPresetMinimal").Add_Click({    & $ApplySelection (Get-PresetModuleIds "minimal" $AllModuleIds) "CoreOnly" })
$window.FindName("BtnPresetEssentials").Add_Click({ & $ApplySelection (Get-PresetModuleIds "essentials" $AllModuleIds) "Essentials" })
$window.FindName("BtnPresetGamer").Add_Click({      & $ApplySelection (Get-PresetModuleIds "gamer" $AllModuleIds) "GamerRGB" })
$window.FindName("BtnPresetCreator").Add_Click({    & $ApplySelection (Get-PresetModuleIds "creator" $AllModuleIds) "Creator" })
$window.FindName("BtnPresetDev").Add_Click({        & $ApplySelection (Get-PresetModuleIds "developer" $AllModuleIds) "Developer" })
$window.FindName("BtnPresetItPro").Add_Click({      & $ApplySelection (Get-PresetModuleIds "itpro" $AllModuleIds) "IT-Homelab" })
$window.FindName("BtnPresetFull").Add_Click({       & $ApplySelection (Get-PresetModuleIds "full" $AllModuleIds) "Full" })

$window.FindName("BtnCopyStack").Add_Click({
    [Windows.Clipboard]::SetText($StackCodeBox.Text)
    & $AppendLog "Copied Stack Code to clipboard: $($StackCodeBox.Text)"
})
$window.FindName("BtnImportStack").Add_Click({
    try {
        $ids = ConvertFrom-StackCode $StackCodeBox.Text $AllModuleIds
        & $ApplySelection $ids ""
        & $AppendLog "Imported Stack Code ($($ids.Count) modules selected)."
    } catch {
        [Windows.MessageBox]::Show($_.Exception.Message, "Invalid Stack Code", "OK", "Warning") | Out-Null
    }
})

$SearchBox.Add_TextChanged({
    $q = ($SearchBox.Text).Trim().ToLowerInvariant()
    foreach ($gc in $GroupContainers) {
        $anyVisible = $false
        foreach ($cb in $gc.Grid.Children) {
            $match = ([string]::IsNullOrEmpty($q)) -or ($cb.Tag.SearchText.Contains($q))
            $cb.Visibility = if ($match) { [Windows.Visibility]::Visible } else { [Windows.Visibility]::Collapsed }
            if ($match) { $anyVisible = $true }
        }
        $gc.Card.Visibility = if ($anyVisible) { [Windows.Visibility]::Visible } else { [Windows.Visibility]::Collapsed }
    }
})

$OutputTagBox.Add_TextChanged({ & $SyncOutputPreview })

$BtnOpenOut.Add_Click({
    if (-not (Test-Path -LiteralPath $CustomDistRoot)) {
        $null = New-Item -ItemType Directory -Path $CustomDistRoot -Force
    }
    Start-Process explorer.exe $CustomDistRoot
})

# Background build & requirement-install state + live log timers
$script:BuildState = $null
$script:InstallState = $null

$InstallTimer = New-Object System.Windows.Threading.DispatcherTimer
$InstallTimer.Interval = [TimeSpan]::FromMilliseconds(100)
$InstallTimer.Add_Tick({
    $st = $script:InstallState
    if ($null -eq $st) { return }

    $line = $null
    while ($st.LogQueue.TryDequeue([ref]$line)) {
        & $AppendLog $line
    }
    & $UpdateProgressUi $st.ProgressState

    if ($st.Handle.IsCompleted) {
        $InstallTimer.Stop()
        $elapsedFinal = Format-BuildDuration (([DateTime]::UtcNow - $st.ProgressState.StartedAtUtc).TotalSeconds)
        try {
            $res = $st.PowerShell.EndInvoke($st.Handle)
            while ($st.LogQueue.TryDequeue([ref]$line)) {
                & $AppendLog $line
            }
            if ($st.PowerShell.HadErrors) {
                $errMsg = ($st.PowerShell.Streams.Error | ForEach-Object { $_.ToString() }) -join "`n"
                $BuildProgressBar.Foreground = $brushErr
                $TxtBuildPercent.Foreground = $brushErr
                $TxtBuildStage.Text = "Requirement setup failed"
                $TxtBuildEta.Text = "Elapsed $elapsedFinal"
                & $AppendLog "ERROR: $errMsg"
                [Windows.MessageBox]::Show($errMsg, "Requirement Setup Issue", "OK", "Warning") | Out-Null
            } else {
                $BuildProgressBar.Value = 100
                $BuildProgressBar.Foreground = $brushOk
                $TxtBuildPercent.Text = "100%"
                $TxtBuildPercent.Foreground = $brushOk
                $TxtBuildStage.Text = [string]$st.ProgressState.Stage
                $TxtBuildEta.Text = "Completed in $elapsedFinal"
                $after = $res | Select-Object -Last 1
                if ($after -and $after.AllReady) {
                    [Windows.MessageBox]::Show(
                        "All required build tools are now installed and ready!`n`nYou can now click 'Build Custom Installer'.",
                        "Requirements Ready",
                        "OK",
                        "Information"
                    ) | Out-Null
                } else {
                    $still = if ($after -and $after.MissingNames) { $after.MissingNames -join ", " } else { "one or more tools" }
                    [Windows.MessageBox]::Show(
                        "Setup finished, but the following could not be detected yet: $still.`n`nIf Windows just finished installing C++ Build Tools or Rust, try clicking 'Re-check' or restarting Windows.",
                        "Setup Almost Complete",
                        "OK",
                        "Information"
                    ) | Out-Null
                }
            }
        } catch {
            & $AppendLog "ERROR: $($_.Exception.Message)"
            [Windows.MessageBox]::Show($_.Exception.Message, "Requirement Setup Failed", "OK", "Error") | Out-Null
        } finally {
            $SubStatusStrip.Visibility = [Windows.Visibility]::Collapsed
            $st.PowerShell.Dispose()
            $st.Runspace.Dispose()
            $script:InstallState = $null
            $BtnBuild.IsEnabled = $true
            $BtnRecheckDeps.IsEnabled = $true
            & $RefreshPrerequisites
        }
    }
})

$BtnRecheckDeps.Add_Click({
    & $RefreshPrerequisites
    if ($script:LastPrereqs.AllReady) {
        & $AppendLog "Requirement check complete: all build tools are ready."
    } else {
        & $AppendLog "Requirement check complete: still missing $($script:LastPrereqs.MissingNames -join ', ')."
    }
})

$BtnInstallDeps.Add_Click({
    if ($null -ne $script:BuildState -or $null -ne $script:InstallState) { return }
    & $RefreshPrerequisites
    $p = $script:LastPrereqs
    if ($p.AllReady) { return }
    if (-not $p.WingetOk) {
        [Windows.MessageBox]::Show(
            "Windows Package Manager (winget) was not found on this PC.`n`nPlease install 'App Installer' from the Microsoft Store first, then click Re-check.",
            "winget Not Found",
            "OK",
            "Warning"
        ) | Out-Null
        return
    }

    $missingBullets = ($p.MissingNames | ForEach-Object { "  - $_" }) -join "`n"
    $confirm = [Windows.MessageBox]::Show(
        "This will automatically download and install the missing build tools using Windows Package Manager:`n`n$missingBullets`n`nMicrosoft C++ Build Tools can take 3-8 minutes, and Windows may ask for permission (UAC). Continue?",
        "Install Missing Build Requirements",
        "YesNo",
        "Question"
    )
    if ($confirm -ne [Windows.MessageBoxResult]::Yes) { return }

    try {
        $BtnInstallDeps.IsEnabled = $false
        $BtnInstallDeps.Content = "Installing..."
        $BtnBuild.IsEnabled = $false
        $BtnRecheckDeps.IsEnabled = $false

        $logQueue = New-Object 'System.Collections.Concurrent.ConcurrentQueue[string]'
        $progState = [hashtable]::Synchronized(@{
            Percent          = 0.0
            Stage            = "Starting requirement setup..."
            StartedAtUtc     = [DateTime]::UtcNow
            StageStartUtc    = [DateTime]::UtcNow
            StageMinPct      = 0.0
            StageMaxPct      = 5.0
            StageEstSec      = 5.0
            TotalEstSec      = 330.0
            CratesCompiled   = 0
            SubStatus        = "Initializing..."
            SubStepStartUtc  = [DateTime]::UtcNow
            SubProcInfo      = ""
            SubIndeterminate = $true
            SubPercent       = 0.0
            CompilingMain    = $false
            LinkingStarted   = $false
            ActivePid        = 0
        })
        $BuildProgressBar.Foreground = $brushProgRun
        $TxtBuildPercent.Foreground = $brushProgRun
        $BuildProgressBar.Value = 0
        $TxtBuildPercent.Text = "0%"
        $SubProgressBar.IsIndeterminate = $true
        $TxtSubStatus.Text = "Initializing..."
        $TxtSubMeta.Text = "In step: 00:00"
        $SubStatusStrip.Visibility = [Windows.Visibility]::Visible
        $rs = [runspacefactory]::CreateRunspace()
        $rs.Open()
        $ps = [powershell]::Create()
        $ps.Runspace = $rs

        $null = $ps.AddScript($BuildEngineScript)
        $null = $ps.AddScript({
            param($WorkDir, $LogQueue, $ProgState)
            Invoke-InstallPrerequisites -WorkingDirectory $WorkDir -LogQueue $LogQueue -ProgressState $ProgState
        }).AddArgument($ProjectRoot).AddArgument($logQueue).AddArgument($progState)

        $handle = $ps.BeginInvoke()
        $script:InstallState = @{
            Runspace      = $rs
            PowerShell    = $ps
            Handle        = $handle
            LogQueue      = $logQueue
            ProgressState = $progState
        }
        $InstallTimer.Start()
    } catch {
        $SubStatusStrip.Visibility = [Windows.Visibility]::Collapsed
        $BtnBuild.IsEnabled = $true
        $BtnRecheckDeps.IsEnabled = $true
        & $RefreshPrerequisites
        & $AppendLog "ERROR: $($_.Exception.Message)"
        [Windows.MessageBox]::Show($_.Exception.Message, "Requirement Setup Failed", "OK", "Error") | Out-Null
    }
})

$BuildTimer = New-Object System.Windows.Threading.DispatcherTimer
$BuildTimer.Interval = [TimeSpan]::FromMilliseconds(80)
$BuildTimer.Add_Tick({
    $st = $script:BuildState
    if ($null -eq $st) { return }

    $line = $null
    while ($st.LogQueue.TryDequeue([ref]$line)) {
        & $AppendLog $line
    }
    & $UpdateProgressUi $st.ProgressState

    if ($st.Handle.IsCompleted) {
        $BuildTimer.Stop()
        $elapsedFinal = Format-BuildDuration (([DateTime]::UtcNow - $st.ProgressState.StartedAtUtc).TotalSeconds)
        try {
            $res = $st.PowerShell.EndInvoke($st.Handle)
            while ($st.LogQueue.TryDequeue([ref]$line)) {
                & $AppendLog $line
            }
            if ($st.PowerShell.HadErrors) {
                $errMsg = ($st.PowerShell.Streams.Error | ForEach-Object { $_.ToString() }) -join "`n"
                $BuildProgressBar.Foreground = $brushErr
                $TxtBuildPercent.Foreground = $brushErr
                $TxtBuildStage.Text = "Build failed"
                $TxtBuildEta.Text = "Elapsed $elapsedFinal"
                & $AppendLog "ERROR: $errMsg"
                [Windows.MessageBox]::Show($errMsg, "Custom Build Failed", "OK", "Error") | Out-Null
            } else {
                $BuildProgressBar.Value = 100
                $BuildProgressBar.Foreground = $brushOk
                $TxtBuildPercent.Text = "100%"
                $TxtBuildPercent.Foreground = $brushOk
                $TxtBuildStage.Text = "Build complete!"
                $TxtBuildEta.Text = "Completed in $elapsedFinal"
                $outInfo = $res | Select-Object -Last 1
                if ($outInfo -and $outInfo.SetupPath) {
                    [Windows.MessageBox]::Show(
                        "Custom installer created in $elapsedFinal!`n`n$($outInfo.SetupPath)`n`nStack Code: $($outInfo.StackCode)",
                        "RustCoreWatch Custom Builder",
                        "OK",
                        "Information"
                    ) | Out-Null
                }
            }
        } catch {
            $BuildProgressBar.Foreground = $brushErr
            $TxtBuildPercent.Foreground = $brushErr
            $TxtBuildStage.Text = "Build failed"
            $TxtBuildEta.Text = "Elapsed $elapsedFinal"
            & $AppendLog "ERROR: $($_.Exception.Message)"
            [Windows.MessageBox]::Show($_.Exception.Message, "Custom Build Failed", "OK", "Error") | Out-Null
        } finally {
            $SubStatusStrip.Visibility = [Windows.Visibility]::Collapsed
            $st.PowerShell.Dispose()
            $st.Runspace.Dispose()
            $script:BuildState = $null
            $BtnBuild.IsEnabled = $true
            $BtnBuild.Content = "Build Custom Installer"
            $BtnRecheckDeps.IsEnabled = $true
            & $RefreshPrerequisites
        }
    }
})

$BtnBuild.Add_Click({
    if ($null -ne $script:BuildState -or $null -ne $script:InstallState) { return }
    & $RefreshPrerequisites
    if (-not $script:LastPrereqs.AllReady) {
        $missingBullets = ($script:LastPrereqs.MissingNames | ForEach-Object { "  - $_" }) -join "`n"
        [Windows.MessageBox]::Show(
            "This PC is missing required build tools:`n`n$missingBullets`n`nClick 'Install Missing Requirements' in the right panel to install them automatically.",
            "Missing Build Requirements",
            "OK",
            "Warning"
        ) | Out-Null
        return
    }

    try {
        $BtnBuild.IsEnabled = $false
        $BtnBuild.Content = "Building..."
        $BtnInstallDeps.IsEnabled = $false
        $BtnRecheckDeps.IsEnabled = $false

        $selected = @($ModuleCheckboxes.Keys | Where-Object { $ModuleCheckboxes[$_].IsChecked -eq $true })
        $chosenMode = if ($ChkHideUnselected.IsChecked -eq $true) { "baked" } else { "preset" }

        $timingsNow = Get-BuilderTimings $CustomDistRoot
        $warmNow = Test-Path -LiteralPath (Join-Path $ProjectRoot "target\release\RustCoreWatch.exe")
        $cargoEstInit = if ($warmNow) { [double]$timingsNow.CargoWarmSec } else { [double]$timingsNow.CargoColdSec }
        $zipEstInit   = if ($ChkZip.IsChecked -eq $true) { [double]$timingsNow.ZipSec } else { 0.0 }
        $estInit = $cargoEstInit + 4.0 + $zipEstInit + [double]$timingsNow.IsccSec + 2.0
        $progState = [hashtable]::Synchronized(@{
            Percent          = 0.0
            Stage            = "Starting custom build..."
            StartedAtUtc     = [DateTime]::UtcNow
            StageStartUtc    = [DateTime]::UtcNow
            StageMinPct      = 0.0
            StageMaxPct      = 4.0
            StageEstSec      = 2.0
            TotalEstSec      = $estInit
            CratesCompiled   = 0
            SubStatus        = "Initializing..."
            SubStepStartUtc  = [DateTime]::UtcNow
            SubProcInfo      = ""
            SubIndeterminate = $true
            SubPercent       = 0.0
            CompilingMain    = $false
            LinkingStarted   = $false
            ActivePid        = 0
        })
        $BuildProgressBar.Foreground = $brushProgRun
        $TxtBuildPercent.Foreground = $brushProgRun
        $BuildProgressBar.Value = 0
        $TxtBuildPercent.Text = "0%"
        $TxtBuildStage.Text = "Starting custom build..."
        $TxtBuildEta.Text = "Elapsed 00:00  |  Est. ~$(Format-BuildDuration $estInit) left"
        $SubProgressBar.IsIndeterminate = $true
        $TxtSubStatus.Text = "Initializing..."
        $TxtSubMeta.Text = "In step: 00:00"
        $SubStatusStrip.Visibility = [Windows.Visibility]::Visible

        $logQueue = New-Object 'System.Collections.Concurrent.ConcurrentQueue[string]'
        $rs = [runspacefactory]::CreateRunspace()
        $rs.Open()
        $ps = [powershell]::Create()
        $ps.Runspace = $rs

        $null = $ps.AddScript($BuildEngineScript)
        $null = $ps.AddScript({
            param($Ctx, $SelectedIds, $BuildMode, $RawTag, $WithFleetAgent, $WithSensors, $WithPawnIo, $WithPortableZip, $AdminDefault, $LogQueue, $ProgState)
            Invoke-CustomBuild `
                -Ctx $Ctx `
                -SelectedIds $SelectedIds `
                -BuildMode $BuildMode `
                -RawTag $RawTag `
                -WithFleetAgent $WithFleetAgent `
                -WithSensors $WithSensors `
                -WithPawnIo $WithPawnIo `
                -WithPortableZip $WithPortableZip `
                -AdminDefault $AdminDefault `
                -LogQueue $LogQueue `
                -ProgressState $ProgState
        }).AddArgument($BuilderContext).AddArgument($selected).AddArgument($chosenMode).AddArgument($OutputTagBox.Text).AddArgument($ChkAgent.IsChecked -eq $true).AddArgument($ChkSensors.IsChecked -eq $true).AddArgument($ChkPawnIo.IsChecked -eq $true).AddArgument($ChkZip.IsChecked -eq $true).AddArgument($ChkAdmin.IsChecked -eq $true).AddArgument($logQueue).AddArgument($progState)

        $handle = $ps.BeginInvoke()
        $script:BuildState = @{
            Runspace      = $rs
            PowerShell    = $ps
            Handle        = $handle
            LogQueue      = $logQueue
            ProgressState = $progState
        }
        $BuildTimer.Start()
    } catch {
        $SubStatusStrip.Visibility = [Windows.Visibility]::Collapsed
        $BtnBuild.IsEnabled = $true
        $BtnBuild.Content = "Build Custom Installer"
        $BtnRecheckDeps.IsEnabled = $true
        & $RefreshPrerequisites
        & $AppendLog "ERROR: $($_.Exception.Message)"
        [Windows.MessageBox]::Show($_.Exception.Message, "Custom Build Failed", "OK", "Error") | Out-Null
    }
})

$window.Add_Closing({
    param($s, $e)
    $active = if ($null -ne $script:BuildState) { $script:BuildState } elseif ($null -ne $script:InstallState) { $script:InstallState } else { $null }
    if ($null -eq $active) { return }
    $ans = [Windows.MessageBox]::Show(
        "A build or requirement installation is still running.`n`nStop it and close the builder?",
        "Operation In Progress",
        "YesNo",
        "Warning"
    )
    if ($ans -ne [Windows.MessageBoxResult]::Yes) {
        $e.Cancel = $true
        return
    }
    try { $BuildTimer.Stop() } catch {}
    try { $InstallTimer.Stop() } catch {}
    try {
        $activePid = [int]$active.ProgressState.ActivePid
        if ($activePid -gt 0) {
            Start-Process -FilePath "taskkill.exe" -ArgumentList @("/PID", "$activePid", "/T", "/F") -WindowStyle Hidden -Wait -ErrorAction SilentlyContinue
        }
    } catch {}
    try { $active.PowerShell.Dispose() } catch {}
    try { $active.Runspace.Dispose() } catch {}
    $script:BuildState = $null
    $script:InstallState = $null
})

& $SyncSelectionUi
& $SyncOutputPreview
& $RefreshPrerequisites
if ($script:LastPrereqs.AllReady) {
    & $AppendLog "Ready. All build tools detected. Select modules or a preset, then click 'Build Custom Installer'."
} else {
    & $AppendLog "Missing build tools: $($script:LastPrereqs.MissingNames -join ', '). Click 'Install Missing Requirements' to install them automatically."
}
$null = $window.ShowDialog()

<#
.SYNOPSIS
  T0 Windows test-execution proxy (PRD 7A). Windows only launches / relays / reports;
  the real pytest / emulator / server processes run inside WSL.

.EXAMPLE
  .\proxy.ps1 -Command doctor
  .\proxy.ps1 -Command test -Target tests/test_emerald_states.py
  .\proxy.ps1 -Command serve -Port 8000 [-EnableTcpRelay]
  .\proxy.ps1 -Command stop -Port 8000
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][ValidateSet('doctor', 'test', 'serve', 'stop')][string]$Command,
    [string]$Distro = 'Ubuntu',
    [string]$RepoPath = '',
    [string]$WslPython = 'python3',
    [int]$Port = 8000,
    [string]$Target = '',
    [string[]]$PytestArgs = @(),
    [string]$ConfigPath = '',
    [switch]$EnableTcpRelay
)

$ErrorActionPreference = 'Stop'
$ExpectedRomSha1 = 'f3ae088181bf583e55daf962a92bb46f4f1d07b7'
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path

# ---- config file (optional) -------------------------------------------------
if ($ConfigPath -and (Test-Path $ConfigPath)) {
    $cfg = Get-Content -Raw -Path $ConfigPath | ConvertFrom-Json
    if ($cfg.distro -and -not $PSBoundParameters.ContainsKey('Distro')) { $Distro = $cfg.distro }
    if ($cfg.repoPath -and -not $PSBoundParameters.ContainsKey('RepoPath')) { $RepoPath = $cfg.repoPath }
    if ($cfg.wslPython -and -not $PSBoundParameters.ContainsKey('WslPython')) { $WslPython = $cfg.wslPython }
    if ($cfg.port -and -not $PSBoundParameters.ContainsKey('Port')) { $Port = [int]$cfg.port }
}
if (-not $RepoPath) { $RepoPath = (Resolve-Path (Join-Path $ScriptDir '..\..')).Path }
$RepoPath = (Resolve-Path $RepoPath).Path

# ---- helpers ----------------------------------------------------------------
function Write-Item([string]$Level, [string]$Name, [string]$Detail) {
    $color = switch ($Level) { 'PASS' { 'Green' } 'WARN' { 'Yellow' } default { 'Red' } }
    Write-Host ("[{0}] {1} - {2}" -f $Level, $Name, $Detail) -ForegroundColor $color
}

function ConvertTo-WslPath([string]$WinPath) {
    # C:\Users\a b\x -> /mnt/c/Users/a b/x  (pure string conversion, no wsl.exe needed)
    $full = [System.IO.Path]::GetFullPath($WinPath)
    if ($full -match '^([A-Za-z]):\\(.*)$') {
        return ('/mnt/' + $Matches[1].ToLower() + '/' + ($Matches[2] -replace '\\', '/'))
    }
    throw "Cannot convert to WSL path: $WinPath"
}

function ConvertTo-BashQuoted([string]$s) { return "'" + ($s -replace "'", "'\''") + "'" }

function Invoke-WslRaw([string[]]$WslArgs) {
    # wsl.exe management output is UTF-16LE
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = 'wsl.exe'
    $psi.Arguments = ($WslArgs -join ' ')
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.UseShellExecute = $false
    $psi.StandardOutputEncoding = [System.Text.Encoding]::Unicode
    $psi.StandardErrorEncoding = [System.Text.Encoding]::Unicode
    $p = [System.Diagnostics.Process]::Start($psi)
    $out = $p.StandardOutput.ReadToEnd()
    $err = $p.StandardError.ReadToEnd()
    $p.WaitForExit()
    return [pscustomobject]@{ Code = $p.ExitCode; Out = $out; Err = $err }
}

function Test-WslAvailable {
    if (-not (Get-Command wsl.exe -ErrorAction SilentlyContinue)) { return 'missing-exe' }
    $r = Invoke-WslRaw @('-l', '-q')
    $names = @($r.Out -split "`r?`n" | ForEach-Object { ($_ -replace "`0", '').Trim() } | Where-Object { $_ })
    if ($r.Code -ne 0 -or $names.Count -eq 0) { return 'no-distro' }
    if ($names -notcontains $Distro) { return 'distro-not-found' }
    return 'ok'
}

function Find-Rom {
    foreach ($rel in @('Emerald-GBAdvance\rom.gba', 'rom.gba')) {
        $p = Join-Path $RepoPath $rel
        if (Test-Path $p) { return $p }
    }
    return $null
}

function Write-ProxyLog([string]$Line) {
    $dir = Join-Path $env:TEMP 'win-test-proxy'
    if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Path $dir | Out-Null }
    $stamp = (Get-Date).ToString('o')
    Add-Content -Path (Join-Path $dir 'proxy.log') -Value "$stamp $Line"
}

function Invoke-WslBash([string]$BashCmd) {
    Write-ProxyLog "wsl -d $Distro -- bash -lc <$BashCmd>"
    & wsl.exe -d $Distro -- bash -lc $BashCmd | Out-Host
    return $LASTEXITCODE
}

# ---- commands ---------------------------------------------------------------
function Invoke-Doctor {
    $failed = 0
    $wslState = Test-WslAvailable
    switch ($wslState) {
        'ok'               { Write-Item PASS 'wsl' "distro '$Distro' available" }
        'missing-exe'      { Write-Item FAIL 'wsl' 'wsl.exe not found (install WSL: wsl --install)'; $failed++ }
        'no-distro'        { Write-Item FAIL 'wsl' 'WSL has no installed distro (run: wsl --install -d Ubuntu)'; $failed++ }
        'distro-not-found' { Write-Item FAIL 'wsl' "distro '$Distro' not found (check: wsl -l -v)"; $failed++ }
    }

    Write-Item PASS 'repo' $RepoPath
    try { Write-Item PASS 'wsl-path' (ConvertTo-WslPath $RepoPath) }
    catch { Write-Item FAIL 'wsl-path' $_.Exception.Message; $failed++ }

    $rom = Find-Rom
    if (-not $rom) {
        Write-Item FAIL 'rom' 'rom.gba not found (looked at Emerald-GBAdvance\rom.gba and rom.gba)'
        $failed++
    }
    else {
        $sha = (Get-FileHash -Algorithm SHA1 -Path $rom).Hash.ToLower()
        if ($sha -eq $ExpectedRomSha1) { Write-Item PASS 'rom' "$rom sha1=$sha" }
        else { Write-Item FAIL 'rom' "$rom sha1=$sha (expected $ExpectedRomSha1)"; $failed++ }
    }

    if ($wslState -eq 'ok') {
        $repoWsl = ConvertTo-BashQuoted (ConvertTo-WslPath $RepoPath)
        $rc = Invoke-WslBash "cd $repoWsl && $WslPython --version"
        if ($rc -eq 0) { Write-Item PASS 'wsl-python' $WslPython } else { Write-Item FAIL 'wsl-python' "$WslPython not runnable in WSL"; $failed++ }
        foreach ($mod in @('mgba', 'pytest', 'fastapi')) {
            $rc = Invoke-WslBash "cd $repoWsl && $WslPython -c 'import $mod'"
            if ($rc -eq 0) { Write-Item PASS "py:$mod" 'importable in WSL' }
            elseif ($mod -eq 'mgba') { Write-Item FAIL "py:$mod" 'mGBA python binding missing in WSL'; $failed++ }
            else { Write-Item WARN "py:$mod" 'not importable in WSL' }
        }
    }
    else {
        Write-Item WARN 'wsl-python' 'skipped (WSL unavailable)'
    }
    Write-Host "doctor finished: $failed failure(s)"
    return $(if ($failed -eq 0) { 0 } else { 1 })
}

function Invoke-Test {
    if ((Test-WslAvailable) -ne 'ok') { Write-Item FAIL 'wsl' 'WSL/distro unavailable; run doctor'; return 2 }
    $repoWsl = ConvertTo-BashQuoted (ConvertTo-WslPath $RepoPath)
    $parts = @("$WslPython -m pytest")
    if ($Target) { $parts += (ConvertTo-BashQuoted $Target) }
    foreach ($a in $PytestArgs) { $parts += (ConvertTo-BashQuoted $a) }
    $cmd = "cd $repoWsl && " + ($parts -join ' ')
    $start = Get-Date
    $rc = Invoke-WslBash $cmd
    Write-ProxyLog "test exit=$rc start=$($start.ToString('o')) end=$((Get-Date).ToString('o'))"
    return $rc
}

function Get-PidFile { Join-Path $env:TEMP "win-test-proxy-$Port.pid" }

function Invoke-Stop {
    $pf = Get-PidFile
    if (-not (Test-Path $pf)) { Write-Host 'no proxy-started server recorded'; return 0 }
    $info = Get-Content -Raw $pf | ConvertFrom-Json
    if ($info.wslPid) {
        Invoke-WslBash "kill $($info.wslPid) 2>/dev/null; sleep 1; kill -9 $($info.wslPid) 2>/dev/null; true" | Out-Null
    }
    if ($info.relayPid) { Stop-Process -Id $info.relayPid -Force -ErrorAction SilentlyContinue }
    Remove-Item $pf -Force
    Write-Host "stopped proxy-started server on port $Port"
    return 0
}

function Invoke-Serve {
    if ((Test-WslAvailable) -ne 'ok') { Write-Item FAIL 'wsl' 'WSL/distro unavailable; run doctor'; return 2 }
    $rom = Find-Rom
    if (-not $rom) { Write-Item FAIL 'rom' 'rom.gba not found'; return 3 }
    $repoWsl = ConvertTo-BashQuoted (ConvertTo-WslPath $RepoPath)
    $romWsl = ConvertTo-BashQuoted (ConvertTo-WslPath $rom)
    $pidTxt = "/tmp/win-test-proxy-$Port.pid"
    $startCmd = "cd $repoWsl && ROM_PATH=$romWsl nohup $WslPython -m server.app --port $Port > /tmp/win-test-proxy-$Port.log 2>&1 & echo `$! > $pidTxt; cat $pidTxt"
    $rcStart = Invoke-WslBash $startCmd
    if ($rcStart -ne 0) { Write-Item FAIL 'serve' 'failed to start WSL server'; return 4 }
    $wslPid = (& wsl.exe -d $Distro -- bash -lc "cat $pidTxt").Trim()
    @{ wslPid = $wslPid; relayPid = $null; port = $Port } | ConvertTo-Json | Set-Content (Get-PidFile)
    try {
        $ok = $false
        for ($i = 0; $i -lt 60; $i++) {
            try {
                $r = Invoke-WebRequest -UseBasicParsing -Uri "http://127.0.0.1:$Port/health" -TimeoutSec 2
                if ($r.StatusCode -eq 200) { $ok = $true; break }
            } catch { Start-Sleep -Seconds 1 }
        }
        if (-not $ok) { Write-Item FAIL 'health' "server did not become healthy on :$Port"; return 5 }
        Write-Item PASS 'health' "http://127.0.0.1:$Port/stream"
        if ($EnableTcpRelay) {
            Write-Item WARN 'relay' 'TCP relay binds 127.0.0.1 only; WSL2 localhost forwarding normally makes it unnecessary'
        }
        Write-Host 'serving; press Ctrl+C to stop'
        while ($true) { Start-Sleep -Seconds 2 }
    }
    finally {
        Invoke-Stop | Out-Null
    }
}

$code = 0
switch ($Command) {
    'doctor' { $code = Invoke-Doctor }
    'test'   { $code = Invoke-Test }
    'serve'  { $code = Invoke-Serve }
    'stop'   { $code = Invoke-Stop }
}
exit $code

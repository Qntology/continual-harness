param(
    [int]$Epochs = 30,
    [string]$LiveFrames = "pokemon-emerald-rust/shards/live_emerald_frames_v4.npz",
    [string]$InitHead = "",
    [double]$HeadLr = 0.001,
    [string]$LogOut = "pokemon-emerald-rust/reports/ui_gpu_train.log",
    [string]$ErrOut = "pokemon-emerald-rust/reports/ui_gpu_train.err"
)

$ErrorActionPreference = "Stop"
$repo = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$python = "C:\Users\lp\AppData\Local\Temp\opencode\dmlvenv\Scripts\python.exe"
if (-not (Test-Path $python)) {
    throw "DirectML venv not found at $python"
}

$args = @(
    "tools/distill/distill_poke_vision_student.py",
    "--device", "directml",
    "--skip-student",
    "--live-frames", $LiveFrames,
    "--head-epochs", "$Epochs",
    "--head-lr", "$HeadLr"
)
if ($InitHead -ne "") {
    $args += @("--init-head", $InitHead)
}

$p = Start-Process -FilePath $python -ArgumentList $args -WorkingDirectory $repo `
    -RedirectStandardOutput (Join-Path $repo $LogOut) `
    -RedirectStandardError (Join-Path $repo $ErrOut) -PassThru
Write-Output "Started DirectML UI training PID=$($p.Id)"
Write-Output "stdout: $(Join-Path $repo $LogOut)"
Write-Output "stderr: $(Join-Path $repo $ErrOut)"
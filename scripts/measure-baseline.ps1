# Measures Vectra Windows desktop startup time and idle memory baseline.
param(
    [Parameter(Mandatory = $true)]
    [string]$ExePath,
    [int]$WarmupSeconds = 5
)

$ErrorActionPreference = 'Stop'

if (-not (Test-Path $ExePath)) {
    throw "Executable not found: $ExePath"
}

$sw = [System.Diagnostics.Stopwatch]::StartNew()
$proc = Start-Process -FilePath $ExePath -PassThru

# Wait until main window handle is created
$windowReadyMs = -1
for ($i = 0; $i -lt 200; $i++) {
    Start-Sleep -Milliseconds 50
    $proc.Refresh()
    if ($proc.HasExited) {
        throw "Process exited unexpectedly with code $($proc.ExitCode)"
    }
    if ($proc.MainWindowHandle -ne [IntPtr]::Zero) {
        $windowReadyMs = $sw.ElapsedMilliseconds
        break
    }
}

Start-Sleep -Seconds $WarmupSeconds
$proc.Refresh()

$mainWsMB = [math]::Round($proc.WorkingSet64 / 1MB, 2)
$mainPrivMB = [math]::Round($proc.PrivateMemorySize64 / 1MB, 2)

# Find child WebView2 processes owned by this Vectra PID
$wv2Children = Get-CimInstance Win32_Process | Where-Object {
    $_.Name -eq 'msedgewebview2.exe' -and $_.ParentProcessId -eq $proc.Id
}
$wv2TreeIds = New-Object System.Collections.Generic.HashSet[int]
foreach ($c in $wv2Children) { [void]$wv2TreeIds.Add([int]$c.ProcessId) }
# Include grandchildren of WebView2 manager
$allProcs = Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'msedgewebview2.exe' }
foreach ($p in $allProcs) {
    if ($wv2TreeIds.Contains([int]$p.ParentProcessId)) {
        [void]$wv2TreeIds.Add([int]$p.ProcessId)
    }
}

$wv2WsBytes = 0
$wv2PrivBytes = 0
foreach ($id in $wv2TreeIds) {
    $gp = Get-Process -Id $id -ErrorAction SilentlyContinue
    if ($gp) {
        $wv2WsBytes += $gp.WorkingSet64
        $wv2PrivBytes += $gp.PrivateMemorySize64
    }
}
$wv2WsMB = [math]::Round($wv2WsBytes / 1MB, 2)
$wv2PrivMB = [math]::Round($wv2PrivBytes / 1MB, 2)
$totalPrivMB = [math]::Round($mainPrivMB + $wv2PrivMB, 2)

[PSCustomObject]@{
    Executable        = (Split-Path $ExePath -Leaf)
    BinarySizeMB      = [math]::Round((Get-Item $ExePath).Length / 1MB, 2)
    MainWindowReadyMs = $windowReadyMs
    VectraPrivateMB   = $mainPrivMB
    WebView2Count     = $wv2TreeIds.Count
    WebView2PrivateMB = $wv2PrivMB
    TotalPrivateMB    = $totalPrivMB
    TotalWorkingSetMB = [math]::Round($mainWsMB + $wv2WsMB, 2)
    MainWindowTitle   = $proc.MainWindowTitle
} | Format-List

# Cleanly close window after measurement
$null = $proc.CloseMainWindow()
if (-not $proc.WaitForExit(3000)) {
    Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
}
Write-Output "Cleanly closed test instance."

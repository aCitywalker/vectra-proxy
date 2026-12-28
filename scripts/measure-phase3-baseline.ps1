# Measures Phase 3 real memory & CPU baseline for Vectra + running Mihomo v1.19.36 core.
$ErrorActionPreference = 'Stop'

$vectraExe = "F:\personal\clash\vectra-proxy\src-tauri\target\release\vectra.exe"
$mihomoExe = Join-Path $env:APPDATA "app.vectra.proxy\core\mihomo.exe"

Write-Output "=== 1. Vectra Desktop Baseline ==="
powershell -ExecutionPolicy Bypass -File "F:\personal\clash\vectra-proxy\scripts\measure-baseline.ps1" -ExePath $vectraExe -WarmupSeconds 4

Write-Output "=== 2. Running Mihomo v1.19.36 Idle Memory & CPU Baseline ==="
$tmpDir = Join-Path $env:TEMP "vectra-mihomo-bench"
New-Item -ItemType Directory -Force -Path $tmpDir | Out-Null
$cfg = Join-Path $tmpDir "bench.yaml"
@"
mixed-port: 17899
allow-lan: false
bind-address: 127.0.0.1
mode: rule
log-level: info
external-controller: 127.0.0.1:19199
secret: "bench-secret-001"
proxies:
  - name: "SampleNode"
    type: http
    server: 127.0.0.1
    port: 7890
proxy-groups:
  - name: "Proxy"
    type: select
    proxies:
      - "SampleNode"
      - "DIRECT"
rules:
  - MATCH,Proxy
"@ | Set-Content -Path $cfg -Encoding UTF8

$proc = Start-Process -FilePath $mihomoExe -ArgumentList @("-d", $tmpDir, "-f", $cfg) -WindowStyle Hidden -PassThru
try {
  Start-Sleep -Seconds 2
  $cpuStart = (Get-Process -Id $proc.Id).TotalProcessorTime.TotalSeconds
  Start-Sleep -Seconds 5
  $gp = Get-Process -Id $proc.Id
  $cpuEnd = $gp.TotalProcessorTime.TotalSeconds
  $cores = [Environment]::ProcessorCount
  $avgCpuPct = [math]::Round((($cpuEnd - $cpuStart) / (5.0 * $cores)) * 100.0, 2)

  [PSCustomObject]@{
    CoreBinarySizeMB  = [math]::Round((Get-Item $mihomoExe).Length / 1MB, 2)
    MihomoPrivateMB   = [math]::Round($gp.PrivateMemorySize64 / 1MB, 2)
    MihomoWorkingSetMB = [math]::Round($gp.WorkingSet64 / 1MB, 2)
    IdleAvgCpuPercent = $avgCpuPct
  } | Format-List
} finally {
  Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
  Start-Sleep -Milliseconds 300
  Remove-Item -Path $tmpDir -Recurse -Force -ErrorAction SilentlyContinue
}

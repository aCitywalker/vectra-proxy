# Generates Vectra geometric brand icons (PNG + multi-resolution Windows ICO)
# Matches resources/icons/vectra-logo.svg geometry identically.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
$resIcons = Join-Path $root "resources\icons"
$tauriIcons = Join-Path $root "src-tauri\icons"
New-Item -ItemType Directory -Force -Path $resIcons, $tauriIcons | Out-Null

function Render-VectraBitmap {
    param(
        [int]$Size,
        [bool]$WithBackground = $true,
        [bool]$ConnectedDot = $true
    )
    $bmp = New-Object System.Drawing.Bitmap($Size, $Size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.Clear([System.Drawing.Color]::Transparent)

    $s = [float]$Size / 128.0

    if ($WithBackground) {
        $radius = 28.0 * $s
        $d = $radius * 2.0
        $path = New-Object System.Drawing.Drawing2D.GraphicsPath
        $path.AddArc(0, 0, $d, $d, 180, 90)
        $path.AddArc($Size - $d, 0, $d, $d, 270, 90)
        $path.AddArc($Size - $d, $Size - $d, $d, $d, 0, 90)
        $path.AddArc(0, $Size - $d, $d, $d, 90, 90)
        $path.CloseFigure()
        $bgBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 24, 32, 50))
        $g.FillPath($bgBrush, $path)
        $bgBrush.Dispose()
        $path.Dispose()
    }

    # Left wing of geometric V
    $leftPts = [System.Drawing.PointF[]]@(
        (New-Object System.Drawing.PointF((30.0 * $s), (34.0 * $s))),
        (New-Object System.Drawing.PointF((50.5 * $s), (34.0 * $s))),
        (New-Object System.Drawing.PointF((64.0 * $s), (68.5 * $s))),
        (New-Object System.Drawing.PointF((53.8 * $s), (92.0 * $s)))
    )
    $leftBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 59, 111, 216))
    $g.FillPolygon($leftBrush, $leftPts)
    $leftBrush.Dispose()

    # Right wing of geometric V
    $rightPts = [System.Drawing.PointF[]]@(
        (New-Object System.Drawing.PointF((98.0 * $s), (34.0 * $s))),
        (New-Object System.Drawing.PointF((77.5 * $s), (34.0 * $s))),
        (New-Object System.Drawing.PointF((53.8 * $s), (92.0 * $s))),
        (New-Object System.Drawing.PointF((71.2 * $s), (92.0 * $s)))
    )
    $rightBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 123, 166, 255))
    $g.FillPolygon($rightBrush, $rightPts)
    $rightBrush.Dispose()

    if ($ConnectedDot) {
        $dotBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 52, 211, 153))
        $cx = 94.0 * $s
        $cy = 92.0 * $s
        $r = 7.0 * $s
        $g.FillEllipse($dotBrush, $cx - $r, $cy - $r, $r * 2.0, $r * 2.0)
        $dotBrush.Dispose()
    }

    $g.Dispose()
    return $bmp
}

function Save-Png {
    param([System.Drawing.Bitmap]$Bmp, [string]$Path)
    $Bmp.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
    $Bmp.Dispose()
}

function Write-MultiResIco {
    param([int[]]$Sizes, [string]$OutPath)
    $pngStreams = @()
    foreach ($sz in $Sizes) {
        $bmp = Render-VectraBitmap -Size $sz -WithBackground $true -ConnectedDot ($sz -ge 24)
        $ms = New-Object System.IO.MemoryStream
        $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
        $bmp.Dispose()
        $pngStreams += ,@($sz, $ms.ToArray())
        $ms.Dispose()
    }

    $fs = [System.IO.File]::Open($OutPath, [System.IO.FileMode]::Create)
    $bw = New-Object System.IO.BinaryWriter($fs)
    # ICONDIR header
    $bw.Write([UInt16]0)
    $bw.Write([UInt16]1)
    $bw.Write([UInt16]$pngStreams.Count)

    $offset = 6 + (16 * $pngStreams.Count)
    foreach ($entry in $pngStreams) {
        $sz = $entry[0]
        $bytes = $entry[1]
        $dim = if ($sz -ge 256) { [Byte]0 } else { [Byte]$sz }
        $bw.Write($dim)          # width
        $bw.Write($dim)          # height
        $bw.Write([Byte]0)       # color count
        $bw.Write([Byte]0)       # reserved
        $bw.Write([UInt16]1)     # planes
        $bw.Write([UInt16]32)    # bit count
        $bw.Write([UInt32]$bytes.Length)
        $bw.Write([UInt32]$offset)
        $offset += $bytes.Length
    }
    foreach ($entry in $pngStreams) {
        $bw.Write($entry[1])
    }
    $bw.Dispose()
    $fs.Dispose()
}

# Generate master PNG + required Tauri icons + tray icons
Save-Png (Render-VectraBitmap -Size 1024 -WithBackground $true -ConnectedDot $true) (Join-Path $resIcons "vectra-icon-1024.png")
Save-Png (Render-VectraBitmap -Size 32 -WithBackground $true -ConnectedDot $true) (Join-Path $tauriIcons "32x32.png")
Save-Png (Render-VectraBitmap -Size 128 -WithBackground $true -ConnectedDot $true) (Join-Path $tauriIcons "128x128.png")
Save-Png (Render-VectraBitmap -Size 256 -WithBackground $true -ConnectedDot $true) (Join-Path $tauriIcons "128x128@2x.png")
Save-Png (Render-VectraBitmap -Size 32 -WithBackground $true -ConnectedDot $true) (Join-Path $tauriIcons "tray-connected.png")
Save-Png (Render-VectraBitmap -Size 32 -WithBackground $true -ConnectedDot $false) (Join-Path $tauriIcons "tray-disconnected.png")
Write-MultiResIco -Sizes @(16, 24, 32, 48, 64, 128, 256) -OutPath (Join-Path $tauriIcons "icon.ico")

Write-Output "Generated Vectra icons successfully."
Get-ChildItem $tauriIcons | Select-Object Name, Length | Format-Table -AutoSize

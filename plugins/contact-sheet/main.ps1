# Kept plugin: tiles the selected images (their thumbnails) into one PNG, then imports it
# through Kept's local API.
Add-Type -AssemblyName System.Drawing
$ErrorActionPreference = "Stop"
[Console]::InputEncoding = [Text.Encoding]::UTF8
[Console]::OutputEncoding = [Text.Encoding]::UTF8
# Windows PowerShell passes a parsed JSON array on as one object; a variable unrolls it.
$parsed = [Console]::In.ReadToEnd() | ConvertFrom-Json
$items = @($parsed | Where-Object { $_.thumbnail -or ($_.type -eq "image" -and $_.file) })
if ($items.Count -lt 2) { throw "Select at least two images." }
$cols = [int][Math]::Ceiling([Math]::Sqrt($items.Count))
$rows = [int][Math]::Ceiling($items.Count / $cols)
$cell = 360; $gap = 16
$w = $cols * $cell + ($cols + 1) * $gap
$h = $rows * $cell + ($rows + 1) * $gap
$sheet = New-Object System.Drawing.Bitmap ([int]$w), ([int]$h)
$g = [System.Drawing.Graphics]::FromImage($sheet)
$g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
$g.Clear([System.Drawing.Color]::FromArgb(255, 27, 27, 27))
$i = 0
$drawn = 0
foreach ($it in $items) {
    $src = if ($it.thumbnail) { $it.thumbnail } else { $it.file }
    try { $img = [System.Drawing.Image]::FromFile($src) } catch { $i++; continue }
    $k = [Math]::Min($cell / $img.Width, $cell / $img.Height)
    $dw = [int]($img.Width * $k); $dh = [int]($img.Height * $k)
    $x = $gap + ($i % $cols) * ($cell + $gap) + [int](($cell - $dw) / 2)
    $y = $gap + [int][Math]::Floor($i / $cols) * ($cell + $gap) + [int](($cell - $dh) / 2)
    $g.DrawImage($img, $x, $y, $dw, $dh)
    $img.Dispose(); $i++; $drawn++
}
$g.Dispose()
$out = Join-Path $env:TEMP ("Contact sheet " + (Get-Date -Format "yyyy-MM-dd HHmmss") + ".png")
$sheet.Save($out, [System.Drawing.Imaging.ImageFormat]::Png); $sheet.Dispose()
if (-not $env:KEPT_API) { throw "Kept's local API isn't running." }
$body = @{ paths = @($out) } | ConvertTo-Json
Invoke-RestMethod -Method Post -Uri "$env:KEPT_API/import" -ContentType "application/json" -Body $body | Out-Null
Remove-Item $out -ErrorAction SilentlyContinue
"Added a contact sheet of $drawn images"

# Kept plugin: copies the selected originals to a folder, with readable names.
Add-Type -AssemblyName System.Windows.Forms
$ErrorActionPreference = "Stop"
[Console]::InputEncoding = [Text.Encoding]::UTF8
[Console]::OutputEncoding = [Text.Encoding]::UTF8
# Windows PowerShell passes a parsed JSON array on as one object; a variable unrolls it.
$parsed = [Console]::In.ReadToEnd() | ConvertFrom-Json
$items = @($parsed | Where-Object { $_.file })
if ($items.Count -eq 0) { throw "Nothing selected has a file to export." }
$dlg = New-Object System.Windows.Forms.FolderBrowserDialog
$dlg.Description = "Export $($items.Count) file(s) to"
if ($dlg.ShowDialog() -ne [System.Windows.Forms.DialogResult]::OK) { "Export cancelled"; exit 0 }
$n = 0
foreach ($it in $items) {
    $stem = ($it.name -replace '[<>:"/\\|?*]', ' ').Trim()
    if (-not $stem) { $stem = $it.id }
    $ext = [IO.Path]::GetExtension($it.file)
    $dest = Join-Path $dlg.SelectedPath "$stem$ext"
    $k = 2
    while (Test-Path $dest) { $dest = Join-Path $dlg.SelectedPath "$stem ($k)$ext"; $k++ }
    Copy-Item -LiteralPath $it.file -Destination $dest
    $n++
}
"Exported $n file(s) to $($dlg.SelectedPath)"

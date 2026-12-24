# Kept plugin: the selected items arrive as JSON on stdin.
$ErrorActionPreference = "Stop"
[Console]::InputEncoding = [Text.Encoding]::UTF8
[Console]::OutputEncoding = [Text.Encoding]::UTF8
# Windows PowerShell passes a parsed JSON array on as one object; a variable unrolls it.
$parsed = [Console]::In.ReadToEnd() | ConvertFrom-Json
$items = @($parsed | ForEach-Object { $_ })
$lines = foreach ($it in @($items)) {
    $name = if ($it.name) { $it.name } else { "Untitled" }
    $line = switch ($it.type) {
        "link" { "[$name]($($it.url))" }
        "note" { "**$name**`n`n$($it.content)" }
        default {
            $path = ($it.file -replace '\\', '/')
            if ($it.type -eq "image") { "![$name](file:///$path)" } else { "[$name](file:///$path)" }
        }
    }
    if ($it.description) { "$line`n> $($it.description)" } else { $line }
}
Set-Clipboard -Value ($lines -join "`n`n")
$n = @($items).Count
if ($n -eq 1) { "Copied 1 item as Markdown" } else { "Copied $n items as Markdown" }

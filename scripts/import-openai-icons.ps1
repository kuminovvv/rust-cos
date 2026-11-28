param([string]$SourceRoot = (Join-Path (Split-Path -Parent $PSScriptRoot) 'target/apps-sdk-ui-reference'))
$ErrorActionPreference = 'Stop'
$revision = '0f00143c7a639906f1621fe58e1b6be7b5bea46d'
if ((git -C $SourceRoot rev-parse HEAD) -ne $revision) { throw "Expected pinned Apps SDK UI revision $revision" }
$root = Split-Path -Parent $PSScriptRoot
$dest = Join-Path $root 'apps/desktop/assets/openai-icons'
$cache = Join-Path ([Environment]::GetFolderPath('MyPictures')) 'icons/OpenAI'
New-Item -ItemType Directory -Force -Path $dest,$cache | Out-Null
$names = @('Home','Plus','Search','Sidebar','SidebarRight','ChevronLeft','Menu','Copy','Settings','Sun','Moon','ComposeEditSquare','Folder','ChevronDown','ChevronRight','ArrowUp','ArrowUpLg','Stop','DotsHorizontalMoreMenu','Storage','Desktop','File','Minus','SquareCheckboxUnchecked','X')
foreach ($name in $names) {
    $tsx = [IO.File]::ReadAllText((Join-Path $SourceRoot "src/components/Icon/svg/$name.tsx"))
    $m = [regex]::Match($tsx, '(?s)<svg\b.*?</svg>')
    if (!$m.Success) { throw "SVG missing: $name" }
    $svg = $m.Value.Replace('{...props}', '').Replace('width="1em"', 'width="24"').Replace('height="1em"', 'height="24"').Replace('currentColor', '#000000')
    $svg = $svg.Replace('<svg ', '<svg xmlns="http://www.w3.org/2000/svg" ')
    foreach ($pair in @('fillRule:fill-rule','clipRule:clip-rule','strokeWidth:stroke-width','strokeLinecap:stroke-linecap','strokeLinejoin:stroke-linejoin','clipPath:clip-path','fillOpacity:fill-opacity','strokeOpacity:stroke-opacity')) {
        $parts = $pair.Split(':')
        $svg = $svg.Replace($parts[0] + '=', $parts[1] + '=')
    }
    if ($svg.Contains('{') -or $svg.Contains('}')) { throw "Unexpected JSX in $name" }
    $xml = [xml]$svg
    if ($xml.DocumentElement.LocalName -ne 'svg') { throw "Invalid SVG: $name" }
    $file = "$name.svg"
    [IO.File]::WriteAllText((Join-Path $dest $file), $svg + "`n", (New-Object Text.UTF8Encoding($false)))
    Copy-Item -LiteralPath (Join-Path $dest $file) -Destination (Join-Path $cache $file) -Force
}
Copy-Item -LiteralPath (Join-Path $SourceRoot 'LICENSE') -Destination (Join-Path $dest 'LICENSE') -Force
Copy-Item -LiteralPath (Join-Path $dest 'LICENSE') -Destination (Join-Path $cache 'LICENSE') -Force
Write-Output "Imported $($names.Count) OpenAI icons from $revision"

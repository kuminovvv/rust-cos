$ErrorActionPreference = 'Stop'
$assets = Join-Path (Split-Path -Parent $PSScriptRoot) 'apps\desktop\assets\icons'
# Derive angular arrows only from the bundled MIT Stroke Rounded originals.
# Retain each cubic segment endpoint, replacing the curve with a straight segment.
# The original round stroke joins and caps remain unchanged.
$number = '[-+]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][-+]?\d+)?'
$cubic = "C($number)[ ,]+($number)[ ,]+($number)[ ,]+($number)[ ,]+($number)[ ,]+($number)"
foreach ($name in @('arrow-left-01','arrow-right-01','arrow-down-01','arrow-up-01','arrow-up-02')) {
    $source = Join-Path $assets "$name-stroke-rounded.svg"
    $target = Join-Path $assets "$name-angular.svg"
    $original = [IO.File]::ReadAllText($source)
    $derived = [regex]::Replace($original, $cubic, 'L$5 $6')
    if ($derived -eq $original) { throw "No curved arrow segment: $name" }
    $xml = [xml]$derived
    if ($xml.DocumentElement.LocalName -ne 'svg') { throw "Invalid derived SVG: $name" }
    [IO.File]::WriteAllText($target, "<!-- Derived from Hugeicons Stroke Rounded (MIT); cubic segments linearized. -->`n" + $derived, (New-Object Text.UTF8Encoding($false)))
}

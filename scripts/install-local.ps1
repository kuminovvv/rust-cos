$ErrorActionPreference = 'Stop'
$project = Split-Path -Parent $PSScriptRoot
$source = Join-Path $project 'target\release\rust-cos.exe'
if (!(Test-Path -LiteralPath $source -PathType Leaf)) { throw 'Run cargo build --release --locked first.' }
$install = Join-Path $env:LOCALAPPDATA 'Programs\RustCoS'
New-Item -ItemType Directory -Force -Path $install | Out-Null
$exe = Join-Path $install 'rust-cos.exe'
Copy-Item -LiteralPath $source -Destination $exe -Force
$desktop = [Environment]::GetFolderPath('Desktop')
$shortcut = Join-Path $desktop 'Rust CoS (Prototype).lnk'
$shell = New-Object -ComObject WScript.Shell
$link = $shell.CreateShortcut($shortcut)
$link.TargetPath = $exe
$link.WorkingDirectory = $install
$link.Description = 'Rust CoS - development prototype'
$link.Save()
Get-Item -LiteralPath $exe,$shortcut | Select-Object FullName,Length

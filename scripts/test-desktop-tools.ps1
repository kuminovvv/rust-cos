param([switch]$Fixture, [string]$Title)
$ErrorActionPreference = 'Stop'
if ($Fixture) {
    Add-Type -AssemblyName System.Windows.Forms
    Add-Type -AssemblyName System.Drawing
    $form = New-Object System.Windows.Forms.Form
    $form.Text = $Title
    $form.Size = New-Object System.Drawing.Size(420, 300)
    $form.StartPosition = 'CenterScreen'
    $form.BackColor = [System.Drawing.Color]::FromArgb(30, 170, 85)
    $form.ShowInTaskbar = $true
    [System.Windows.Forms.Application]::Run($form)
    exit
}

$repo = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $repo 'target\release\rust-cos.exe'
if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw 'Build release first' }
$title = 'Rust CoS synthetic window ' + [guid]::NewGuid().ToString('N')
$fixtureProcess = $null
$server = $null
try {
    $fixtureProcess = Start-Process powershell.exe -ArgumentList @('-NoProfile','-STA','-ExecutionPolicy','Bypass','-File', ('"' + $PSCommandPath + '"'),'-Fixture','-Title', ('"' + $title + '"')) -PassThru
    $info = New-Object System.Diagnostics.ProcessStartInfo
    $info.FileName = $exe
    $info.Arguments = '--desktop-mcp'
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardInput = $true
    $info.RedirectStandardOutput = $true
    $server = [System.Diagnostics.Process]::Start($info)
    $script:id = 0
    function Send-Rpc([string]$method, [hashtable]$params) {
        $script:id++
        $request = @{jsonrpc='2.0';id=$script:id;method=$method;params=$params} | ConvertTo-Json -Depth 12 -Compress
        $server.StandardInput.WriteLine($request)
        $server.StandardInput.Flush()
        $task = $server.StandardOutput.ReadLineAsync()
        if (!$task.Wait(12000)) { throw "MCP response timeout: $method" }
        if (!$task.Result) { throw 'MCP server exited' }
        $response = $task.Result | ConvertFrom-Json
        if ($response.id -ne $script:id -or $response.error) { throw "Unexpected response: $method" }
        return $response.result
    }
    function Invoke-Tool([string]$name, [hashtable]$arguments) {
        return Send-Rpc 'tools/call' @{name=$name;arguments=$arguments}
    }
    $hello = Send-Rpc 'initialize' @{protocolVersion='2025-11-25';capabilities=@{};clientInfo=@{name='desktop-smoke';version='1'}}
    if ($hello.serverInfo.name -ne 'rust-cos-desktop') { throw 'Wrong server' }
    $server.StandardInput.WriteLine('{"jsonrpc":"2.0","method":"notifications/initialized"}')
    $server.StandardInput.Flush()
    $tools = Send-Rpc 'tools/list' @{}
    if (($tools.tools | Measure-Object).Count -ne 2) { throw 'Unexpected tool count' }
    $target = $null
    for ($i=0; $i -lt 30 -and !$target; $i++) {
        $list = Invoke-Tool 'list_windows' @{}
        if ($list.isError) { throw 'Window inventory failed' }
        $target = $list.content[0].text | ConvertFrom-Json | Where-Object { $_.title -ceq $title -and $_.pid -eq $fixtureProcess.Id } | Select-Object -First 1
        if (!$target) { Start-Sleep -Milliseconds 150 }
    }
    if (!$target) { throw 'Synthetic window not found' }
    Write-Output 'PASS: actual synthetic window discovered'
    $bad = Invoke-Tool 'capture_window' @{handle=$target.handle;pid=$target.pid;title='Wrong title'}
    if (!$bad.isError) { throw 'Stale identity was not rejected' }
    Write-Output 'PASS: stale identity rejected'
    $capture = Invoke-Tool 'capture_window' @{handle=$target.handle;pid=$target.pid;title=$target.title}
    if ($capture.isError) { throw ('Capture failed: ' + $capture.content[0].text) }
    $image = $capture.content | Where-Object { $_.type -eq 'image' -and $_.mimeType -eq 'image/jpeg' } | Select-Object -First 1
    if (!$image) { throw 'No JPEG received' }
    Add-Type -AssemblyName System.Drawing
    $bytes = [Convert]::FromBase64String($image.data)
    $stream = New-Object System.IO.MemoryStream(,$bytes)
    $bitmap = [System.Drawing.Bitmap]::FromStream($stream)
    try {
        $pixel = $bitmap.GetPixel([int]($bitmap.Width/2), [int]($bitmap.Height/2))
        if ($pixel.G -lt 130 -or $pixel.R -gt 80 -or $pixel.B -gt 135) { throw 'Synthetic green surface not captured' }
        Write-Output ("PASS: actual synthetic window JPEG {0}x{1} ({2} bytes), green pixel verified" -f $bitmap.Width,$bitmap.Height,$bytes.Length)
    } finally { $bitmap.Dispose(); $stream.Dispose() }
    $fixtureProcess.CloseMainWindow() | Out-Null
    if (!$fixtureProcess.WaitForExit(5000)) { throw 'Fixture did not close' }
    $gone = Invoke-Tool 'capture_window' @{handle=$target.handle;pid=$target.pid;title=$target.title}
    if (!$gone.isError) { throw 'Closed window not rejected' }
    Write-Output 'PASS: closed window rejected'
} finally {
    if ($server) {
        $server.StandardInput.Close()
        if (!$server.WaitForExit(2000)) { $server.Kill(); $server.WaitForExit() }
        $server.Dispose()
    }
    if ($fixtureProcess -and !$fixtureProcess.HasExited) { $fixtureProcess.Kill(); $fixtureProcess.WaitForExit() }
}

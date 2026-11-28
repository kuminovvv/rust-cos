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
    $form.AutoScaleMode = [System.Windows.Forms.AutoScaleMode]::None
    $button = New-Object System.Windows.Forms.Button
    $button.Text = 'Test action'
    $button.Location = New-Object System.Drawing.Point(12,12)
    $button.Size = New-Object System.Drawing.Size(150,30)
    $button.Add_Click({ $form.BackColor = [System.Drawing.Color]::FromArgb(30,70,210) })
    $form.Controls.Add($button)
    $edit = New-Object System.Windows.Forms.TextBox
    $edit.Location = New-Object System.Drawing.Point(12,55)
    $edit.Size = New-Object System.Drawing.Size(180,25)
    $edit.Add_TextChanged({ if ($edit.Text -ceq 'RUST_COS_INPUT') { $form.BackColor = [System.Drawing.Color]::FromArgb(210,55,30) } })
    $form.Controls.Add($edit)
    $password = New-Object System.Windows.Forms.TextBox
    $password.Location = New-Object System.Drawing.Point(12,90)
    $password.Size = New-Object System.Drawing.Size(180,25)
    $password.UseSystemPasswordChar = $true
    $form.Controls.Add($password)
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
    $info.Arguments = '--desktop-control-mcp'
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardInput = $true
    $info.RedirectStandardOutput = $true
    $info.StandardOutputEncoding = [System.Text.Encoding]::UTF8
    $server = [System.Diagnostics.Process]::Start($info)
    $script:id = 0
    function Send-Rpc([string]$method, [hashtable]$params) {
        $script:id++
        $request = @{jsonrpc='2.0';id=$script:id;method=$method;params=$params} | ConvertTo-Json -Depth 12 -Compress
        $encoded = [System.Text.Encoding]::UTF8.GetBytes($request + "`n")
        $server.StandardInput.BaseStream.Write($encoded, 0, $encoded.Length)
        $server.StandardInput.BaseStream.Flush()
        $task = $server.StandardOutput.ReadLineAsync()
        if (!$task.Wait(12000)) { throw "MCP response timeout: $method" }
        if (!$task.Result) { $server.WaitForExit(2000) | Out-Null; throw "MCP server exited during $method, code $($server.ExitCode)" }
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
    if (($tools.tools | Measure-Object).Count -ne 9) { throw 'Unexpected tool count' }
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
    $identity = @{handle=$target.handle;pid=$target.pid;title=$target.title}
    function Assert-Color([string]$color) {
        $shot = Invoke-Tool 'capture_window' $identity
        if ($shot.isError) { throw 'Post-action capture failed' }
        $img = $shot.content | Where-Object {$_.type -eq 'image'} | Select-Object -First 1
        $stream = New-Object System.IO.MemoryStream(,[Convert]::FromBase64String($img.data))
        $bitmap = [System.Drawing.Bitmap]::FromStream($stream)
        try {
            $p = $bitmap.GetPixel([int]($bitmap.Width/2),[int]($bitmap.Height/2))
            if ($color -eq 'blue' -and ($p.B -lt 150 -or $p.R -gt 80)) { throw 'Button event not observed' }
            if ($color -eq 'red' -and ($p.R -lt 150 -or $p.B -gt 80)) { throw 'Text change event not observed' }
        } finally {$bitmap.Dispose();$stream.Dispose()}
    }
    $badClick = Invoke-Tool 'click_control' ($identity + @{x=300;y=180})
    if (!$badClick.isError) { throw 'Unsupported target accepted' }
    $protected = Invoke-Tool 'insert_text' ($identity + @{x=30;y=98;text='synthetic'})
    if (!$protected.isError) { throw 'Password control accepted' }
    Write-Output 'PASS: unsupported target and password control rejected'
    $activation = Invoke-Tool 'activate_window' $identity
    if ($activation.isError) { Write-Output 'LIMITATION: Windows refused foreground activation' } else { Write-Output 'PASS: foreground activation verified' }
    $clicked = Invoke-Tool 'click_control' ($identity + @{x=30;y=25})
    if ($clicked.isError) { throw ('Click failed: ' + $clicked.content[0].text) }
    Start-Sleep -Milliseconds 150
    Assert-Color 'blue'
    Write-Output 'PASS: native button click changed fixture color'
    $typed = Invoke-Tool 'insert_text' ($identity + @{x=30;y=64;text='RUST_COS_INPUT'})
    if ($typed.isError) { throw ('Text insertion failed: ' + $typed.content[0].text) }
    Start-Sleep -Milliseconds 150
    Assert-Color 'red'
    Write-Output 'PASS: native edit received exact synthetic text'
    $inventory = Invoke-Tool 'list_elements' $identity
    if ($inventory.isError) { throw ('UI Automation inventory failed: ' + $inventory.content[0].text) }
    $elements = @($inventory.content[0].text | ConvertFrom-Json)
    $uiaButton = @($elements | Where-Object { $_.kind -eq 'button' -and $_.name -ceq 'Test action' })
    $uiaEdit = @($elements | Where-Object { $_.kind -eq 'edit' })
    if ($uiaButton.Count -ne 1 -or $uiaEdit.Count -ne 1) { throw "Expected one fixture button and one non-password edit; got $($uiaButton.Count) / $($uiaEdit.Count)" }
    Write-Output 'PASS: UI Automation discovered button and non-password edit'
    # Convert the deserialized snapshot to a hashtable and alter its metadata.
    $stale = @{}
    foreach ($prop in $uiaButton[0].PSObject.Properties) { $stale[$prop.Name] = $prop.Value }
    $stale.name = 'Changed button'
    $denied = Invoke-Tool 'invoke_element' ($identity + @{element=$stale})
    if (!$denied.isError) { throw 'Stale UI Automation metadata accepted' }
    Write-Output 'PASS: stale UI Automation metadata rejected'
    $invoked = Invoke-Tool 'invoke_element' ($identity + @{element=$uiaButton[0]})
    if ($invoked.isError) { throw ('UI Automation invoke failed: ' + $invoked.content[0].text) }
    Start-Sleep -Milliseconds 150
    Assert-Color 'blue'
    Write-Output 'PASS: UI Automation button invoked'
    # Reset the existing value first, then set the marker again to observe TextChanged.
    $reset = Invoke-Tool 'set_element_text' ($identity + @{element=$uiaEdit[0];text='reset'})
    if ($reset.isError) { throw ('UI Automation reset failed: ' + $reset.content[0].text) }
    $set = Invoke-Tool 'set_element_text' ($identity + @{element=$uiaEdit[0];text='RUST_COS_INPUT'})
    if ($set.isError) { throw ('UI Automation set failed: ' + $set.content[0].text) }
    Start-Sleep -Milliseconds 150
    Assert-Color 'red'
    Write-Output 'PASS: UI Automation edit received exact replacement'
    $minimized = Invoke-Tool 'minimize_window' $identity
    if ($minimized.isError) { throw 'Minimize failed' }
    $afterMinimize = Invoke-Tool 'capture_window' $identity
    if (!$afterMinimize.isError) { throw 'Minimized window capture accepted' }
    Write-Output 'PASS: minimize and rejection of minimized capture'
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

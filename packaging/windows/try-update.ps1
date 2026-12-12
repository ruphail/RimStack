# Tries the update folder the workflow made (target\update) on this machine, the way a
# double click runs it: over a made-up install, and with a made-up token on the clipboard
# that Discord then refuses. Run under Windows PowerShell, as "Update RimStack.cmd" does.

$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..\..')
# RimStack is not opened at the end, as it is after a double click on a player's computer.
$env:RIMSTACK_UPDATE_NO_OPEN = '1'

function Expect([bool]$held, [string]$what) {
    if (-not $held) { throw "Not as expected: $what" }
    Write-Host "ok: $what"
}

function Sha([string]$path) {
    return (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
}

# A made-up install where the update looks for one, and the folder as it sits in Downloads.
$try = Join-Path ([System.IO.Path]::GetTempPath()) ('rimstack update try ' + [guid]::NewGuid().ToString('N'))
$env:LOCALAPPDATA = Join-Path $try 'local'
$installed = Join-Path $env:LOCALAPPDATA 'Programs\RimStack'
$folder = Join-Path $try 'RimStack update'
New-Item -ItemType Directory $installed, $folder | Out-Null
Copy-Item target\packaging\RimStack\* $installed
$target = Join-Path $installed 'rimstack.exe'
$built = Sha $target
# The build installed before: any other program under that name.
$older = Join-Path $env:WINDIR 'System32\whoami.exe'
Copy-Item $older $target -Force
Copy-Item target\update\* $folder
$update = Join-Path $folder 'update.ps1'
$results = Join-Path $folder 'install-result.txt'
Get-ChildItem $folder | ForEach-Object { Write-Host ("{0,10}  {1}" -f $_.Length, $_.Name) }

Write-Host ''
Write-Host '== the double click'
$said = 'x' | & cmd.exe /c (Join-Path $folder 'Update RimStack.cmd') | Out-String
Write-Host $said
Expect ((Sha $target) -eq $built) 'the build is installed'
Expect ((Sha (Join-Path $folder 'rimstack-previous.exe')) -eq (Sha $older)) 'the build before it is kept'
Expect ((Get-Content -LiteralPath $results -Raw) -match 'OK installed') 'what was done is written down'
Expect ($said -match 'All done') 'it says so'

Write-Host ''
Write-Host '== once more, with a setting to keep'
$settings = Join-Path $folder 'settings.txt'
'autoUpdates=on' | Set-Content -LiteralPath $settings -Encoding ASCII
$said = & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $update | Out-String
Write-Host $said
Expect ($LASTEXITCODE -eq 0) 'a second run ends well'
Expect ($said -match 'already installed') 'and changes nothing of the build'
Expect ($said -match 'Setting kept: autoUpdates=on') 'the setting is kept by RimStack'
Expect ((Get-Content -LiteralPath $results -Raw) -match 'OK setting autoUpdates=on') 'and written down'
'noSuchSetting=on' | Set-Content -LiteralPath $settings -Encoding ASCII
$said = & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $update | Out-String
Write-Host $said
Expect ($LASTEXITCODE -eq 3) 'a setting RimStack does not know ends with 3'
Remove-Item -LiteralPath $settings

Write-Host ''
Write-Host '== RimStack asked from a script, with no token kept'
$channel = '1311111111111111111'
$heard = Join-Path $try 'heard.txt'
$asked = Start-Process -FilePath $target -ArgumentList "--pack-discord=$channel" -Wait -PassThru -NoNewWindow -RedirectStandardError $heard -RedirectStandardOutput (Join-Path $try 'said.txt')
$said = Get-Content -LiteralPath $heard -Raw
Write-Host $said
Expect ($asked.ExitCode -eq 1) 'it ends with 1'
Expect ($said -match 'No bot token is kept for Discord') 'and says that none is kept'

Write-Host ''
Write-Host '== a token copied while the update waits'
$application = '123456789012345678'
$token = 'MTIzNDU2Nzg5MDEyMzQ1Njc4' + '.' + 'AAAAAA' + '.' + ('x' * 27)
"channel=$channel", "application=$application" | Set-Content -LiteralPath (Join-Path $folder 'discord.txt') -Encoding ASCII
Set-Clipboard -Value 'something else'
Expect (([string](Get-Clipboard -Raw)).Trim() -eq 'something else') 'this machine has a clipboard'
$copy = "Start-Sleep -Seconds 15; Set-Clipboard -Value '$token'"
Start-Process powershell.exe -WindowStyle Hidden -ArgumentList '-NoProfile', '-Command', $copy | Out-Null
$said = & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $update -Quiet -Patience 50 | Out-String
$code = $LASTEXITCODE
Write-Host $said
$written = Get-Content -LiteralPath $results -Raw
Write-Host $written
Expect ($said -match 'Copied\. Asking Discord') 'the copy was noticed'
Expect ($said -match 'That did not work: \S') 'RimStack was asked, and what it answered is shown'
Expect ($code -eq 2) 'it ends with 2: installed, Discord not connected'
Expect ($written -match 'FAILED discord') 'and that is written down'
Expect (-not ($written + $said).Contains($token)) 'the token is neither shown nor written down'
Expect (([string](Get-Clipboard -Raw)).Trim() -ne $token) 'the token is off the clipboard'
if ($said -notmatch 'Discord refused the bot.s token') {
    Write-Host 'note: Discord did not answer this machine with a refusal of the token; see above'
}

Write-Host ''
Write-Host '== a build left in the data folder, put in place by RimStack when it starts'
# The same program under a commit of its own, so that it is not the build running.
$drop = Join-Path $env:LOCALAPPDATA 'RimStack\update'
New-Item -ItemType Directory -Force $drop | Out-Null
Copy-Item -LiteralPath (Join-Path $folder 'rimstack.zip') $drop
$left = Join-Path $drop 'build.txt'
$size = (Get-Item -LiteralPath $target).Length
"commit=0000000", "sha256=$($built.ToLower())", "size=$size" | Set-Content -LiteralPath $left -Encoding ASCII
'autoUpdates=off' | Set-Content -LiteralPath (Join-Path $drop 'settings.txt') -Encoding ASCII
$kept = Join-Path $installed 'rimstack-previous.exe'
Remove-Item -LiteralPath $kept -ErrorAction SilentlyContinue
$others = @(Get-Process rimstack -ErrorAction SilentlyContinue | ForEach-Object { $_.Id })
$first = Start-Process -FilePath $target -PassThru
$deadline = (Get-Date).AddSeconds(60)
while ((Test-Path -LiteralPath $left) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 500 }
Expect (-not (Test-Path -LiteralPath $left)) 'the build left is taken'
Expect (-not (Test-Path -LiteralPath (Join-Path $drop 'rimstack.zip'))) 'with its zip'
Expect ((Sha $target) -eq $built) 'the build left is in place'
Expect (Test-Path -LiteralPath $kept) 'the build it replaced is kept beside it'
Expect ($first.WaitForExit(30000)) 'the program that found it ends'
# The settings left are kept by the build started, before it opens its window.
$deadline = (Get-Date).AddSeconds(30)
while ((Test-Path -LiteralPath (Join-Path $drop 'settings.txt')) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 500 }
Expect (-not (Test-Path -LiteralPath (Join-Path $drop 'settings.txt'))) 'the build put in place is started'
$log = Get-Content -LiteralPath (Join-Path $env:LOCALAPPDATA 'RimStack\diagnostics.log') -Raw
Write-Host (($log -split "`n") | Select-String -Pattern 'started on|put in place|kept, as it was left|left in' | Out-String)
Expect ($log -match 'build 0000000 put in place of build') 'what it did is written down'
Expect ($log -match 'setting autoUpdates=off kept, as it was left') 'and the setting left with it is kept'
$started = @(Get-Process rimstack -ErrorAction SilentlyContinue | Where-Object { $others -notcontains $_.Id })
Write-Host ("RimStack processes still running: {0}" -f $started.Count)
$started | Stop-Process -Force -ErrorAction SilentlyContinue

Remove-Item -LiteralPath $try -Recurse -Force -ErrorAction SilentlyContinue
Write-Host ''
Write-Host 'The update works on this machine.'
# The last run ended with 2, as it should: that is not this script's own end.
exit 0

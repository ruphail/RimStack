# Puts this folder's build of RimStack over an installed one, and can set up the
# modpack's Discord notes (PACK-SYNC.md). The fork's Windows workflow makes the folder.
#
# It changes one file:  %LOCALAPPDATA%\Programs\RimStack\rimstack.exe
# The file it replaces is kept beside this script as rimstack-previous.exe.
# It never closes RimStack: it waits until RimStack has been closed.
#
# Beside this script:
#   rimstack.zip         the build's rimstack.exe
#   build.txt            commit=, sha256= and size= of that rimstack.exe
#   discord.txt          optional: channel= the id of the channel that follows the pack's
#                        announcements, application= the id of the bot's application.
#                        With it, the bot's page is opened, and the token is taken from
#                        the clipboard as soon as it is copied there and handed to
#                        RimStack, which keeps it in Windows Credential Manager. It is
#                        never shown and never written to a file.
#   settings.txt         optional: lines name=value, each a setting RimStack keeps, as its
#                        Settings page keeps it (autoUpdates=on). Kept once RimStack is
#                        closed, through RimStack itself.
#   install-result.txt   what each run did
#
# Once all went well, RimStack is opened again.

param(
    # Where RimStack is installed.
    [string]$Target = (Join-Path $env:LOCALAPPDATA 'Programs\RimStack\rimstack.exe'),
    # Seconds to wait for the token to be copied.
    [int]$Patience = 900,
    # No browser is opened: for trying this script out.
    [switch]$Quiet
)

$ErrorActionPreference = 'Stop'

$here   = $PSScriptRoot
$zip    = Join-Path $here 'rimstack.zip'
$backup = Join-Path $here 'rimstack-previous.exe'
$result = Join-Path $here 'install-result.txt'
$build  = 'unknown'

function Sha([string]$path) {
    return (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLower()
}

function Keep([string]$line) {
    $stamp = Get-Date -Format 's'
    Add-Content -LiteralPath $result -Value "$stamp  $build  $line" -Encoding ASCII
}

# The lines "name=value" of a file.
function Read-Pairs([string]$path) {
    $pairs = @{}
    foreach ($line in Get-Content -LiteralPath $path) {
        $at = $line.IndexOf('=')
        if ($at -gt 0) {
            $pairs[$line.Substring(0, $at).Trim()] = $line.Substring($at + 1).Trim()
        }
    }
    return $pairs
}

# Returns once RimStack is not running, having said once what it waits for.
function Wait-Closed {
    $told = $false
    while (Get-Process -Name 'rimstack' -ErrorAction SilentlyContinue) {
        if (-not $told) {
            Write-Host 'RimStack is open. Close it and this carries on by itself.'
            Write-Host '(To cancel, close this window. Nothing has been changed.)'
            Write-Host ''
            $told = $true
        }
        Start-Sleep -Milliseconds 700
    }
}

# Runs the installed RimStack without its window, with one line on its standard input.
function Ask-RimStack([string]$arguments, [string]$line) {
    $start = New-Object System.Diagnostics.ProcessStartInfo
    $start.FileName = $Target
    $start.Arguments = $arguments
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardInput = $true
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.StandardOutputEncoding = [System.Text.Encoding]::UTF8
    $start.StandardErrorEncoding = [System.Text.Encoding]::UTF8
    $asked = [System.Diagnostics.Process]::Start($start)
    try {
        if ($line) {
            $asked.StandardInput.WriteLine($line)
        }
        $asked.StandardInput.Close()
    }
    catch { }
    $said = $asked.StandardOutput.ReadToEndAsync()
    $problem = $asked.StandardError.ReadToEndAsync()
    if (-not $asked.WaitForExit(180000)) {
        try { $asked.Kill() } catch { }
        throw 'RimStack did not answer within three minutes.'
    }
    $asked.WaitForExit()
    $all = ($said.Result + "`n" + $problem.Result).Trim()
    # One line: the last thing it said is the answer.
    $last = ($all -split "`r?`n" | Where-Object { $_.Trim() } | Select-Object -Last 1)
    return @{ Code = $asked.ExitCode; Said = [string]$last }
}

# Whether a text is written as Discord writes a bot's token: three parts, the first of
# them the bot's id in base64. Nothing else on the clipboard is ever taken.
function Is-Token([string]$text) {
    if ($text -notmatch '^[A-Za-z0-9_-]+\.[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}$') {
        return $false
    }
    $id = $text.Split('.')[0].Replace('-', '+').Replace('_', '/')
    $id = $id + ('=' * ((4 - $id.Length % 4) % 4))
    try {
        $digits = [System.Text.Encoding]::ASCII.GetString([Convert]::FromBase64String($id))
    }
    catch {
        return $false
    }
    return ($digits -match '^[0-9]{15,22}$')
}

# The token on the clipboard, where one is there.
function Copied-Token {
    $seen = $null
    try { $seen = Get-Clipboard -Raw -ErrorAction Stop } catch { }
    if (-not $seen) { return $null }
    $seen = ([string]$seen).Trim()
    if (Is-Token $seen) { return $seen }
    return $null
}

# The token does not stay on the clipboard once RimStack has it.
function Forget-Copied {
    try {
        if (Copied-Token) { Set-Clipboard -Value ' ' }
    }
    catch { }
}

# The settings of settings.txt, kept by RimStack while it is closed: a RimStack that is open
# would write its own over them.
function Keep-Settings {
    $wanted = Read-Pairs (Join-Path $here 'settings.txt')
    if ($wanted.Count -eq 0) {
        return
    }
    Wait-Closed
    foreach ($name in $wanted.Keys) {
        $value = [string]$wanted[$name]
        if (($name -notmatch '^[A-Za-z]+$') -or ($value -notmatch '^[A-Za-z0-9]*$')) {
            throw "settings.txt: $name=$value is not a setting RimStack keeps."
        }
        $kept = Ask-RimStack "--keep-setting=$name=$value" ''
        if ($kept.Code -ne 0) {
            throw "RimStack did not keep $name=${value}: $($kept.Said)"
        }
        Keep "OK setting $name=$value"
        Write-Host "Setting kept: $name=$value"
    }
}

function Connect-Discord {
    $setup = Read-Pairs (Join-Path $here 'discord.txt')
    $channel = [string]$setup['channel']
    $application = [string]$setup['application']
    if (($channel -notmatch '^\d+$') -or ($application -notmatch '^\d+$')) {
        throw 'discord.txt needs channel= and application=, each a number.'
    }

    Write-Host ''
    Write-Host 'Discord notes'
    Write-Host ''
    $kept = Ask-RimStack "--pack-discord=$channel" ''
    if ($kept.Code -eq 0) {
        Keep "OK discord already-connected channel=$channel $($kept.Said)"
        Write-Host 'Discord is already connected. Nothing to do.'
        return
    }

    $page = "https://discord.com/developers/applications/$application/bot"
    if (-not $Quiet) {
        try { Start-Process $page } catch { }
    }
    Write-Host 'A page of Discord is opening in your browser. On that page:'
    Write-Host ''
    Write-Host '   1. Click the button  Reset Token'
    Write-Host '   2. Click  Yes, do it!   (Discord may ask for your password)'
    Write-Host '   3. Click  Copy'
    Write-Host ''
    Write-Host 'That is all. This window notices the copy and does the rest.'
    Write-Host "(If no page opened, go to $page )"
    Write-Host ''
    Write-Host 'Waiting for you to click Copy...'

    $until = (Get-Date).AddSeconds($Patience)
    $tried = @()
    $last = $null
    while ((Get-Date) -lt $until) {
        $token = Copied-Token
        if ((-not $token) -or ($tried -contains $token)) {
            Start-Sleep -Milliseconds 500
            continue
        }
        Write-Host 'Copied. Asking Discord...'
        $tried += $token
        $last = Ask-RimStack "--pack-discord=$channel --token-stdin" $token
        if ($last.Code -eq 0) {
            Forget-Copied
            Keep "OK discord connected channel=$channel $($last.Said)"
            Write-Host ''
            Write-Host 'Done. RimStack now reads the pack''s update notes from Discord.'
            return
        }
        Write-Host "That did not work: $($last.Said)"
        Write-Host 'Waiting for another copy...'
    }
    Forget-Copied
    if ($last) {
        throw "Discord is not connected: $($last.Said)"
    }
    throw 'Discord is not connected: no token was copied. Run this file again to finish; the build stays installed.'
}

$temp = $null
$code = 0
try {
    $made = Read-Pairs (Join-Path $here 'build.txt')
    $build = [string]$made['commit']
    $wantHash = ([string]$made['sha256']).ToLower()
    $wantSize = [long]$made['size']
    if (($wantHash -notmatch '^[0-9a-f]{64}$') -or ($wantSize -le 0)) {
        throw 'build.txt does not say which build this is.'
    }

    Write-Host "RimStack build $build"
    Write-Host ''
    if (-not (Test-Path -LiteralPath $Target)) {
        throw "RimStack is not installed at $Target"
    }
    if (-not (Test-Path -LiteralPath $zip)) {
        throw 'rimstack.zip is missing from this folder'
    }

    $before = Sha $Target
    if ($before -eq $wantHash) {
        Keep "OK already-installed sha256=$before"
        Write-Host 'This build is already installed. Nothing was changed.'
    }
    else {
        Wait-Closed

        Write-Host 'Unpacking the new build...'
        $temp = Join-Path ([System.IO.Path]::GetTempPath()) ('rimstack-update-' + [guid]::NewGuid().ToString('N'))
        Expand-Archive -LiteralPath $zip -DestinationPath $temp
        $new = Join-Path $temp 'rimstack.exe'
        $newHash = Sha $new
        $newSize = (Get-Item -LiteralPath $new).Length
        if (($newHash -ne $wantHash) -or ($newSize -ne $wantSize)) {
            throw "The unpacked build is not the expected one (size $newSize, sha256 $newHash). Nothing was changed."
        }

        Write-Host 'Keeping a copy of the build that is installed now...'
        Copy-Item -LiteralPath $Target -Destination $backup -Force
        if ((Sha $backup) -ne $before) {
            throw 'The copy of the installed build did not verify. Nothing was changed.'
        }

        Write-Host 'Installing...'
        try {
            Copy-Item -LiteralPath $new -Destination $Target -Force
        }
        catch {
            $why = $_.Exception.Message
            if ((Sha $Target) -ne $before) {
                Copy-Item -LiteralPath $backup -Destination $Target -Force
            }
            throw "rimstack.exe could not be written ($why). The build that was installed is still there."
        }

        $after = Sha $Target
        if ($after -ne $wantHash) {
            Copy-Item -LiteralPath $backup -Destination $Target -Force
            throw "The installed file did not verify (sha256 $after). The previous build was put back."
        }
        $size = (Get-Item -LiteralPath $Target).Length
        Keep "OK installed size=$size sha256=$after previous=$before"
        Write-Host ''
        Write-Host "Done. RimStack is now the build of $build."
    }
}
catch {
    $code = 1
    $message = $_.Exception.Message
    try { Keep "FAILED $message" } catch { }
    Write-Host ''
    Write-Host "Not installed: $message"
}
finally {
    if ($temp -and (Test-Path -LiteralPath $temp)) {
        Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue
    }
}

if (($code -eq 0) -and (Test-Path -LiteralPath (Join-Path $here 'settings.txt'))) {
    try {
        Keep-Settings
    }
    catch {
        $code = 3
        $message = $_.Exception.Message
        try { Keep "FAILED settings $message" } catch { }
        Write-Host ''
        Write-Host $message
    }
}

if (($code -eq 0) -and (Test-Path -LiteralPath (Join-Path $here 'discord.txt'))) {
    try {
        Connect-Discord
    }
    catch {
        $code = 2
        $message = $_.Exception.Message
        try { Keep "FAILED discord $message" } catch { }
        Write-Host ''
        Write-Host $message
    }
}

if ($code -eq 0) {
    Write-Host ''
    # RIMSTACK_UPDATE_NO_OPEN: set where the update is tried out, as the fork's workflow does.
    if ($env:RIMSTACK_UPDATE_NO_OPEN -or (Get-Process -Name 'rimstack' -ErrorAction SilentlyContinue)) {
        Write-Host 'All done.'
    }
    else {
        Write-Host 'All done. Opening RimStack.'
        try {
            Start-Process -FilePath $Target
            Keep 'OK opened RimStack'
        }
        catch {
            Write-Host 'RimStack could not be opened; open it as usual.'
        }
    }
}
exit $code

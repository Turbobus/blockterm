# blockterm shell integration for PowerShell: loads your profile, then reports where each command
# and its output start and end (OSC 133) and the working folder (OSC 7). blockterm draws its own
# prompt, so PowerShell's is reduced to the invisible "prompt ends" marker.

if ($PROFILE -and (Test-Path -LiteralPath $PROFILE)) { . $PROFILE }

$global:__blocktermEsc = [char]27
$global:__blocktermRunning = $false

function global:__blocktermOsc([string]$body) {
    [Console]::Write("$($global:__blocktermEsc)]$body$($global:__blocktermEsc)\")
}

function global:prompt {
    $ok = $?
    $code = $global:LASTEXITCODE
    if ($global:__blocktermRunning) {
        $exit = if ($ok) { 0 } elseif ($code) { $code } else { 1 }
        __blocktermOsc "133;D;$exit"
        $global:__blocktermRunning = $false
    }
    $folder = (Get-Location).ProviderPath -replace '\\', '/' -replace '%', '%25' -replace ' ', '%20'
    if (-not $folder.StartsWith('/')) { $folder = "/$folder" }
    __blocktermOsc "7;file://$([Environment]::MachineName)$folder"
    __blocktermOsc '133;A'
    "$($global:__blocktermEsc)]133;B$($global:__blocktermEsc)\"
}

# PSReadLine reads the command; "command starts" is reported once it returns (after the new line).
if (Get-Module -ListAvailable -Name PSReadLine) {
    function global:PSConsoleHostReadLine {
        $line = [Microsoft.PowerShell.PSConsoleReadLine]::ReadLine($Host.Runspace, $ExecutionContext)
        if ($line.Trim()) {
            $global:__blocktermRunning = $true
            __blocktermOsc '133;C'
        }
        $line
    }
}

# Every command name PowerShell knows, so blockterm can colour known and unknown commands.
if ($env:BLOCKTERM_INFO_FILE) {
    Get-Command -CommandType Alias, Function, Cmdlet, Application -ErrorAction SilentlyContinue |
        ForEach-Object { "name $($_.Name)"; if ($_.Extension) { "name $([IO.Path]::GetFileNameWithoutExtension($_.Name))" } } |
        Set-Content -LiteralPath $env:BLOCKTERM_INFO_FILE -Encoding utf8
}

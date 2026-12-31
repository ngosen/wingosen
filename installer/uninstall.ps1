# Exits 0 when removed, 3010 when removed but files go at the next restart,
# 2 when refused before anything changed, 1 when it failed (see common.ps1).
# Run as the user (uninstall.cmd): it takes the user's own part away, then
# asks for administrator rights for the machine part (-Machine). Run
# elevated, as NgoSen-Uninstall.exe runs it, it does both.
# -Log: NgoSen-Uninstall.exe's log; every line goes there and not to a console.
# -UserPart: only the part of the user signed in, never asking for rights.
param([switch]$Quiet, [switch]$Machine, [switch]$UserPart, [string]$Log)
# Any program can write a module into the user's Documents, or change the user's
# environment variables, which an elevated run gets too. So the module folder
# and Windows' own folders come from Windows, before the first command, which
# already looks for its module.
$env:PSModulePath = [Environment]::SystemDirectory + '\WindowsPowerShell\v1.0\Modules'
$env:SystemRoot = $env:windir = [IO.Path]::GetDirectoryName([Environment]::SystemDirectory)
$env:ProgramFiles = [Environment]::GetFolderPath('ProgramFiles')
${env:ProgramFiles(x86)} = [Environment]::GetFolderPath('ProgramFilesX86')
# Compiling in common.ps1 leaves files in the temporary folder: setup's own,
# which only administrators write, when setup unpacked these scripts there.
# Not for the user's part run from that folder: it cannot write there.
if (-not $UserPart -and $PSScriptRoot.StartsWith("$env:ProgramFiles\NgoSen Setup\", [StringComparison]::OrdinalIgnoreCase)) {
    $env:TEMP = $env:TMP = $PSScriptRoot
}
# 32-bit Windows has no ProgramFiles(x86), which common.ps1 builds paths
# from: refused before it is loaded, without changing anything.
if (-not [Environment]::Is64BitOperatingSystem) {
    Write-Host 'Nothing changed: this input method needs 64-bit Windows.' -ForegroundColor Red
    if (-not ($Quiet -or $env:NGOSEN_QUIET)) { Read-Host 'Press Enter to close' | Out-Null }
    exit 2
}
. (Join-Path $PSScriptRoot 'common.ps1')
$quiet = Test-Quiet $Quiet
Write-SetupFacts 'uninstall'
$why = Get-UnsupportedReason
if (-not $why -and $Machine -and -not (Test-Elevated)) { $why = 'Run this script as an administrator.' }
# Started from Explorer by an elevated uninstall: for the user signed in only.
if (-not $why -and $UserPart -and ((Test-Elevated) -or (Test-OtherAccount))) { $why = 'this is not the user signed in.' }
if ($why) {
    Write-Host "Not removed: $why" -ForegroundColor Red
    Exit-Installer $ExitRefused $quiet
}

# What is the signed-in user's own. What was learned is removed after the
# machine part, as the user: forget-learned.ps1.
function Uninstall-UserPart {
    # Settings saved by a build from before the rename hold its saved hotkeys.
    Move-OldSettings
    # Before the mode file below is removed.
    Move-OldData
    Remove-LegacyLogs
    Remove-TipFromUser
    Remove-RetiredSettings -OldRoutes
    Revoke-AppPackagesRead
    Remove-UserEntries
    Restore-WindowsCtrlShift
    Remove-DataFile $ModeFile
    Remove-Logs
}

# Program files and registration. Returns the exit code; throws on failure.
function Uninstall-MachinePart {
    Lock-MachinePart
    Remove-Item -LiteralPath $StepFile, $SetupLog -Force -ErrorAction SilentlyContinue
    Write-Step 'closing the program'
    # First: a removal that stops halfway is never taken as installed.
    Remove-MachinePartDone
    Unregister-SignInTask
    $settingsLeft = Remove-SettingsWindow
    $settingsLeft += Remove-DiacriticsFiles
    Write-Step 'unregistering the input method'
    Unregister-All
    try { Restore-SignInLayout } catch { Write-Host "Sign-in screen layout not restored: $_" -ForegroundColor Yellow }
    Write-Step 'removing files'
    $left = @{ $Dest = $settingsLeft; $Dest32 = 0 }
    foreach ($dir in $Dest, $Dest32) {
        Get-ChildItem $dir -Filter 'ngosen-tsf*.dll' -ErrorAction SilentlyContinue |
            ForEach-Object { if (-not (Remove-FileOrLater $_.FullName)) { $left[$dir]++ } }
    }
    $later = $left[$Dest] + $left[$Dest32] + (Remove-OldInstall)
    # Last: until here a failed removal leaves the entry in Settings > Apps,
    # and the program it runs, to try again. NgoSen-Uninstall.exe may be the
    # program running this: then it goes at the next restart, which nothing
    # else needs (not counted).
    Remove-UninstallEntry
    $uninstallerLeft = $false
    Get-ChildItem $Dest -Filter 'NgoSen-Uninstall*.exe' -ErrorAction SilentlyContinue |
        ForEach-Object { if (-not (Remove-FileOrLater $_.FullName)) { $uninstallerLeft = $true } }
    Remove-Item -LiteralPath $StepFile -Force -ErrorAction SilentlyContinue
    foreach ($dir in $Dest, $Dest32) {
        if (-not (Test-Path $dir)) { continue }
        $waiting = $left[$dir] -gt 0 -or ($dir -eq $Dest -and $uninstallerLeft)
        if (-not $waiting) { Remove-Item $dir -Force -ErrorAction SilentlyContinue }
        else { [void][NgoSen.Native]::MoveFileEx($dir, [NullString]::Value, 4) }
    }
    if ($later -gt 0) {
        Write-Host "$later file(s) are still loaded by running apps; Windows deletes them at the next restart."
    }
    Write-Host "$AppName removed from this computer."
    if ($later -gt 0) { $ExitRestart } else { $ExitDone }
}

if ($Machine) {
    $code = $ExitFailed
    try {
        $code = Uninstall-MachinePart
    } catch {
        Write-Host "Uninstall failed: $_" -ForegroundColor Red
    }
    Exit-Installer $code ($quiet -or $code -ne $ExitFailed)
}

$code = $ExitFailed
try {
    $elevated = Test-Elevated
    if (-not $elevated -or -not (Test-OtherAccount)) {
        # Best effort: a window this user cannot stop is stopped again by
        # the machine part, which needs it closed.
        try { Stop-SettingsWindow } catch { Write-Host "$_" -ForegroundColor Yellow }
        Uninstall-UserPart
        if ($UserPart) { Exit-Installer $ExitDone $quiet }
    } elseif (Test-SetupFolder) {
        # Elevated with another account's password: the user's part runs as
        # the user signed in. The program files go whatever it answers.
        $userCode = $ExitFailed
        try { $userCode = Invoke-UserPart 'uninstall.ps1' } catch { Write-Host "$_" -ForegroundColor Yellow }
        if ($userCode -ne $ExitDone) {
            Write-Host "The keyboards and settings of the user signed in stay (exit code $userCode)." -ForegroundColor Yellow
        }
    } else {
        # Elevated with another account's password: that account's keyboards
        # and settings are not the ones to change.
        Write-Host "Your keyboards and settings stay: this window runs as $env:USERNAME, not as the user signed in." -ForegroundColor Yellow
        Write-Host 'Run uninstall.cmd from your own account, without administrator rights, to take them away too.' -ForegroundColor Yellow
    }
    if ($elevated) {
        $code = Uninstall-MachinePart
    } elseif (-not (Test-MachinePartPresent)) {
        # Removed from the computer already: only this user's part was left.
        Write-Host "$AppName removed."
        $code = $ExitDone
    } else {
        $machineCode = Invoke-MachinePart (Join-Path $PSScriptRoot 'uninstall.ps1') $quiet
        if ($null -eq $machineCode) {
            Write-Host "Taken off your keyboards, but the program files stay: administrator rights are needed to remove them. Run uninstall.cmd again to finish." -ForegroundColor Red
        } elseif ($machineCode -eq $ExitDone -or $machineCode -eq $ExitRestart) {
            Write-Host "$AppName removed."
            $code = $machineCode
        } else {
            Write-Host "Taken off your keyboards, but the program files stay (exit code $machineCode). Run uninstall.cmd again to finish." -ForegroundColor Red
        }
    }
} catch {
    Write-Host "Uninstall failed: $_" -ForegroundColor Red
    $code = $ExitFailed
}
# uninstall.cmd forgets what was learned only after a removal that worked.
Exit-Installer $code $quiet

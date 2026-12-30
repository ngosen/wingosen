# Exits 0 when installed, 3010 when installed but a sign-in is needed first,
# 2 when refused before anything changed, 1 when it failed (see common.ps1).
# Run as the user (install.cmd): it asks for administrator rights only for
# the machine part (-Machine), and not at all when that part is installed
# already. Run elevated, as setup.exe runs it, it does both parts.
# -Log: setup.exe's log; every line goes there and not to a console.
# -UserPart: only the part of the user signed in, never asking for rights.
# -Silent: nobody is there to answer, so the tray does not ask how to switch.
param([switch]$Quiet, [switch]$Machine, [switch]$UserPart, [switch]$Silent, [string]$Log)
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
Write-SetupFacts 'install'
$why = Get-UnsupportedReason -Install
if (-not $why -and $Machine -and -not (Test-Elevated)) { $why = 'Run this script as an administrator.' }
# Started from Explorer by an elevated setup: for the user signed in only.
if (-not $why -and $UserPart -and ((Test-Elevated) -or (Test-OtherAccount))) { $why = 'this is not the user signed in.' }
# Checked before anything changes; elevation is not needed to read it.
if (-not $why -and (Get-PendingFixedFile)) {
    $why = 'a file of the last uninstall is deleted at the next restart. Restart Windows, then install again.'
}
if ($why) {
    Write-Host "Not installed: $why" -ForegroundColor Red
    Exit-Installer $ExitRefused $quiet
}

# Program files and registration. Throws on failure.
function Install-MachinePart {
    $src = Get-ChildItem $PSScriptRoot -Filter 'ngosen-tsf-*.dll' | Select-Object -First 1
    Lock-MachinePart
    if (-not $src) { throw 'ngosen-tsf-*.dll not found next to install.ps1' }
    $src32 = Get-ChildItem $PSScriptRoot -Filter 'ngosen-tsf32-*.dll' | Select-Object -First 1

    New-Item -ItemType Directory -Force $Dest | Out-Null
    Remove-Item -LiteralPath $StepFile -Force -ErrorAction SilentlyContinue
    Write-Step 'closing the old program'
    Test-SettingsWindowReady (Join-Path $PSScriptRoot 'settings')
    # Cleared before anything shared changes, written again only at the end.
    Remove-MachinePartDone
    Write-Step 'copying files'
    Install-SettingsWindow (Join-Path $PSScriptRoot 'settings')
    Install-DiacriticsFiles $PSScriptRoot
    Write-Step 'unregistering the old input method'
    Unregister-All

    if ($src32 -and (Test-Path $Regsvr32x86)) {
        New-Item -ItemType Directory -Force $Dest32 | Out-Null
        $dll32 = Get-FreeDllPath $Dest32 $src32.Name
        Copy-Item $src32.FullName $dll32 -Force
        Write-Step 'registering for 32-bit apps'
        Invoke-Regsvr32 $dll32 -X86
    }
    # The 64-bit DLL registers last: the profile's icon then comes from it.
    New-Item -ItemType Directory -Force $Dest | Out-Null
    $dll = Get-FreeDllPath $Dest $src.Name
    Copy-Item $src.FullName $dll -Force
    Write-Step 'registering for 64-bit apps'
    Invoke-Regsvr32 $dll
    # Typing works without it: not worth failing the install.
    try { Set-SignInLayout } catch { Write-Host "Sign-in screen layout not set: $_" -ForegroundColor Yellow }
    Write-Step 'removing old files'
    Remove-OldFiles
    [void](Remove-OldInstall)
    Install-UninstallEntry $PSScriptRoot $dll
    Register-SignInTask
    Set-MachinePartDone $dll
    Remove-Item -LiteralPath $StepFile -Force -ErrorAction SilentlyContinue
    Write-Host "$AppName installed for this computer: $dll"
}

# What is the signed-in user's own. Returns the exit code.
function Install-UserPart {
    Write-Step 'your settings'
    Move-OldSettings
    Move-OldData
    Update-SettingsVersion (-not ($Silent -or $env:NGOSEN_QUIET))
    Remove-RetiredSettings
    Grant-AppPackagesRead
    Remove-DataFile $ModeFile
    New-ShorthandFile
    Remove-LegacyLogs

    Write-Step 'your languages'
    Add-TipToUser
    # Recorded at once: a later step that fails must not hide the sign-in.
    Update-SignInPending
    # Windows' own keys are left as they are: Win+Space always switches, and
    # the settings window offers Ctrl+Shift or Alt+Shift. Only an install
    # from before the switch moved to Windows, which turned every key off,
    # gets Ctrl+Shift, the key that user had. Last, so a failed install never
    # leaves the keys half changed.
    Write-Step 'switch keys'
    if (Test-HotkeysTurnedOff) {
        $hotkeys = Get-HotkeyValues
        try { Set-WindowsCtrlShift } catch { Set-HotkeyValues $hotkeys; throw }
    }
    $keys = Get-SwitchKeys

    Write-Step 'Start menu and tray icon'
    New-SettingsShortcut
    Start-Tray
    foreach ($name in $SettingsFiles) { Assert-FileNotTaken (Join-Path $Dest $name) $name }
    Write-Host "$AppName installed for $env:USERNAME."
    if (-not (Test-SignInPending)) {
        Write-Host "$keys switches between English and Vietnamese. Apps that were already open may need a restart."
        return $ExitDone
    }
    # Windows kept its own Vietnamese layout loaded; until the next sign-in the
    # number row can type Vietnamese letters.
    Write-Host 'Vietnamese was added to your languages. Restart Windows (or sign out and in) once,' -ForegroundColor Yellow
    Write-Host "then $keys switches between English and Vietnamese." -ForegroundColor Yellow
    $ExitRestart
}

# The tray program was stopped to replace its file; the copy left in place
# runs again rather than waiting for the next sign-in. Only for a user it
# starts for already, and not from another account: its Run key is not the
# user's.
function Restart-Tray {
    if ((Test-Elevated) -and (Test-OtherAccount)) { return }
    # An antivirus that took the tray left Windows' switch key off.
    if (-not (Test-Path (Join-Path $Dest $TrayExe))) {
        try { Restore-TakenHotkey } catch { }
        return
    }
    if (-not (Get-ItemProperty $RunKey -ErrorAction SilentlyContinue).$RunValue) { return }
    if (-not (Get-Process ngosen-tray -ErrorAction SilentlyContinue)) {
        try { Start-Tray } catch { }
    }
}

if ($Machine) {
    $code = $ExitFailed
    try {
        Install-MachinePart
        $code = $ExitDone
    } catch {
        Write-Host "Install failed: $_" -ForegroundColor Red
    }
    # The user part, run after this, starts the tray again.
    Exit-Installer $code ($quiet -or $code -eq $ExitDone)
}

$code = $ExitFailed
try {
    if ($UserPart) {
        if (-not (Get-RegisteredDll)) { throw "$AppName is not installed for this computer." }
    } elseif (Test-Elevated) {
        Install-MachinePart
        if (Test-OtherAccount) {
            # Elevated with another account's password: that account's
            # keyboards and settings are not the ones to change.
            if (Test-SetupFolder) {
                $userCode = Invoke-UserPart 'install.ps1'
                if ($userCode -ne $ExitDone -and $userCode -ne $ExitRestart) {
                    Write-Host "Installed for this computer, but not for the user signed in (exit code $userCode)." -ForegroundColor Red
                    $userCode = $ExitFailed
                }
                Exit-Installer $userCode $quiet
            }
            Write-Host "Not installed for you yet: this window runs as $env:USERNAME, not as the user signed in." -ForegroundColor Yellow
            Write-Host 'Run install.cmd again from your own account, without administrator rights, to finish.' -ForegroundColor Yellow
            Exit-Installer $ExitFailed $quiet
        }
    } elseif (Test-MachinePartCurrent $PSScriptRoot) {
        Write-Host "$AppName is installed for this computer already; installing for $env:USERNAME."
    } else {
        $machineCode = Invoke-MachinePart (Join-Path $PSScriptRoot 'install.ps1') $quiet
        if ($null -eq $machineCode) {
            Write-Host 'Not installed: administrator rights are needed to install for this computer.' -ForegroundColor Red
            Exit-Installer $ExitRefused $quiet
        }
        if ($machineCode -ne $ExitDone) {
            if (-not $MachinePartRunning) { Restart-Tray }
            Write-Host "Not installed: the part for this computer did not finish (exit code $machineCode)." -ForegroundColor Red
            $code = if ($machineCode -eq $ExitRefused) { $ExitRefused } else { $ExitFailed }
            Exit-Installer $code $quiet
        }
    }
    $code = Install-UserPart
} catch {
    Write-Host "Install failed: $_" -ForegroundColor Red
    Restart-Tray
}
Exit-Installer $code $quiet

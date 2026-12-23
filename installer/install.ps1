# Exits 0 when installed, 3010 when installed but a sign-in is needed first,
# 2 when refused before anything changed, 1 when it failed (see common.ps1).
# Run as the user: it asks for administrator rights only for the machine part
# (-Machine), and not at all when that part is installed already. Run
# elevated by the user themselves, it does both parts.
# -Elevator: the setup.exe that ran this, to ask administrator rights for.
param([switch]$Quiet, [switch]$Machine, [string]$Elevator)
# 32-bit Windows has no ProgramFiles(x86), which common.ps1 builds paths
# from: refused before it is loaded, without changing anything.
if (-not [Environment]::Is64BitOperatingSystem) {
    Write-Host 'Nothing changed: this input method needs 64-bit Windows.' -ForegroundColor Red
    if (-not ($Quiet -or $env:NGOSEN_QUIET)) { Read-Host 'Press Enter to close' | Out-Null }
    exit 2
}
. (Join-Path $PSScriptRoot 'common.ps1')
$quiet = Test-Quiet $Quiet
$why = Get-UnsupportedReason -Install
if (-not $why -and $Machine -and -not (Test-Elevated)) { $why = 'Run this script as an administrator.' }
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
    Write-Step 'removing old files'
    Remove-OldFiles
    [void](Remove-OldInstall)
    Install-UninstallEntry $PSScriptRoot $dll
    Set-MachinePartDone $dll
    Remove-Item -LiteralPath $StepFile -Force -ErrorAction SilentlyContinue
    Write-Host "$AppName installed for this computer: $dll"
}

# What is the signed-in user's own. Returns the exit code.
function Install-UserPart {
    Write-Step 'your settings'
    Move-OldSettings
    Move-OldData
    Update-SettingsVersion
    Remove-RetiredSettings
    Grant-AppPackagesRead
    Remove-DataFile $ModeFile
    New-ShorthandFile
    Remove-LegacyLogs

    Write-Step 'your languages'
    Add-TipToUser
    # Recorded at once: a later step that fails must not hide the sign-in.
    Update-SignInPending
    # Last, so a failed install never leaves the toggle keys half changed.
    Write-Step 'Ctrl+Shift'
    $hotkeys = Get-HotkeyValues
    try { Set-WindowsCtrlShift } catch { Set-HotkeyValues $hotkeys; throw }

    Write-Step 'Start menu and tray icon'
    New-SettingsShortcut
    Start-Tray
    Write-Host "$AppName installed for $env:USERNAME."
    if (-not (Test-SignInPending)) {
        Write-Host 'Ctrl+Shift (or Win+Space) switches between English and Vietnamese. Apps that were already open may need a restart.'
        return $ExitDone
    }
    # Windows kept its own Vietnamese layout loaded; until the next sign-in the
    # number row can type Vietnamese letters.
    Write-Host 'Vietnamese was added to your languages. Restart Windows (or sign out and in) once,' -ForegroundColor Yellow
    Write-Host 'then Ctrl+Shift (or Win+Space) switches between English and Vietnamese.' -ForegroundColor Yellow
    $ExitRestart
}

# The tray program was stopped to replace its file; the copy left in place
# runs again rather than waiting for the next sign-in. Only for a user it
# starts for already, and not from another account: its Run key is not the
# user's.
function Restart-Tray {
    if ((Test-Elevated) -and (Test-OtherAccount)) { return }
    if (-not (Get-ItemProperty $RunKey -ErrorAction SilentlyContinue).$RunValue) { return }
    if ((Test-Path (Join-Path $Dest $TrayExe)) -and -not (Get-Process ngosen-tray -ErrorAction SilentlyContinue)) {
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
    if (Test-Elevated) {
        Install-MachinePart
        if (Test-OtherAccount) {
            # Elevated with another account's password: that account's
            # keyboards and settings are not the ones to change.
            Write-Host "Not installed for you yet: this window runs as $env:USERNAME, not as the user signed in." -ForegroundColor Yellow
            Write-Host 'Run install.cmd again from your own account, without administrator rights, to finish.' -ForegroundColor Yellow
            Exit-Installer $ExitFailed $quiet
        }
    } elseif (Test-MachinePartCurrent $PSScriptRoot) {
        Write-Host "$AppName is installed for this computer already; installing for $env:USERNAME."
    } else {
        $machineCode = Invoke-MachinePart (Join-Path $PSScriptRoot 'install.ps1') $quiet $Elevator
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

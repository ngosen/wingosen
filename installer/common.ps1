$ErrorActionPreference = 'Stop'
$Clsid = '{FEF335C1-45C7-4881-BD3F-EFF4DE739B68}'
$ProfileId = '{4C471A3C-972C-4DA5-AB01-CC2F39195DF6}'
$TipSuffix = ":$Clsid$ProfileId"
$Tip = "042A$TipSuffix"
$Dest = Join-Path $env:ProgramFiles 'NgoSen'
# 32-bit apps (WPS Office, older tools) load only a 32-bit DLL, registered in
# the 32-bit view of the registry by the 32-bit regsvr32.
$Dest32 = Join-Path ${env:ProgramFiles(x86)} 'NgoSen'
# Test builds before the rename installed here, kept settings in
# Software\wingosen and data in %LOCALAPPDATA%\wingosen.
$OldDest = Join-Path $env:ProgramFiles 'wingosen'
$OldDest32 = Join-Path ${env:ProgramFiles(x86)} 'wingosen'
$Regsvr32x86 = "$env:SystemRoot\SysWOW64\regsvr32.exe"

Add-Type -Namespace NgoSen -Name Native -MemberDefinition @'
[DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
public static extern bool MoveFileEx(string existing, string target, int flags);
[DllImport("user32.dll", SetLastError = true)]
public static extern bool SystemParametersInfo(uint action, uint param, IntPtr pv, uint winIni);
[DllImport("kernel32.dll")]
public static extern IntPtr GetConsoleWindow();
[DllImport("kernel32.dll")]
public static extern bool SetConsoleCtrlHandler(IntPtr handler, bool add);
[DllImport("user32.dll")]
public static extern IntPtr GetSystemMenu(IntPtr window, bool revert);
[DllImport("user32.dll")]
public static extern bool DeleteMenu(IntPtr menu, uint item, uint flags);
'@

# What install.ps1 and uninstall.ps1 exit with, as Windows installers do:
# done, failed (part may be changed; the message says what), refused before
# anything changed, and done but a restart or sign-in is needed.
$ExitDone = 0
$ExitFailed = 1
$ExitRefused = 2
$ExitRestart = 3010
# Another machine part is still running (Windows' ERROR_INSTALL_ALREADY_RUNNING).
$ExitBusy = 1618

# Set by -Quiet or NGOSEN_QUIET: run unattended, never wait for a key.
function Test-Quiet([bool]$switch) {
    $switch -or [bool]$env:NGOSEN_QUIET
}

function Exit-Installer([int]$code, [bool]$quiet) {
    Unlock-MachinePart
    # The line setup.exe waits for.
    if ($Log) { Write-LogLine "exit $code" }
    if (-not $quiet) { Read-Host 'Press Enter to close' | Out-Null }
    exit $code
}

# setup.exe and NgoSen-Uninstall.exe give -Log: a file they show line by line
# while the script runs and keep when it fails. One write for each line: the
# file is opened by them in between, so a write that fails is tried again.
# No typed text ever goes here; what goes is what the console would show.
function Write-LogLine([string]$text) {
    $text = ($text -replace '\s*[\r\n]+\s*', ' | ')
    if ($text.Length -gt 400) { $text = $text.Substring(0, 400) }
    $line = "$(Get-Date -Format HH:mm:ss) $text`r`n"
    for ($n = 0; $n -lt 80; $n++) {
        try { [IO.File]::AppendAllText($Log, $line, [Text.Encoding]::Unicode); return }
        catch { Start-Sleep -Milliseconds 25 }
    }
}
if ($Log) {
    # Ended between unregistering the old DLL and registering the new one, the
    # script would leave no input method: no close button (SC_CLOSE), no Ctrl+C.
    $console = [NgoSen.Native]::GetConsoleWindow()
    if ($console -ne [IntPtr]::Zero) {
        [void][NgoSen.Native]::DeleteMenu([NgoSen.Native]::GetSystemMenu($console, $false), 0xF060, 0)
        [void][NgoSen.Native]::SetConsoleCtrlHandler([IntPtr]::Zero, $true)
    }
    # The window of setup.exe shows these lines, not the console.
    function Write-Host {
        param([Parameter(Position = 0)][object]$Object, [ConsoleColor]$ForegroundColor)
        Write-LogLine "$Object"
    }
}

# Whether setup.exe unpacked these scripts: into its own folder, which only
# administrators write.
function Test-SetupFolder {
    $PSScriptRoot.StartsWith("$env:ProgramFiles\NgoSen Setup\", [StringComparison]::OrdinalIgnoreCase)
}

# What a report about a failed install needs, for the log only ("#" lines are
# not shown). Nothing here may stop the install: each answer is best effort.
function Write-SetupFacts([string]$what) {
    if (-not $Log) { return }
    try {
        $os = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
        $uac = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System' -ErrorAction SilentlyContinue
        # Windows 11 still calls itself Windows 10 here.
        $name = "$($os.ProductName)"
        if ([int]$os.CurrentBuildNumber -ge 22000) { $name = $name -replace '^Windows 10', 'Windows 11' }
        Write-LogLine ("# $what; $name $($os.DisplayVersion) build $($os.CurrentBuildNumber).$($os.UBR); " +
            "PowerShell $($PSVersionTable.PSVersion); elevated $(Test-Elevated); " +
            "UAC $($uac.EnableLUA)/$($uac.ConsentPromptBehaviorAdmin)/$($uac.PromptOnSecureDesktop)")
    } catch {
        Write-LogLine "# $what; facts not read: $_"
    }
    try {
        $names = @(Get-CimInstance -Namespace root/SecurityCenter2 -ClassName AntiVirusProduct -OperationTimeoutSec 5 -ErrorAction Stop |
            ForEach-Object { $_.displayName }) -join ', '
        Write-LogLine "# antivirus: $names"
    } catch {
        Write-LogLine '# antivirus: not known'
    }
}

# The machine Windows runs on, not the one this process is built for: x64
# PowerShell runs emulated on ARM64 Windows and reports AMD64 there.
function Get-NativeMachine {
    try {
        Add-Type -Namespace NgoSen -Name Machine -MemberDefinition @'
[DllImport("kernel32.dll", SetLastError = true)]
public static extern bool IsWow64Process2(IntPtr process, out ushort processMachine, out ushort nativeMachine);
[DllImport("kernel32.dll")]
public static extern IntPtr GetCurrentProcess();
'@ -ErrorAction SilentlyContinue
        $p = [uint16]0; $n = [uint16]0
        if ([NgoSen.Machine]::IsWow64Process2([NgoSen.Machine]::GetCurrentProcess(), [ref]$p, [ref]$n)) {
            switch ($n) { 0xAA64 { return 'ARM64' } 0x8664 { return 'AMD64' } 0x014C { return 'x86' } }
        }
    } catch {
        # Windows 10 before 1709 has no IsWow64Process2.
    }
    (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment').PROCESSOR_ARCHITECTURE
}

# Why this machine or process cannot run the install, or nothing. Checked
# before anything is changed.
function Get-UnsupportedReason([switch]$Install) {
    if ((Get-NativeMachine) -eq 'ARM64') {
        return "$AppName does not support Windows on ARM yet: apps built for ARM could not load it."
    }
    if (-not [Environment]::Is64BitProcess) {
        return 'Run this script with 64-bit PowerShell: 32-bit PowerShell installs to the wrong places.'
    }
    if ($Install) {
        $build = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion').CurrentBuildNumber
        if ([int]$build -lt 18362) {
            return "$AppName needs Windows 10 version 1903 or later: update Windows, then install again."
        }
    }
}

function Test-Elevated {
    $me = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
    $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

# The install and uninstall are split: the machine part (program files,
# registration) needs administrator rights, the user part (keyboard list,
# settings, Ctrl+Shift, shortcut, tray) runs as the user signed in. A
# standard user elevates with another account's password, and an elevated
# script would change that account instead.
# Runs $script with -Machine elevated and returns its exit code, or $null
# when the rights were refused. Its window stays open only on failure.
# Only install.cmd and uninstall.cmd come here: setup.exe and
# NgoSen-Uninstall.exe are elevated from their start.
function Invoke-MachinePart([string]$script, [bool]$quiet) {
    $file = "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe"
    $argList = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$script`"", '-Machine')
    if ($quiet) { $argList += '-Quiet' }
    try {
        $p = Start-Process $file -Verb RunAs -PassThru -ArgumentList $argList
        # Opened now: without it ExitCode stays empty once the process is gone.
        [void]$p.Handle
    } catch {
        # The UAC prompt was cancelled.
        return $null
    }
    Write-Host '- allowed, working on this computer'
    # Elevated, it cannot be stopped from here: only the wait ends.
    if (-not $p.WaitForExit($MachinePartMinutes * 60000)) {
        $at = Get-Content -LiteralPath $StepFile -ErrorAction SilentlyContinue | Select-Object -Last 1
        Write-Host "Still not done after $MachinePartMinutes minutes, at: $("$at" -replace '^\S+ ', '')" -ForegroundColor Red
        Write-Host 'An antivirus may be holding it. Restart Windows, then try again.' -ForegroundColor Red
        $script:MachinePartRunning = $true
        return $ExitFailed
    }
    if ($p.ExitCode -eq $ExitBusy) {
        Write-Host 'An earlier install or uninstall is still running. Restart Windows, then try again.' -ForegroundColor Red
        $script:MachinePartRunning = $true
    }
    $p.ExitCode
}
$MachinePartMinutes = 5

# setup.exe ran elevated with another account's password (a standard user):
# the user's part must not change that account. Runs $script's user part as
# the user signed in, started from Explorer as the tray is, and returns its
# exit code. Only from setup's own folder, which the user cannot change.
# The user's run reports through a file it may write and nothing else here;
# what it says is shown and its exit code read, nothing more is trusted.
function Invoke-UserPart([string]$script) {
    $report = Join-Path $PSScriptRoot 'user-part.log'
    $cmd = Join-Path $PSScriptRoot 'user-part.cmd'
    [IO.File]::WriteAllText($report, '')
    $acl = Get-Acl -LiteralPath $report
    # INTERACTIVE: whoever is signed in at this computer.
    $who = New-Object Security.Principal.SecurityIdentifier 'S-1-5-4'
    $acl.AddAccessRule((New-Object Security.AccessControl.FileSystemAccessRule($who, 'Read, Write', 'Allow')))
    Set-Acl -LiteralPath $report $acl
    $powershell = "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe"
    $line = "`"$powershell`" -NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File `"$(Join-Path $PSScriptRoot $script)`" -UserPart -Quiet$(if ($Silent) { ' -Silent' }) -Log `"$report`""
    [IO.File]::WriteAllText($cmd, "@echo off`r`ntitle Ngo Sen`r`n$line`r`n", [Text.Encoding]::ASCII)
    Write-Step 'the part of the user signed in'
    Start-Process "$env:SystemRoot\explorer.exe" -ArgumentList "`"$cmd`"" -WorkingDirectory $env:SystemRoot
    $shown = 0
    $until = (Get-Date).AddMinutes($UserPartMinutes)
    while ((Get-Date) -lt $until) {
        Start-Sleep -Milliseconds 300
        $lines = @(Get-Content -LiteralPath $report -Encoding Unicode -TotalCount 500 -ErrorAction SilentlyContinue)
        for (; $shown -lt $lines.Count; $shown++) {
            $text = "$($lines[$shown])" -replace '^\d\d:\d\d:\d\d ', ''
            if ($text -match '^exit (\d{1,5})$') { return [int]$Matches[1] }
            # Only this script's own last line may start with "exit".
            if ($text -and $text -notmatch '^exit\b') { Write-Host $text }
        }
    }
    Write-Host "The part of the user signed in did not answer in $UserPartMinutes minutes." -ForegroundColor Red
    $ExitFailed
}
$UserPartMinutes = 3
# Given up on, but maybe still replacing files.
$MachinePartRunning = $false

# One machine part at a time: one that was given up on may go on later and
# undo what a newer one did. Held until Exit-Installer or the process's end.
$MachineLock = $null
function Lock-MachinePart {
    $script:MachineLock = New-Object Threading.Mutex $false, 'Global\NgoSenMachinePart'
    try { $free = $script:MachineLock.WaitOne(3000) }
    catch [Threading.AbandonedMutexException] { $free = $true }
    if (-not $free) {
        Write-Host 'An earlier install or uninstall is still running. Restart Windows, then try again.' -ForegroundColor Red
        Exit-Installer $ExitBusy $true
    }
}

# The console this ran in may stay open, and would keep the lock.
function Unlock-MachinePart {
    if (-not $MachineLock) { return }
    # Throws when it was never got.
    try { $MachineLock.ReleaseMutex() } catch { }
    $MachineLock.Dispose()
    $script:MachineLock = $null
}

# What the install is at. The machine part has no window to say it in, so it
# keeps a file only administrators write, gone once the install is done.
$StepFile = Join-Path $Dest 'setup-steps.txt'
# Where setup.exe leaves the log of an install that worked.
$SetupLog = Join-Path $Dest 'setup.log'
function Write-Step([string]$what) {
    Write-Host "- $what"
    if ($Machine -and (Test-Path $Dest)) {
        try { Add-Content -LiteralPath $StepFile "$(Get-Date -Format s) $what" } catch { }
    }
}

# The name users see. Built from a code point: these scripts must stay ASCII.
$AppName = "Ng$([char]0xF3) Sen"
$SettingsKey = 'HKCU:\Software\NgoSen'
$OldSettingsKey = 'HKCU:\Software\wingosen'
# Written by earlier test installs; removed at install and uninstall.
$RetiredSettings = @('IgnoreAfterCaret')

# Values earlier test installs wrote, now the input method's defaults. Install
# leaves them: an app still running an old DLL reads them until it restarts.
# Uninstall removes them, unless set to something else, which someone chose.
$OldRouteSettings = [ordered]@{
    Transitory   = 'messagechars'
    Route        = 'emulated'
    Console      = 'del'
    ConsoleProcs = 'alacritty.exe'
}

# Settings whose default went from on to off in settings version 1. Install
# writes them out where unset: 1 for users of earlier releases, who keep them
# on, 0 for others. Never left unset, an app still running an earlier input
# method reads what the window shows.
$DefaultOffSettings = @('ChatShorthand', 'FixTypos')
$SettingsVersion = 1
# Files in the data folder that only typing fills.
$LearnedFiles = @('learned-diacritics', 'kept-chat-shorthand')

# A user of an earlier release has the hotkeys every install since Ctrl+Shift
# moved to Windows saved, or, after an uninstall, values in the settings key
# or a macro table, or words learned from typing. An empty key or another file
# in the data folder tells nothing: a running Ngo Sen program can make them.
# The decision is recorded before the switches are written, so an install
# stopped halfway decides the same when run again.
# Run after Move-OldSettings and before this install writes the key.
function Update-SettingsVersion([bool]$ask) {
    # Left by an install stopped before it finished.
    if (-not $ask) { Remove-ItemProperty $SettingsKey 'AskSwitching' -ErrorAction SilentlyContinue }
    $key = Get-Item $SettingsKey -ErrorAction SilentlyContinue
    $names = if ($key) { @($key.GetValueNames() | Where-Object { $_ }) } else { @() }
    if ($names -contains 'SettingsVersion' -and [int]$key.GetValue('SettingsVersion') -ge $SettingsVersion) { return }
    if ($names -contains 'SettingsEarlierUser') {
        # Decided by an install stopped before it finished: what it wrote
        # since is no evidence.
        $had = [int]$key.GetValue('SettingsEarlierUser') -eq 1
    } else {
        $had = (Test-Path $SavedHotkeysKey) -or $names.Count -gt 0 -or (Test-Path "$SettingsKey\Macros") -or
            @($LearnedFiles | ForEach-Object { Get-Item -LiteralPath (Join-Path $DataDir $_) -Force -ErrorAction SilentlyContinue } |
                Where-Object { $_.Length -gt 0 }).Count -gt 0
        if (-not $key) { New-Item $SettingsKey -Force | Out-Null }
        Set-ItemProperty $SettingsKey 'SettingsEarlierUser' ([int]$had) -Type DWord
    }
    $key = Get-Item $SettingsKey
    foreach ($name in $DefaultOffSettings) {
        # Input methods read these as DWORDs only; any other kind was unset, so on, to earlier ones.
        $kept = $key.GetValueNames() -contains $name -and $key.GetValueKind($name) -eq 'DWord'
        if (-not $kept) { Set-ItemProperty $SettingsKey $name ([int][bool]$had) -Type DWord }
    }
    # Macros while typing English: on for new users only, as on Linux. Unset means off.
    if (-not $had -and $key.GetValueNames() -notcontains 'MacrosInEnglish') {
        Set-ItemProperty $SettingsKey 'MacrosInEnglish' 1 -Type DWord
    }
    # The tray program then asks how to switch, once.
    if ($ask -and -not $had) { Set-ItemProperty $SettingsKey 'AskSwitching' 1 -Type DWord }
    Set-ItemProperty $SettingsKey 'SettingsVersion' $SettingsVersion -Type DWord
}

function Remove-RetiredSettings([switch]$OldRoutes) {
    if (-not (Test-Path $SettingsKey)) { return }
    foreach ($name in $RetiredSettings) {
        Remove-ItemProperty $SettingsKey $name -ErrorAction SilentlyContinue
    }
    if (-not $OldRoutes) { return }
    $key = Get-Item $SettingsKey
    foreach ($name in $OldRouteSettings.Keys) {
        if ("$($key.GetValue($name))" -eq $OldRouteSettings[$name]) {
            Remove-ItemProperty $SettingsKey $name -ErrorAction SilentlyContinue
        }
    }
}

function Get-RegisteredDll([switch]$X86) {
    $view = if ($X86) { 'WOW6432Node\' } else { '' }
    $key = "Registry::HKEY_LOCAL_MACHINE\SOFTWARE\Classes\${view}CLSID\$Clsid\InprocServer32"
    if (Test-Path $key) { (Get-ItemProperty $key).'(default)' }
}

function Invoke-Regsvr32([string]$dll, [switch]$Unregister, [switch]$X86) {
    $argList = @('/s')
    if ($Unregister) { $argList += '/u' }
    $exe = if ($X86) { $Regsvr32x86 } else { "$env:SystemRoot\System32\regsvr32.exe" }
    $p = Start-Process $exe -ArgumentList ($argList + "`"$dll`"") -PassThru
    [void]$p.Handle
    if (-not $p.WaitForExit(120000)) {
        Stop-Process -InputObject $p -Force -ErrorAction SilentlyContinue
        # Not left running once this process lets the next install start.
        $p.WaitForExit()
        throw "regsvr32 $argList $dll did not finish in 2 minutes; an antivirus may be holding it"
    }
    if ($p.ExitCode -ne 0) { throw "regsvr32 $argList $dll failed with exit code $($p.ExitCode)" }
}

# Both DLLs register the same input profile: unregistering either removes it.
function Unregister-All {
    $old32 = Get-RegisteredDll -X86
    if ($old32 -and (Test-Path $old32)) { Invoke-Regsvr32 $old32 -Unregister -X86 }
    $old = Get-RegisteredDll
    if ($old -and (Test-Path $old)) { Invoke-Regsvr32 $old -Unregister }
}

# Other Vietnamese keyboards the user had (Windows' own Telex, Number Key and
# Vietnamese layout, or another input method) leave the Vietnamese language at
# install, so Win+Space cannot land on one by mistake. Uninstall puts back the
# ones saved here; Default is the default input method to put back ('' none).
$SavedInputMethodsKey = 'HKCU:\Software\NgoSen\WindowsInputMethods'
$UserProfileKey = 'HKCU:\Control Panel\International\User Profile'

function Get-SavedInputMethods {
    $item = Get-ItemProperty $SavedInputMethodsKey -ErrorAction SilentlyContinue
    if ($item -and $item.PSObject.Properties['Removed']) { return @($item.Removed | Where-Object { $_ }) }
    return @()
}

# Whether a tip ("042A:0000042A" layout, or "042A:{clsid}{profile}") is still
# on this machine: an input method uninstalled since is not put back.
function Test-InputMethodPresent([string]$tip) {
    if ($tip -match '^([0-9A-Fa-f]{4}):([0-9A-Fa-f]{8})$') {
        return Test-Path "HKLM:\SYSTEM\CurrentControlSet\Control\Keyboard Layouts\$($Matches[2])"
    }
    if ($tip -match '^([0-9A-Fa-f]{4}):(\{[0-9A-Fa-f-]{36}\})(\{[0-9A-Fa-f-]{36}\})$') {
        return Test-Path "HKLM:\SOFTWARE\Microsoft\CTF\TIP\$($Matches[2])\LanguageProfile\0x0000$($Matches[1])\$($Matches[3])"
    }
    return $false
}

function Get-DefaultInputMethod {
    [string](Get-ItemProperty $UserProfileKey -ErrorAction SilentlyContinue).InputMethodOverride
}

# Whether this script runs as another account than the one signed in to its
# session: a standard user elevated with an administrator's password. Asks
# Windows for the session's user; when it cannot tell, it answers yes, so
# only the machine part runs and the user finishes with install.cmd.
function Test-OtherAccount {
    try {
        Add-Type -Namespace NgoSen -Name Session -MemberDefinition @'
[DllImport("wtsapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
public static extern bool WTSQuerySessionInformationW(IntPtr server, int session, int infoClass, out IntPtr buffer, out int bytes);
[DllImport("wtsapi32.dll")]
public static extern void WTSFreeMemory(IntPtr memory);
'@ -ErrorAction SilentlyContinue
        $session = [Diagnostics.Process]::GetCurrentProcess().SessionId
        $parts = foreach ($class in 7, 5) {
            # WTSDomainName, WTSUserName
            $buf = [IntPtr]::Zero; $n = 0
            if (-not [NgoSen.Session]::WTSQuerySessionInformationW([IntPtr]::Zero, $session, $class, [ref]$buf, [ref]$n)) { return $true }
            try { [Runtime.InteropServices.Marshal]::PtrToStringUni($buf) } finally { [NgoSen.Session]::WTSFreeMemory($buf) }
        }
        if (-not $parts[1]) { return $true }
        $account = New-Object Security.Principal.NTAccount($parts[0], $parts[1])
        $sid = $account.Translate([Security.Principal.SecurityIdentifier]).Value
        return $sid -ne [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    } catch {
        return $true
    }
}

# Whether this script runs as the user signed in to this session. A standard
# user who elevates with another account's password runs it as that account:
# then the keyboards of the wrong user would be changed, so they are left
# alone. False when it cannot tell: leaving them only costs the clean-up.
function Test-SignedInUser {
    try {
        $session = [Diagnostics.Process]::GetCurrentProcess().SessionId
        $me = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
        $shells = @(Get-CimInstance Win32_Process -Filter "Name='explorer.exe' AND SessionId=$session" -OperationTimeoutSec 20 -ErrorAction Stop)
        if ($shells.Count -eq 0) { return $false }
        foreach ($shell in $shells) {
            $owner = Invoke-CimMethod -InputObject $shell -MethodName GetOwnerSid -OperationTimeoutSec 20 -ErrorAction Stop
            if ($owner.ReturnValue -ne 0 -or $owner.Sid -ne $me) { return $false }
        }
        return $true
    } catch {
        return $false
    }
}

# Ngo Sen types on the US layout, and Windows hides the "Vietnamese - US" entry
# that comes with it by naming that layout here.
$HiddenLayoutsKey = 'HKCU:\Software\Microsoft\CTF\HiddenDummyLayouts'

# For accounts where an earlier install left the wrong layout named: the entry
# shows beside Ngo Sen, and setting the language list again does not correct
# it. Seen from the next sign-in on.
function Repair-HiddenLayout {
    $tips = @(Get-WinUserLanguageList | ForEach-Object { $_.InputMethodTips })
    if (($tips -inotcontains $Tip) -or ($tips -icontains '042A:00000409')) { return }
    $layouts = 'HKCU:\Keyboard Layout'
    $substitutes = Get-Item "$layouts\Substitutes" -ErrorAction SilentlyContinue
    if (-not $substitutes -or $substitutes.GetValue('0000042a') -ne '00000409') { return }
    if (-not (Test-Path $HiddenLayoutsKey)) { New-Item $HiddenLayoutsKey -Force | Out-Null }
    if ((Get-Item $HiddenLayoutsKey).GetValue('0000042a') -eq '00000409') { return }
    Set-ItemProperty $HiddenLayoutsKey '0000042a' '00000409' -Type String
    if ($tips -icontains '042A:0000042A') { return }
    # The Vietnamese layout came along without being in the language list.
    $preload = Get-Item "$layouts\Preload"
    $names = @($preload.GetValueNames() | Where-Object { $_ -match '^\d+$' } | Sort-Object { [int]$_ })
    $all = @($names | ForEach-Object { $preload.GetValue($_) })
    $keep = @($all | Where-Object { -not ($_ -match '^d...042a$' -and $substitutes.GetValue($_) -eq '0000042a') })
    if ($keep.Count -eq $all.Count) { return }
    # Windows reads the numbers up to the first gap.
    for ($i = 0; $i -lt $names.Count; $i++) {
        if ($i -lt $keep.Count) { Set-ItemProperty "$layouts\Preload" $names[$i] $keep[$i] -Type String }
        else { Remove-ItemProperty "$layouts\Preload" $names[$i] }
    }
    foreach ($gone in $all | Where-Object { $keep -inotcontains $_ }) { Remove-ItemProperty "$layouts\Substitutes" $gone }
}

# Adding Vietnamese can load Windows' own Vietnamese layout beside the US one
# the profile asks for: the number row then types Vietnamese letters, in
# password boxes too, until the next sign-in. Windows unloads only layouts
# that leave the language list, so that one is listed and taken off again.
$StockVietnamese = 0x042A042A
function Test-StockLayoutLoaded {
    Add-Type -Namespace NgoSen -Name Layouts -MemberDefinition @'
[DllImport("user32.dll")]
public static extern int GetKeyboardLayoutList(int count, IntPtr[] layouts);
'@ -ErrorAction SilentlyContinue
    $layouts = New-Object IntPtr[] 64
    $count = [NgoSen.Layouts]::GetKeyboardLayoutList($layouts.Length, $layouts)
    for ($i = 0; $i -lt $count; $i++) {
        if (($layouts[$i].ToInt64() -band 0xFFFFFFFFL) -eq $StockVietnamese) { return $true }
    }
    $false
}

# The sign-in and lock screens do not load Ngo Sen: Windows 10 types with its own
# Vietnamese layout when "Ngo Sen" is picked there, and digits in the password
# become Vietnamese letters. Naming the US layout here, as Windows does for the
# user, keeps them digits from the next time the screen is locked.
$SignInLayoutKey = 'Registry::HKEY_USERS\.DEFAULT\Keyboard Layout'
# Not under $MachineKey, which every install empties.
$SignInRecordKey = 'Registry::HKEY_USERS\.DEFAULT\Software\NgoSen'
function Set-SignInLayout {
    $substitutes = Get-Item "$SignInLayoutKey\Substitutes" -ErrorAction SilentlyContinue
    if ($substitutes -and $null -ne $substitutes.GetValue('0000042a')) { return }
    # Someone who put the Vietnamese layout on the sign-in screen may have a
    # password typed with it.
    $preload = Get-Item "$SignInLayoutKey\Preload" -ErrorAction SilentlyContinue
    if ($preload) {
        $listed = @($preload.GetValueNames() | ForEach-Object { $preload.GetValue($_) })
        if ($substitutes) { $listed += @($substitutes.GetValueNames() | ForEach-Object { $substitutes.GetValue($_) }) }
        if ($listed -icontains '0000042a') { return }
    }
    # No -Force: it empties a key that is there.
    if (-not $substitutes) { New-Item "$SignInLayoutKey\Substitutes" | Out-Null }
    Set-ItemProperty "$SignInLayoutKey\Substitutes" '0000042a' '00000409' -Type String
    # Recorded last: a record without our value would claim someone else's.
    if (-not (Test-Path $SignInRecordKey)) { New-Item $SignInRecordKey | Out-Null }
    Set-ItemProperty $SignInRecordKey 'SignInLayout' '00000409' -Type String
}

# Only what an install put there, and only while it is unchanged.
function Restore-SignInLayout {
    $record = Get-Item $SignInRecordKey -ErrorAction SilentlyContinue
    if (-not $record) { return }
    $ours = $record.GetValue('SignInLayout')
    if (-not $ours) { return }
    $substitutes = Get-Item "$SignInLayoutKey\Substitutes" -ErrorAction SilentlyContinue
    if ($substitutes -and $substitutes.GetValue('0000042a') -eq $ours) {
        Remove-ItemProperty "$SignInLayoutKey\Substitutes" '0000042a'
    }
    # The key is also the settings of the SYSTEM account.
    Remove-ItemProperty $SignInRecordKey 'SignInLayout'
    $record = Get-Item $SignInRecordKey
    if ($record.ValueCount -eq 0 -and $record.SubKeyCount -eq 0) { Remove-Item $SignInRecordKey }
}

# In the style of UniKey, with a Vietnamese keyboard of the user's own.
function Hide-DummyLayout {
    $tips = @(Get-WinUserLanguageList | Where-Object { $_.LanguageTag -match '^vi(-|$)' } | ForEach-Object { $_.InputMethodTips })
    if ($tips.Count -eq 0) { return }
    if ($tips -icontains '042A:00000409') {
        Remove-ItemProperty $HiddenLayoutsKey '0000042a' -ErrorAction SilentlyContinue
        return
    }
    $substitutes = Get-Item 'HKCU:\Keyboard Layout\Substitutes' -ErrorAction SilentlyContinue
    if (-not $substitutes -or $substitutes.GetValue('0000042a') -ne '00000409') { return }
    if (-not (Test-Path $HiddenLayoutsKey)) { New-Item $HiddenLayoutsKey -Force | Out-Null }
    Set-ItemProperty $HiddenLayoutsKey '0000042a' '00000409' -Type String
}

# Writing the list also resets the date, time and number formats to those of its
# first language when the user never picked any: 28/12 became 12/28. Every write
# goes through here, with that turned off meanwhile.
function Set-WinUserLanguageList($LanguageList, [switch]$Force) {
    $optedOut = Get-WinCultureFromLanguageListOptOut
    if (-not $optedOut) {
        Set-WinCultureFromLanguageListOptOut -OptOut $true
        # Windows 11 writes the old list back a moment after this.
        Start-Sleep -Seconds 1
    }
    try { International\Set-WinUserLanguageList $LanguageList -Force:$Force }
    finally { if (-not $optedOut) { Set-WinCultureFromLanguageListOptOut -OptOut $false } }
    # The write puts the first language first again, over the default the user picked.
    $default = [string](Get-ItemProperty 'HKCU:\Control Panel\International\User Profile' -ErrorAction SilentlyContinue).InputMethodOverride
    if ($default -and @(Get-WinUserLanguageList | ForEach-Object { $_.InputMethodTips }) -icontains $default) {
        try { Set-WinDefaultInputMethodOverride -InputTip $default } catch { Write-Host ('The default keyboard was not set again: ' + $_) }
    }
}

# Right after Ngo Sen is registered again, Windows 11 can refuse a list that
# holds it, and leaves the languages without keyboards; it can also take the
# list and drop a keyboard. Read back and written again after a moment.
# $Was: what to go back to when Windows never takes it; it may be changed.
function Save-LanguageList($LanguageList, $Was = (Get-WinUserLanguageList)) {
    $wanted = @($LanguageList | ForEach-Object { $_.InputMethodTips } | Where-Object { $_ })
    foreach ($try in 1..$ListTries) {
        $refused = $null
        try {
            Set-WinUserLanguageList $LanguageList -Force
            $now = Get-ListedKeyboards
            $lost = @($wanted | Where-Object { $now -inotcontains $_ })
            if ($lost.Count -eq 0) { return }
        } catch { $refused = $_ }
        $why = if ($refused) { "refused: $refused" } else { "kept without $($lost -join ', ')" }
        Write-Host "The language list was $why (try $try of $ListTries)."
        if ($try -lt $ListTries) { Start-Sleep -Seconds 1 }
    }
    # Another keyboard alone, such as one Windows no longer has, does not stop this.
    if (-not $refused -and $now.Count -gt 0 -and @($lost | Where-Object { Test-OurTip $_ }).Count -eq 0) { return }
    Restore-LanguageList $Was
    if ($refused) { throw $refused }
    throw 'Windows did not keep the keyboards in the language list.'
}
$ListTries = 6

# The cmdlet hands over the whole list at once: no keyboards at all comes as one null.
function Get-ListedKeyboards {
    , @(Get-WinUserLanguageList | ForEach-Object { $_.InputMethodTips } | Where-Object { $_ })
}

# A refused list leaves the user with no keyboard at all. The earlier one can
# hold Ngo Sen too and be refused as well, or be empty from such a failure:
# then it goes back without Ngo Sen, and last with the US keyboard. Its
# languages stay: without Vietnamese, the next install would drop the saved
# keyboards.
function Restore-LanguageList($Was) {
    foreach ($step in 'as it was', "without $AppName", 'with the US keyboard') {
        if ($step -ne 'as it was') {
            foreach ($lang in $Was) {
                foreach ($m in @($lang.InputMethodTips | Where-Object { $step -like 'with the*' -or (Test-OurTip $_) })) {
                    [void]$lang.InputMethodTips.Remove($m)
                }
            }
        }
        if ($step -like 'with the*') {
            $en = $Was | Where-Object { $_.LanguageTag -eq 'en-US' } | Select-Object -First 1
            if (-not $en) {
                $Was.Add('en-US')
                $en = $Was | Where-Object { $_.LanguageTag -eq 'en-US' } | Select-Object -First 1
                $en.InputMethodTips.Clear()
            }
            $en.InputMethodTips.Add('0409:00000409')
        }
        try {
            Set-WinUserLanguageList $Was -Force
            $now = Get-ListedKeyboards
            $lost = @($Was | ForEach-Object { $_.InputMethodTips } | Where-Object { $_ -and $now -inotcontains $_ })
            if ($now.Count -gt 0 -and @($lost | Where-Object { Test-OurTip $_ }).Count -eq 0) {
                Write-Host "The earlier language list was put back $step."
                return
            }
        } catch { Write-Host "The earlier language list was refused: $_" }
    }
}

function Repair-LoadedLayout {
    $stock = '042A:0000042A'
    $list = Get-WinUserLanguageList
    $vi = $list | Where-Object { $_.LanguageTag -eq 'vi' } | Select-Object -First 1
    # One the user keeps in the list stays loaded.
    if (-not $vi -or ($vi.InputMethodTips -icontains $stock) -or -not (Test-StockLayoutLoaded)) { return }
    # Read before the stock layout goes in, which must not come back with it.
    $was = Get-WinUserLanguageList
    $wasToo = Get-WinUserLanguageList
    $vi.InputMethodTips.Add($stock)
    try { Save-LanguageList $list $was }
    catch { Write-Host "The number row may need a restart: $_" }
    # What counts is the list without it.
    [void]$vi.InputMethodTips.Remove($stock)
    Save-LanguageList $list $wasToo
}

# Ngo Sen under any language: Vietnamese, or the English one the settings
# window moved it to.
function Test-OurTip([string]$tip) {
    $tip.Length -eq 4 + $TipSuffix.Length -and $tip.EndsWith($TipSuffix, [StringComparison]::OrdinalIgnoreCase)
}

# The US layout Ngo Sen typed on under Vietnamese stays in the keyboard list as
# "Vietnamese - US" after Vietnamese left the language list, also after the
# next sign-in, and Windows' settings do not show it to take off.
function Remove-LeftoverLayout {
    if (@(Get-WinUserLanguageList | Where-Object { $_.LanguageTag -match '^vi(-|$)' }).Count -gt 0) { return }
    $layouts = 'HKCU:\Keyboard Layout'
    $substitutes = Get-Item "$layouts\Substitutes" -ErrorAction SilentlyContinue
    if (-not $substitutes -or $substitutes.GetValue('0000042a') -ne '00000409') { return }
    $preload = Get-Item "$layouts\Preload" -ErrorAction SilentlyContinue
    if (-not $preload) { return }
    $names = @($preload.GetValueNames() | Where-Object { $_ -match '^\d+$' } | Sort-Object { [int]$_ })
    $keep = @($names | ForEach-Object { $preload.GetValue($_) } | Where-Object { $_ -ne '0000042a' })
    if ($keep.Count -eq 0) { return }
    # Windows reads the numbers up to the first gap.
    for ($i = 0; $i -lt $names.Count; $i++) {
        if ($i -lt $keep.Count) { Set-ItemProperty "$layouts\Preload" $names[$i] $keep[$i] -Type String }
        else { Remove-ItemProperty "$layouts\Preload" $names[$i] }
    }
    Remove-ItemProperty "$layouts\Substitutes" '0000042a'
    Remove-ItemProperty $HiddenLayoutsKey '0000042a' -ErrorAction SilentlyContinue
    if (-not (Test-SignedInUser)) { return }
    Add-Type -Namespace NgoSen -Name Leftover -MemberDefinition '[DllImport("user32.dll")] public static extern bool UnloadKeyboardLayout(IntPtr layout);' -ErrorAction SilentlyContinue
    [void][NgoSen.Leftover]::UnloadKeyboardLayout([IntPtr]0x0409042A)
}

# The user picked the style of UniKey in the settings window: the keyboard
# sits under an English language, the taskbar keeps showing English, and
# Windows' Ctrl+Shift between the keyboards of one language switches the two.
function Test-EnglishStyle {
    $ours = @(Get-WinUserLanguageList | ForEach-Object { $_.InputMethodTips } | Where-Object { Test-OurTip $_ })
    # Vietnamese counts first, as in the settings window: an entry left
    # under English beside it switches nothing.
    $ours.Count -gt 0 -and @($ours | Where-Object { $_ -ieq $Tip }).Count -eq 0
}

function Add-TipToUser {
    # An install leaves that style as the user set it up.
    if (Test-EnglishStyle) { Remove-LeftoverLayout; Hide-DummyLayout; return }
    # Set-WinUserLanguageList is what persists the list on Windows 10/11;
    # InstallLayoutOrTip only changes the running session.
    $list = Get-WinUserLanguageList
    $vi = $list | Where-Object { $_.LanguageTag -eq 'vi' } | Select-Object -First 1
    $others = @()
    $signedIn = Test-SignedInUser
    if (-not $vi) {
        # Keyboards saved by an earlier install went with the Vietnamese
        # language the user removed since: they are not put back.
        # The backup and this list belong to the same account, whoever runs this.
        # Taken off for Ngo Sen alone, it left them to put back.
        $place = (Get-ItemProperty $SettingsKey -ErrorAction SilentlyContinue).RemovedVietnamese
        if ($null -eq $place -and (Test-Path $SavedInputMethodsKey)) { Remove-Item $SavedInputMethodsKey -Recurse -Force }
        $vi = (New-WinUserLanguageList 'vi')[0]
        $list.Insert($(if ($null -ne $place) { [Math]::Min([int]$place, $list.Count) } else { $list.Count }), $vi)
        # A new language comes with the Windows Vietnamese keyboard; keep only ours.
        $vi.InputMethodTips.Clear()
        # Registering the 32-bit DLL makes Windows name the Vietnamese layout
        # here, and it keeps a value it finds.
        Remove-ItemProperty $HiddenLayoutsKey '0000042a' -ErrorAction SilentlyContinue
    } elseif ($signedIn) {
        $others = @($vi.InputMethodTips | Where-Object { $_ -ine $Tip })
    } else {
        Write-Host 'Could not tell that this runs as the signed-in user: other Vietnamese keyboards were left in the list.' -ForegroundColor Yellow
    }
    $default = Get-DefaultInputMethod
    if ($others.Count -gt 0) {
        # Saved before the list changes: a failure after it still leaves what
        # uninstall needs. A reinstall adds to what the first install saved.
        if (-not (Test-Path $SavedInputMethodsKey)) { New-Item $SavedInputMethodsKey -Force | Out-Null }
        $saved = @(Get-SavedInputMethods)
        $all = $saved + @($others | Where-Object { $saved -inotcontains $_ })
        Set-ItemProperty $SavedInputMethodsKey 'Removed' ([string[]]$all) -Type MultiString
        # The newest default the user picked is the one to put back.
        if ($others -icontains $default) { Set-ItemProperty $SavedInputMethodsKey 'Default' $default -Type String }
        foreach ($o in $others) { [void]$vi.InputMethodTips.Remove($o) }
    }
    if (-not ($vi.InputMethodTips | Where-Object { $_ -ieq $Tip })) { $vi.InputMethodTips.Add($Tip) }
    # English is typed with another language's keyboard, chosen by Ctrl+Shift
    # or Win+Space. A list of Vietnamese alone gets US English, last so the
    # display language and the languages apps are told stay first.
    $plain = @($list | Where-Object { $_.LanguageTag -ne 'vi' -and $_.InputMethodTips.Count -gt 0 })
    if ($plain.Count -eq 0) {
        $list.Add('en-US')
        if (-not (Test-Path $SettingsKey)) { New-Item $SettingsKey -Force | Out-Null }
        Set-ItemProperty $SettingsKey 'AddedEnglish' 1 -Type DWord
        Write-Host 'English (US keyboard) was added to your languages, to type English with.'
    }
    Save-LanguageList $list
    Remove-ItemProperty $SettingsKey 'RemovedVietnamese' -ErrorAction SilentlyContinue
    Repair-HiddenLayout
    if ($signedIn) { Repair-LoadedLayout }
    # A default that is one of the removed keyboards becomes Ngo Sen, also
    # when an earlier install removed it but failed before this step.
    if ($signedIn -and $default -and (@(Get-SavedInputMethods) -icontains $default)) { Set-WinDefaultInputMethodOverride -InputTip $Tip }
    if ($others.Count -gt 0) {
        Write-Host "$($others.Count) other Vietnamese keyboard(s) taken off the language list; uninstalling $AppName puts them back."
    }
}

function Remove-TipFromUser {
    $list = Get-WinUserLanguageList
    $changed = $false
    $emptied = @()
    # Only into a Vietnamese language still in the list: one the user removed
    # since stays removed.
    $vi = $list | Where-Object { $_.LanguageTag -eq 'vi' } | Select-Object -First 1
    $restore = @(Get-SavedInputMethods | Where-Object { Test-InputMethodPresent $_ })
    # The settings window took Vietnamese off for Ngo Sen alone: back where it was.
    $place = (Get-ItemProperty $SettingsKey -ErrorAction SilentlyContinue).RemovedVietnamese
    if (-not $vi -and $null -ne $place -and $restore.Count -gt 0) {
        $vi = (New-WinUserLanguageList 'vi')[0]
        $vi.InputMethodTips.Clear()
        # With its keyboards: the English added at the install goes only beside one.
        foreach ($r in $restore) { $vi.InputMethodTips.Add($r) }
        $list.Insert([Math]::Min([int]$place, $list.Count), $vi)
        $changed = $true
    }
    if (-not $vi) { $restore = @() }
    # The English keyboards the settings window took off for Ngo Sen alone,
    # first: a language left empty would get its default one instead.
    $english = @((Get-ItemProperty $SettingsKey -ErrorAction SilentlyContinue).RemovedEnglish | Where-Object { $_ })
    $englishDefault = [string](Get-ItemProperty $SettingsKey -ErrorAction SilentlyContinue).RemovedEnglishDefault
    $back = @()
    foreach ($e in $english) {
        $tag, $t, $at = $e.Split('=')
        $lang = $list | Where-Object { $_.LanguageTag -eq $tag } | Select-Object -First 1
        if ($lang -and (Test-InputMethodPresent $t) -and $lang.InputMethodTips -inotcontains $t) {
            $lang.InputMethodTips.Insert([Math]::Min([int]$at, $lang.InputMethodTips.Count), $t)
            $back += $t
            $changed = $true
        }
    }
    foreach ($lang in $list) {
        $match = @($lang.InputMethodTips | Where-Object { Test-OurTip $_ })
        foreach ($m in $match) { [void]$lang.InputMethodTips.Remove($m); $changed = $true }
        if ($match.Count -eq 0 -or $lang.InputMethodTips.Count -gt 0) { continue }
        if ($match[0] -ieq $Tip) {
            # Only a language that we alone kept in the list goes with it.
            if (-not ($restore.Count -gt 0 -and $lang -eq $vi)) { $emptied += $lang }
        } else {
            # An English language is the user's own: it stays, with its
            # own keyboard.
            # Its own layout where Windows has one (0809), the US one
            # otherwise (0C09).
            $id = $match[0].Substring(0, 4)
            $own = "0000$id"
            if (-not (Test-InputMethodPresent "${id}:$own")) { $own = '00000409' }
            $lang.InputMethodTips.Add("${id}:$own")
        }
    }
    foreach ($e in $emptied) { [void]$list.Remove($e) }
    # English that install added, while it still has only the US keyboard.
    $added = Get-ItemProperty $SettingsKey -Name 'AddedEnglish' -ErrorAction SilentlyContinue
    if ($added) {
        $en = $list | Where-Object { $_.LanguageTag -eq 'en-US' } | Select-Object -First 1
        # Kept when it is the last language with a keyboard: Windows needs one.
        $rest = @($list | Where-Object { $_ -ne $en -and $_.InputMethodTips.Count -gt 0 })
        if ($en -and $rest.Count -gt 0 -and @($en.InputMethodTips).Count -eq 1 -and $en.InputMethodTips[0] -ieq '0409:00000409') {
            [void]$list.Remove($en); $changed = $true
        }
        Remove-ItemProperty $SettingsKey 'AddedEnglish' -ErrorAction SilentlyContinue
    }
    foreach ($r in $restore) {
        if (-not ($vi.InputMethodTips | Where-Object { $_ -ieq $r })) { $vi.InputMethodTips.Add($r); $changed = $true }
    }
    # Windows can drop a keyboard from a list written at once: checked before the record of it goes.
    $wanted = @($list | ForEach-Object { $_.InputMethodTips } | Where-Object { $back -icontains $_ -or $restore -icontains $_ })
    $lost = @()
    if ($changed) {
        Save-LanguageList $list
        $now = @(Get-WinUserLanguageList | ForEach-Object { $_.InputMethodTips })
        $lost = @($wanted | Where-Object { $now -inotcontains $_ })
    }
    if ($lost.Count -gt 0) {
        Write-Warning "Windows did not take these keyboards back: $($lost -join ', '). Add them in Settings, Time & language."
    }
    Remove-LeftoverLayout
    $saved = Get-ItemProperty $SavedInputMethodsKey -ErrorAction SilentlyContinue
    # Only a default that is still ours goes back; one the user picked since stays.
    if (Test-OurTip (Get-DefaultInputMethod)) {
        if ($saved -and $saved.PSObject.Properties['Default'] -and $saved.Default -and
            ($restore -icontains $saved.Default)) {
            Set-WinDefaultInputMethodOverride -InputTip $saved.Default
        } elseif ($englishDefault -and @(Get-WinUserLanguageList | ForEach-Object { $_.InputMethodTips }) -icontains $englishDefault) {
            Set-WinDefaultInputMethodOverride -InputTip $englishDefault
        } else {
            Remove-ItemProperty $UserProfileKey 'InputMethodOverride' -ErrorAction SilentlyContinue
        }
    }
    if ($lost.Count -eq 0) {
        if (Test-Path $SavedInputMethodsKey) { Remove-Item $SavedInputMethodsKey -Recurse -Force }
        Remove-ItemProperty $SettingsKey 'RemovedEnglish', 'RemovedEnglishDefault', 'RemovedVietnamese' -ErrorAction SilentlyContinue
    }
}

# Deletes a file now, or at the next restart when a running app still has it loaded.
function Remove-FileOrLater([string]$path) {
    Remove-Item $path -Force -ErrorAction SilentlyContinue
    if (Test-Path $path) {
        # MOVEFILE_DELAY_UNTIL_REBOOT. Not queued either, a restart would not
        # remove it: reporting it as pending would be wrong.
        if (-not [NgoSen.Native]::MoveFileEx($path, [NullString]::Value, 4)) {
            throw "$path could not be removed, now or at the next restart"
        }
        return $false
    }
    return $true
}

# Paths Windows deletes or renames at the next restart, queued by an earlier
# install or uninstall while an app still had the file loaded. Read only:
# other programs keep their own entries there.
function Get-PendingRestartPaths {
    $key = 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager'
    $ops = (Get-ItemProperty $key -Name PendingFileRenameOperations -ErrorAction SilentlyContinue).PendingFileRenameOperations
    # Entries read '\??\C:\...', on Windows 11 with a prefix: '*1\??\C:\...'.
    @($ops | Where-Object { $_ } | ForEach-Object { $_ -replace '^[^\\]*\\\?\?\\', '' })
}

# Where to copy a new DLL. Not over a file of the same name, which may still
# be loaded, nor onto a path queued for deletion at the next restart: Windows
# would delete the new file in its place, even when the old one is gone.
function Get-FreeDllPath([string]$dir, [string]$name) {
    $pending = Get-PendingRestartPaths
    $stem = [IO.Path]::GetFileNameWithoutExtension($name)
    $ext = [IO.Path]::GetExtension($name)
    $path = Join-Path $dir $name
    $n = 2
    while ((Test-Path $path) -or ($pending -contains $path)) {
        $path = Join-Path $dir "$stem-$n$ext"
        $n++
    }
    $path
}

function Remove-OldFiles {
    $current = @((Get-RegisteredDll), (Get-RegisteredDll -X86))
    foreach ($dir in $Dest, $Dest32) {
        Get-ChildItem $dir -Filter 'ngosen-tsf*.dll' -ErrorAction SilentlyContinue |
            Where-Object { $current -notcontains $_.FullName } |
            ForEach-Object { [void](Remove-FileOrLater $_.FullName) }
    }
    # With the copies an interrupted earlier install may have left beside them.
    foreach ($name in $DroppedFiles) {
        foreach ($file in $name, "$name.new", "$name.old", "$name.bak") {
            $path = Join-Path $Dest $file
            if (Test-Path -LiteralPath $path) { [void](Remove-FileOrLater $path) }
        }
    }
}

# Whether the machine part of the package in $from is installed as it is:
# every file the same, the DLLs registered, nothing queued for deletion. A
# second user then installs without administrator rights.
# Written last by the machine part: the DLL it registered. Registration that
# stopped halfway leaves the old value or none, and the next install runs the
# machine part again.
$MachineKey = 'HKLM:\SOFTWARE\NgoSen'
# The entry in Settings > Apps, and the program it runs: NgoSen-Uninstall.exe,
# built by tools/package.sh, next to the scripts in a package.
$UninstallKey = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\NgoSen'
$UninstallExe = 'NgoSen-Uninstall.exe'

function Install-UninstallEntry([string]$from, [string]$dll) {
    $src = Join-Path $from $UninstallExe
    # A package without it (a build without NSIS) gets no entry: it would
    # have nothing to run.
    if (-not (Test-Path -LiteralPath $src)) { Remove-UninstallEntry; return }
    # A new name each time, like the DLLs: the copy the entry runs now stays
    # until the entry points at the new one, and a copy an uninstall queued
    # for deletion at the next restart keeps its name.
    $old = @(Get-ChildItem $Dest -Filter 'NgoSen-Uninstall*.exe' -ErrorAction SilentlyContinue)
    $exe = Get-FreeDllPath $Dest $UninstallExe
    Copy-Item -LiteralPath $src $exe -Force
    $kb = 0
    foreach ($dir in $Dest, $Dest32) {
        if (Test-Path $dir) {
            $kb += [int](((Get-ChildItem $dir -Recurse -File | Measure-Object Length -Sum).Sum) / 1KB)
        }
    }
    if (-not (Test-Path $UninstallKey)) { New-Item $UninstallKey -Force | Out-Null }
    $values = [ordered]@{
        DisplayName          = $AppName
        DisplayVersion       = (Get-Item -LiteralPath $dll).VersionInfo.ProductVersion
        Publisher            = $AppName
        DisplayIcon          = Join-Path $Dest $SettingsExe
        InstallLocation      = $Dest
        UninstallString      = "`"$exe`""
        QuietUninstallString = "`"$exe`" /S"
        URLInfoAbout         = 'https://github.com/ngosen/wingosen'
    }
    foreach ($name in $values.Keys) { Set-ItemProperty $UninstallKey $name $values[$name] -Type String }
    Set-ItemProperty $UninstallKey 'EstimatedSize' $kb -Type DWord
    Set-ItemProperty $UninstallKey 'NoModify' 1 -Type DWord
    Set-ItemProperty $UninstallKey 'NoRepair' 1 -Type DWord
    $old | Where-Object { $_.FullName -ne $exe } | ForEach-Object { [void](Remove-FileOrLater $_.FullName) }
}

function Remove-UninstallEntry {
    Remove-Item $UninstallKey -Recurse -Force -ErrorAction SilentlyContinue
    if (Test-Path $UninstallKey) { throw "the entry in Settings > Apps could not be removed: $UninstallKey" }
}

# The uninstaller the entry runs, or nothing.
function Get-UninstallerPath {
    $cmd = (Get-ItemProperty $UninstallKey -ErrorAction SilentlyContinue).UninstallString
    if ($cmd) { $cmd.Trim('"') }
}

function Set-MachinePartDone([string]$dll) {
    if (-not (Test-Path $MachineKey)) { New-Item $MachineKey | Out-Null }
    Set-ItemProperty $MachineKey 'InstalledDll' $dll -Type String
}
function Remove-MachinePartDone {
    Remove-Item $MachineKey -Recurse -Force -ErrorAction SilentlyContinue
}

function Test-MachinePartCurrent([string]$from) {
    # A file that cannot be read is not verified: the machine part runs.
    try { Test-MachineFiles $from } catch { $false }
}

# Whether anything of the machine part is left to remove.
function Test-MachinePartPresent {
    (Get-RegisteredDll) -or (Get-RegisteredDll -X86) -or (Test-Path $MachineKey) -or
        @($Dest, $Dest32, $OldDest, $OldDest32 | Where-Object { Test-Path $_ }).Count -gt 0
}

function Test-MachineFiles([string]$from) {
    $done = (Get-ItemProperty $MachineKey -ErrorAction SilentlyContinue).InstalledDll
    if (-not $done -or $done -ne (Get-RegisteredDll)) { return $false }
    # The profile itself, with the US layout under it: unregistering can
    # leave the TIP's empty keys behind.
    $profileKey = "HKLM:\SOFTWARE\Microsoft\CTF\TIP\$Clsid\LanguageProfile\0x0000042a\$ProfileId"
    $profile = Get-ItemProperty $profileKey -ErrorAction SilentlyContinue
    if (-not $profile -or $profile.SubstituteLayout -ne '0x04090409') { return $false }
    if ($profile.IconFile -ne (Get-RegisteredDll)) { return $false }
    $pairs = @()
    foreach ($name in $SettingsFiles) {
        $pairs += , @((Join-Path (Join-Path $from 'settings') $name), (Join-Path $Dest $name))
    }
    foreach ($name in $DiacriticsFiles) {
        $pairs += , @((Join-Path $from $name), (Join-Path $Dest $name))
    }
    $src = Get-ChildItem $from -Filter 'ngosen-tsf-*.dll' | Select-Object -First 1
    if (-not $src) { return $false }
    $pairs += , @($src.FullName, (Get-RegisteredDll))
    $src32 = Get-ChildItem $from -Filter 'ngosen-tsf32-*.dll' | Select-Object -First 1
    if ($src32 -and (Test-Path $Regsvr32x86)) { $pairs += , @($src32.FullName, (Get-RegisteredDll -X86)) }
    if (Test-Path -LiteralPath (Join-Path $from $UninstallExe)) {
        $pairs += , @((Join-Path $from $UninstallExe), (Get-UninstallerPath))
    }
    $pending = Get-PendingRestartPaths
    foreach ($pair in $pairs) {
        $new, $installed = $pair
        if (-not $installed -or -not (Test-Path -LiteralPath $new) -or -not (Test-Path -LiteralPath $installed)) { return $false }
        if ($pending -contains $installed) { return $false }
        if ((Get-FileHash -LiteralPath $new).Hash -ne (Get-FileHash -LiteralPath $installed).Hash) { return $false }
    }
    $true
}

# English and Vietnamese are switched by Windows, between its English
# keyboard and Ngo Sen. Ctrl+Shift, the key Vietnamese typists know, becomes
# Windows' switch between languages ("Language Hotkey"); the switch between
# keyboards of one language ("Layout Hotkey", Ctrl+Shift by default) gives
# it up. Values: 1 Left Alt+Shift, 2 Ctrl+Shift, 3 none. Win+Space still
# switches too.
$ToggleKey = 'HKCU:\Keyboard Layout\Toggle'
$SavedHotkeysKey = 'HKCU:\Software\NgoSen\WindowsHotkeys'

function Get-HotkeyValue([string]$name) {
    $item = Get-ItemProperty $ToggleKey -ErrorAction SilentlyContinue
    if ($item -and $item.PSObject.Properties[$name]) { return [string]$item.$name }
    return $null
}

# In the UniKey style the tray program turns Layout Hotkey off while it runs and
# switches with that key itself (own_mode.rs). Its value, or nothing.
function Get-TakenHotkey {
    $taken = (Get-ItemProperty $SettingsKey -Name 'SwitchTapTaken' -ErrorAction SilentlyContinue).SwitchTapTaken
    switch ($taken) { 'alt-shift' { '1' } 'ctrl-shift' { '2' } }
}

# Gives Windows its key back when the tray program was stopped before it could.
function Restore-TakenHotkey {
    $taken = Get-TakenHotkey
    if ($taken -and (Get-HotkeyValue 'Layout Hotkey') -eq '3') {
        Set-ItemProperty $ToggleKey 'Layout Hotkey' $taken -Type String
        Update-WindowsHotkeys
    }
    Remove-ItemProperty $SettingsKey 'SwitchTapTaken' -ErrorAction SilentlyContinue
}

# What a hotkey does when it is unset: Layout Hotkey defaults to Ctrl+Shift;
# Language Hotkey falls back to the older Hotkey value, then Left Alt+Shift.
function Get-EffectiveHotkey([string]$name) {
    $value = Get-HotkeyValue $name
    $taken = if ($name -eq 'Layout Hotkey' -and $value -eq '3') { Get-TakenHotkey }
    if ($taken) { return $taken }
    if ($null -ne $value) { return $value }
    switch ($name) {
        'Layout Hotkey' { return '2' }
        'Language Hotkey' { $old = Get-HotkeyValue 'Hotkey'; if ($null -ne $old) { return $old } else { return '1' } }
    }
    return $null
}

# The toggle values as they are now, to put back exactly if a step fails.
function Get-HotkeyValues {
    $values = @{}
    foreach ($name in 'Language Hotkey', 'Hotkey', 'Layout Hotkey') { $values[$name] = Get-HotkeyValue $name }
    $values
}

function Set-HotkeyValues([hashtable]$values) {
    foreach ($name in $values.Keys) {
        if ($null -eq $values[$name]) { Remove-ItemProperty $ToggleKey $name -ErrorAction SilentlyContinue }
        else { Set-ItemProperty $ToggleKey $name $values[$name] -Type String }
    }
    Update-WindowsHotkeys
}

function Update-WindowsHotkeys {
    # SPI_SETLANGTOGGLE: Windows reads the toggle values again now.
    [void][NgoSen.Native]::SystemParametersInfo(0x5B, 0, [IntPtr]::Zero, 0)
}

# The value install sets for each toggle; 'Hotkey' is the older name of
# 'Language Hotkey', which some Windows versions still read.
function Get-OurHotkey([string]$name) {
    if ($name -eq 'Layout Hotkey') { '3' } else { '2' }
}

function Set-WindowsCtrlShift {
    if (-not (Test-Path $ToggleKey)) { New-Item $ToggleKey -Force | Out-Null }
    if (-not (Test-Path $SavedHotkeysKey)) { New-Item $SavedHotkeysKey -Force | Out-Null }
    $saved = Get-ItemProperty $SavedHotkeysKey
    foreach ($name in 'Language Hotkey', 'Hotkey', 'Layout Hotkey') {
        $ours = Get-OurHotkey $name
        # Only a layout switch on Ctrl+Shift is in the way; Alt+Shift stays.
        if ($name -eq 'Layout Hotkey' -and (Get-EffectiveHotkey $name) -ne '2') { continue }
        $old = Get-HotkeyValue $name
        if ($old -eq $ours) { continue }
        # A reinstall keeps the value saved by the first install, unless the
        # user changed the toggle since: that choice is what uninstall puts back.
        $changed = if ($saved.PSObject.Properties['Written']) { $true } else { $old -ne '3' }
        if (-not $saved.PSObject.Properties[$name] -or $changed) {
            $keep = if ($null -eq $old) { '' } else { $old }
            Set-ItemProperty $SavedHotkeysKey $name $keep -Type String
        }
        Set-ItemProperty $ToggleKey $name $ours -Type String
    }
    # Uninstall compares with what this install wrote, not the 3 that
    # installs before the switch moved to Windows wrote.
    Set-ItemProperty $SavedHotkeysKey 'Written' 'ctrl+shift' -Type String
    Update-WindowsHotkeys
}

# An install from before the switch moved to Windows saved the user's keys
# and set all three to none; nothing else leaves that record without
# 'Written'. The settings window's own record has it too, but then with
# SwitchKeyChosen.
function Test-HotkeysTurnedOff {
    if (-not (Test-Path $SavedHotkeysKey)) { return $false }
    if ((Get-ItemProperty $SavedHotkeysKey).PSObject.Properties['Written']) { return $false }
    -not (Get-ItemProperty $SettingsKey -Name 'SwitchKeyChosen' -ErrorAction SilentlyContinue)
}

# The keys that switch English and Ngo Sen now, for the closing message.
function Get-SwitchKeys {
    $name = if (Test-EnglishStyle) { 'Layout Hotkey' } else { 'Language Hotkey' }
    switch (Get-EffectiveHotkey $name) {
        '1' { 'Win+Space (or Alt+Shift)' }
        '2' { 'Win+Space (or Ctrl+Shift)' }
        default { 'Win+Space' }
    }
}

function Restore-WindowsCtrlShift {
    Restore-TakenHotkey
    if (-not (Test-Path $SavedHotkeysKey)) { return }
    $saved = Get-ItemProperty $SavedHotkeysKey
    $current = [bool]$saved.PSObject.Properties['Written']
    # Keys picked in the settings window were picked for Ngo Sen: they go
    # back to what was there before, whatever they are now.
    $chosen = Get-ItemProperty $SettingsKey -Name 'SwitchKeyChosen' -ErrorAction SilentlyContinue
    foreach ($p in $saved.PSObject.Properties) {
        if ($p.Name -like 'PS*' -or $p.Name -eq 'Written') { continue }
        # A value the user changed since the install stays as they set it.
        # Installs before the switch moved to Windows set every toggle to 3.
        $ours = if ($current) { Get-OurHotkey $p.Name } else { '3' }
        if (-not $chosen -and (Get-HotkeyValue $p.Name) -ne $ours) { continue }
        if ($p.Value -eq '') { Remove-ItemProperty $ToggleKey $p.Name -ErrorAction SilentlyContinue }
        else { Set-ItemProperty $ToggleKey $p.Name $p.Value -Type String }
    }
    Remove-Item $SavedHotkeysKey -Recurse -Force
    Remove-ItemProperty $SettingsKey 'SwitchKeyChosen' -ErrorAction SilentlyContinue
    Update-WindowsHotkeys
}

# Builds that switched English themselves kept the mode in this file; it
# is removed now that Windows switches.
$DataDir = Join-Path $env:LOCALAPPDATA 'NgoSen'
$OldDataDir = Join-Path $env:LOCALAPPDATA 'wingosen'
$ModeFile = Join-Path $DataDir 'mode'

# The first test builds wrote words into tsf.log; the input method now
# writes ime.log, so the old file only ever holds what those builds wrote.
function Remove-LegacyLogs {
    $paths = @(Join-Path $OldDataDir 'tsf.log')
    $packages = Join-Path $env:LOCALAPPDATA 'Packages'
    if (Test-Path $packages) {
        foreach ($dir in Get-ChildItem $packages -Directory -ErrorAction SilentlyContinue) {
            $paths += Join-Path $dir.FullName 'LocalCache\Local\wingosen\tsf.log'
            $paths += Join-Path $dir.FullName 'LocalState\wingosen\tsf.log'
        }
    }
    foreach ($p in $paths) {
        if ((Test-Path -LiteralPath $p) -and (Test-NoLinks $p)) {
            try { Remove-Item -LiteralPath $p -Force -ErrorAction Stop }
            catch { Write-Host "Could not delete the old log $p; delete it by hand." -ForegroundColor Yellow }
        }
    }
    # Move-OldData leaves the old folder to this log; empty, it goes.
    if (Test-NoLinks $OldDataDir) { try { [IO.Directory]::Delete($OldDataDir) } catch {} }
}

# The rules the settings window gives the Macros key (Store.PrivateRules):
# only the user, SYSTEM and Administrators, nothing inherited. Macros may
# hold addresses or account numbers; app containers may not read them.
function Get-PrivateRules {
    $own = New-Object Security.AccessControl.RegistrySecurity
    $own.SetAccessRuleProtection($true, $false)
    foreach ($sid in [Security.Principal.WindowsIdentity]::GetCurrent().User,
        (New-Object Security.Principal.SecurityIdentifier 'S-1-5-18'),
        (New-Object Security.Principal.SecurityIdentifier 'S-1-5-32-544')) {
        $own.AddAccessRule((New-Object Security.AccessControl.RegistryAccessRule($sid, 'FullControl', 'ContainerInherit', 'None', 'Allow')))
    }
    $own
}

# Copies into $to the values and subkeys of $from that it does not have yet,
# so a copy cut short is finished by the next install. Values named in
# $skip stay behind. The Macros key is made fresh with the settings
# window's private rules before anything is copied into it: one that
# inherited the parent's would let app containers read it once the
# installer grants them the parent, and a handle opened before its rules
# changed would still read what is copied in.
function Copy-RegistryTree([Microsoft.Win32.RegistryKey]$from, [Microsoft.Win32.RegistryKey]$to, [switch]$Root, [string[]]$skip = @()) {
    $have = $to.GetValueNames()
    foreach ($name in $from.GetValueNames()) {
        if (($have -contains $name) -or ($skip -contains $name)) { continue }
        $to.SetValue($name, $from.GetValue($name, $null, 'DoNotExpandEnvironmentNames'), $from.GetValueKind($name))
    }
    foreach ($name in $from.GetSubKeyNames()) {
        $src = $from.OpenSubKey($name)
        try {
            $dst = $to.OpenSubKey($name, 'ReadWriteSubTree')
            if ($Root -and $name -eq 'Macros') {
                # What the new key already holds comes along into the fresh one.
                $kept = @()
                if ($null -ne $dst) {
                    foreach ($v in $dst.GetValueNames()) {
                        $kept += , @($v, $dst.GetValue($v, $null, 'DoNotExpandEnvironmentNames'), $dst.GetValueKind($v))
                    }
                    $dst.Close()
                    $to.DeleteSubKeyTree($name)
                }
                $dst = $to.CreateSubKey($name, 'ReadWriteSubTree', (Get-PrivateRules))
                foreach ($v in $kept) { $dst.SetValue($v[0], $v[1], $v[2]) }
            } elseif ($null -eq $dst) {
                $dst = $to.CreateSubKey($name, 'ReadWriteSubTree')
            }
            try { Copy-RegistryTree $src $dst } finally { $dst.Close() }
        } finally { $src.Close() }
    }
}

# Settings of a test build from before the rename, merged into the new key
# (a value already there wins), then the old key goes. Run once the new DLL
# is registered: until then the old one may still be the one apps load, and
# it reads the old key. Before Grant-AppPackagesRead, so the copied Macros
# key is never readable to app containers. The grant mark stays behind: it
# tells uninstall what the installer granted on the old key, and
# Grant-AppPackagesRead records its own on the new one.
function Move-OldSettings {
    if (-not (Test-Path $OldSettingsKey)) { return }
    $hkcu = [Microsoft.Win32.Registry]::CurrentUser
    $from = $hkcu.OpenSubKey(($OldSettingsKey -replace '^HKCU:\\', ''))
    try {
        $to = $hkcu.CreateSubKey(($SettingsKey -replace '^HKCU:\\', ''), 'ReadWriteSubTree')
        try { Copy-RegistryTree $from $to -Root -skip $GrantMark } finally { $to.Close() }
    } finally { $from.Close() }
    Remove-Item $OldSettingsKey -Recurse -Force
}

# Whether $path, and every folder between %LOCALAPPDATA% and it, is a plain
# file or folder. The installer runs elevated in folders the user can
# change: through a link it could move or delete files anywhere.
function Test-NoLinks([string]$path) {
    $base = [IO.Path]::GetFullPath($env:LOCALAPPDATA).TrimEnd('\')
    $full = [IO.Path]::GetFullPath($path)
    if (-not $full.StartsWith("$base\", [StringComparison]::OrdinalIgnoreCase)) { return $false }
    $at = $base
    foreach ($part in $full.Substring($base.Length + 1).Split('\')) {
        $at = Join-Path $at $part
        $item = Get-Item -LiteralPath $at -Force -ErrorAction SilentlyContinue
        # Nothing further exists to go through.
        if ($null -eq $item) { return $true }
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { return $false }
    }
    $true
}

# The files a build before the rename kept in its data folder. Only these
# move; the first builds' tsf.log, which held typed words, never does
# (Remove-LegacyLogs deletes it).
$DataFiles = @('mode', 'ime.log')

# The data files of a build from before the rename. A file already under
# the new name wins. A file that cannot be moved is copied, under its name
# only once whole; one that cannot be read either stays, with its folder,
# for the next install.
function Move-OldData {
    if (-not (Test-Path -LiteralPath $OldDataDir)) { return }
    if (-not (Test-NoLinks $OldDataDir) -or -not (Test-NoLinks $DataDir)) { return }
    New-Item -ItemType Directory -Force $DataDir | Out-Null
    foreach ($name in $DataFiles) {
        $from = Join-Path $OldDataDir $name
        if (-not (Test-Path -LiteralPath $from) -or -not (Test-NoLinks $from)) { continue }
        $to = Join-Path $DataDir $name
        if (-not (Test-Path -LiteralPath $to)) {
            try { Move-Item -LiteralPath $from $to -ErrorAction Stop; continue }
            catch {
                $part = "$to.part"
                try {
                    Copy-Item -LiteralPath $from $part -Force -ErrorAction Stop
                    Move-Item -LiteralPath $part $to -ErrorAction Stop
                } catch {
                    Remove-Item -LiteralPath $part -Force -ErrorAction SilentlyContinue
                    continue
                }
            }
        }
        Remove-Item -LiteralPath $from -Force -ErrorAction SilentlyContinue
    }
    # Only once empty: whatever is left there is the only copy.
    try { [IO.Directory]::Delete($OldDataDir) } catch {}
    # Packaged apps kept their logs in private copies of the old folder.
    $packages = Join-Path $env:LOCALAPPDATA 'Packages'
    if (Test-Path -LiteralPath $packages) {
        foreach ($dir in Get-ChildItem -LiteralPath $packages -Directory -ErrorAction SilentlyContinue) {
            foreach ($sub in 'LocalCache\Local\wingosen', 'LocalState\wingosen') {
                $old = Join-Path $dir.FullName $sub
                if (-not (Test-Path -LiteralPath $old) -or -not (Test-NoLinks $old)) { continue }
                foreach ($name in 'ime.log', 'tsf.log') {
                    $log = Join-Path $old $name
                    if ((Test-Path -LiteralPath $log) -and (Test-NoLinks $log)) {
                        Remove-Item -LiteralPath $log -Force -ErrorAction SilentlyContinue
                    }
                }
                try { [IO.Directory]::Delete($old) } catch {}
            }
        }
    }
}

# The program folders of a build from before the rename, once nothing
# registered points into them. Files still loaded go at the next restart;
# returns how many.
function Remove-OldInstall {
    $later = 0
    foreach ($dir in $OldDest, $OldDest32) {
        if (-not (Test-Path $dir)) { continue }
        $left = 0
        foreach ($f in Get-ChildItem $dir -File -ErrorAction SilentlyContinue) {
            if (-not (Remove-FileOrLater $f.FullName)) { $left++ }
        }
        if ($left -eq 0) { Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue }
        else { [void][NgoSen.Native]::MoveFileEx($dir, [NullString]::Value, 4) }
        $later += $left
    }
    $later
}

# Set while Windows' own Vietnamese layout is loaded, in a volatile key:
# Windows drops it at sign-out, which unloads the layout too. A second install
# before then still asks for the sign-in, unless it got the layout out.
$SignInKey = 'Software\NgoSen\SignInPending'
function Update-SignInPending {
    $listed = @(Get-WinUserLanguageList | ForEach-Object { $_.InputMethodTips }) -icontains '042A:0000042A'
    if (-not $listed -and (Test-StockLayoutLoaded)) {
        $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($SignInKey, $true, [Microsoft.Win32.RegistryOptions]::Volatile)
        $key.Close()
    } else {
        [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKey($SignInKey, $false)
    }
}
function Test-SignInPending {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($SignInKey)
    if ($key) { $key.Close(); return $true }
    $false
}

# The chat abbreviations the user keeps as typed are counted in this file,
# shared by every app and the settings window. Made empty here for the same
# reason as the mode file: a packaged app's own new file would be private.
$ShorthandFile = Join-Path $DataDir 'kept-chat-shorthand'

function New-ShorthandFile {
    if (Test-Path -LiteralPath $ShorthandFile) { return }
    if (-not (Test-NoLinks $ShorthandFile)) { return }
    New-Item -ItemType Directory -Force $DataDir | Out-Null
    # CreateNew: a file that appeared since the check keeps its counts.
    try { [IO.File]::Open($ShorthandFile, 'CreateNew', 'Write', 'None').Dispose() } catch [IO.IOException] { }
}

# Removes one of the user's data files. The uninstaller runs elevated: a
# link in the path could point it at a file elsewhere.
function Remove-DataFile([string]$path) {
    if (Test-NoLinks $path) { Remove-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue }
}

# The logs: ime.log, the copy set aside past 5 MB (ime.old.log) and the
# typing logs saved from the menu, by the names the tray gives them
# (typing-YYYYMMDD-HHMMSS.log, maybe with -N); other files stay. Store
# apps that made their own ime.log keep it in their package folders, as the
# settings window finds them (Machine.PrivateLogs). None holds typed text.
function Remove-Logs {
    if (Test-Path -LiteralPath $DataDir) {
        foreach ($name in 'ime.log', 'ime.old.log') { Remove-DataFile (Join-Path $DataDir $name) }
        Get-ChildItem -LiteralPath $DataDir -Filter 'typing-*.log' -Force -File -ErrorAction SilentlyContinue |
            Where-Object { $_.Name -match '^typing-[0-9]{8}-[0-9]{6}(-[0-9]+)?\.log$' } |
            ForEach-Object { Remove-DataFile $_.FullName }
    }
    $packages = Join-Path $env:LOCALAPPDATA 'Packages'
    if (-not (Test-Path -LiteralPath $packages)) { return }
    foreach ($dir in Get-ChildItem -LiteralPath $packages -Directory -ErrorAction SilentlyContinue) {
        foreach ($sub in 'LocalCache\Local\NgoSen', 'LocalState\NgoSen') {
            $own = Join-Path $dir.FullName $sub
            if (-not (Test-Path -LiteralPath $own) -or -not (Test-NoLinks $own)) { continue }
            foreach ($name in 'ime.log', 'ime.old.log') { Remove-DataFile (Join-Path $own $name) }
            # Only once empty: anything else there is not ours to delete.
            try { [IO.Directory]::Delete($own) } catch {}
        }
    }
}

# What Doan dau learned and the chat abbreviations kept as typed, with the
# files the core keeps beside them (.kept, .corrections, .put-back, .recent,
# .lock, set-aside .broken copies) and its temporary ".<name>.tmp" files.
# Run as the user, never elevated: forget-learned.ps1, after uninstall.ps1.
# A DLL still there is loaded by running apps: its own forget goes first,
# taking the files' lock and marking the forget, so those apps drop what
# they learned instead of writing it back. The marks (.forgets beside each
# file) hold no text and stay.
# With no DLL left, nothing runs that could write. Returns what went wrong,
# or nothing.
$ForgetSource = @'
[DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
public static extern IntPtr LoadLibraryExW(string path, IntPtr file, uint flags);
[DllImport("kernel32.dll", CharSet = CharSet.Ansi, ExactSpelling = true)]
public static extern IntPtr GetProcAddress(IntPtr module, string name);
[UnmanagedFunctionPointer(CallingConvention.StdCall)]
public delegate int ForgetFn();
public static int Run(string dll) {
    IntPtr module = LoadLibraryExW(dll, IntPtr.Zero, 8);
    if (module == IntPtr.Zero) return 3;
    IntPtr proc = GetProcAddress(module, "NgoSenForgetLearned");
    if (proc == IntPtr.Zero) return 3;
    return ((ForgetFn)Marshal.GetDelegateForFunctionPointer(proc, typeof(ForgetFn)))();
}
'@

# The input method's DLL for one bitness: the registered one, or, once
# unregistered, one still in its folder because running apps hold it.
function Find-ForgetDll([switch]$X86) {
    $dll = Get-RegisteredDll -X86:$X86
    if (-not $dll) {
        $dir = if ($X86) { $Dest32 } else { $Dest }
        $dll = Get-ChildItem -LiteralPath $dir -Filter 'ngosen-tsf*.dll' -ErrorAction SilentlyContinue |
            Sort-Object LastWriteTime | Select-Object -Last 1 -ExpandProperty FullName
    }
    if ($dll -and (Test-Path -LiteralPath $dll)) { $dll }
}

function Remove-LearnedFiles {
    if (-not (Test-Path -LiteralPath $DataDir)) { return }
    $problem = $null
    # One forget marks the files for apps of both bitnesses.
    $dll = Find-ForgetDll -X86:(-not [Environment]::Is64BitProcess)
    if (-not $dll -and [Environment]::Is64BitProcess -and (Find-ForgetDll -X86)) {
        # Only 32-bit apps still run it: its DLL loads in a 32-bit PowerShell.
        $ps = "$env:SystemRoot\SysWOW64\WindowsPowerShell\v1.0\powershell.exe"
        $script = Join-Path $PSScriptRoot 'forget-learned.ps1'
        $p = Start-Process $ps -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$script`"" -Wait -PassThru -NoNewWindow
        if ($p.ExitCode -ne 0) { return "the 32-bit forget did not finish" }
        return
    }
    if ($dll) {
        Add-Type -Namespace NgoSen -Name Forget -MemberDefinition $ForgetSource
        # 0 done, 1 failed (see the input method's log), 2 panic, 3 not callable.
        $code = [NgoSen.Forget]::Run($dll)
        if ($code -ne 0) { $problem = "the input method's forget returned $code" }
    }
    foreach ($pattern in 'learned-diacritics*', '.learned-diacritics*', 'kept-chat-shorthand*', '.kept-chat-shorthand*') {
        Get-ChildItem -LiteralPath $DataDir -Filter $pattern -Force -File -ErrorAction SilentlyContinue |
            Where-Object { $_.Name -notin 'learned-diacritics.forgets', 'kept-chat-shorthand.forgets' } |
            ForEach-Object {
                Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue
                if (Test-Path -LiteralPath $_.FullName) { $problem = "$($_.Name) could not be removed" }
            }
    }
    $problem
}

# The settings window lives next to the 64-bit DLL; the tray menu starts it
# from there (32-bit apps look in the 64-bit folder too).
$SettingsExe = 'NgoSen.Settings.exe'
# The small background program: Ngo Sen's icon by the clock, the Windows 10
# fix-up when Win+Space stops on Vietnamese without Ngo Sen, and the warning
# when another Vietnamese typing program starts. Started at sign-in.
$TrayExe = 'ngosen-tray.exe'
$RunKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$RunValue = 'NgoSen'
# Windows' record of the Run entries the user switched, from Task Manager or
# the settings window: an odd first byte means off.
$ApprovedKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run'
$SettingsFiles = @($SettingsExe, $TrayExe)

# Whether an error means that an antivirus took or blocks a file that was just written.
function Test-TakenError($record) {
    $e = $record.Exception.GetBaseException()
    # ERROR_VIRUS_INFECTED, ERROR_VIRUS_DELETED
    ($e -is [IO.FileNotFoundException]) -or (($e.HResult -band 0xFFFF) -in 225, 226)
}

# Stops the install: without the tray, switching, notices and repairs are missing.
function Stop-ForTakenFile([string]$name) {
    # setup.exe looks for this line, and says what to do.
    Write-Host "$BlockedLine$name"
    throw "$name was removed or blocked, probably by an antivirus. Restore and allow it there, then install again."
}

# A file of our own that an administrator may not read is blocked too. One that
# is only in use, by a scan for example, is not.
function Test-FileTaken([string]$path) {
    try { [IO.File]::OpenRead($path).Dispose(); $false }
    catch { (Test-TakenError $_) -or ($_.Exception.GetBaseException() -is [UnauthorizedAccessException]) }
}

function Assert-FileNotTaken([string]$path, [string]$name) {
    if (Test-FileTaken $path) { Stop-ForTakenFile $name }
}
$BlockedLine = 'Blocked file: '
# The user's own Start menu entry. Looked up when used: an account with no
# Start menu (SYSTEM) still runs the machine part.
function Get-ShortcutPath {
    $programs = [Environment]::GetFolderPath('Programs')
    if ($programs) { Join-Path $programs "$AppName.lnk" }
}
# Apps in an app container (Start search) read the settings only when the key
# lets ALL APPLICATION PACKAGES read it (measured 2026-12-09).
$AppPackagesSid = 'S-1-15-2-1'

function Stop-SettingsWindow {
    # A window started from the folder of a build before the rename counts too.
    # The tray program shares the folder and is replaced with it. 1.9.0 and 1.9.1
    # had a program of its own for the update check.
    $update = 'ngosen-update.exe'
    $exes = @((Join-Path $Dest $SettingsExe), (Join-Path $OldDest $SettingsExe), (Join-Path $Dest $TrayExe), (Join-Path $Dest $update))
    $names = @($SettingsExe, $TrayExe, $update) | ForEach-Object { [IO.Path]::GetFileNameWithoutExtension($_) }
    $running = @(Get-Process $names -ErrorAction SilentlyContinue |
        Where-Object { $exes -contains $_.Path })
    if ($running.Count -eq 0) { return }
    # Asked first, so it takes its icon off the taskbar; killed if it stays.
    $tray = Join-Path $Dest $TrayExe
    if (@($running | Where-Object { $_.Path -eq $tray }).Count -gt 0) {
        # An antivirus that blocks the old file keeps it from starting.
        try {
            & $tray --quit
            $running | Where-Object { $_.Path -eq $tray } | Wait-Process -Timeout 3 -ErrorAction SilentlyContinue
        } catch { Write-Host "$TrayExe could not be asked to quit: $_" }
    }
    $running | Where-Object { -not $_.HasExited } | Stop-Process -Force -ErrorAction SilentlyContinue
    # Stop-Process returns before Windows lets go of the files.
    $running | Wait-Process -Timeout 10 -ErrorAction SilentlyContinue
    if (@($running | Where-Object { -not $_.HasExited }).Count -gt 0) {
        throw "the settings window ($SettingsExe) is still running; close it and try again"
    }
}

# Run before anything is changed: a failure here leaves the installed
# version working.
function Test-SettingsWindowReady([string]$from) {
    if (-not (Test-Path $from)) { throw "$from not found" }
    foreach ($name in $SettingsFiles) {
        Assert-FileNotTaken (Join-Path $from $name) $name
    }
    # A file queued for deletion at restart would take the new copy with it.
    $pending = Get-PendingRestartPaths
    foreach ($name in $SettingsFiles) {
        if ($pending -contains (Join-Path $Dest $name)) {
            throw "$name is waiting for a restart to be deleted; restart Windows, then install again"
        }
    }
    Stop-SettingsWindow
}

# Doan dau's table and lists. Running apps map the table, opened with delete
# sharing: the old file can be deleted while they still read it, and a new one
# copied in its place. Copying over it in place would fail.
# The table goes last: an app checks it still maps the installed table after
# reading the lists, so lists and table always come from one release.
$DiacriticsFiles = @('diacritics.names', 'diacritics.timsen')
# Shipped by earlier releases and no longer: removed on install and uninstall.
# All but the first two belonged to the settings window when it was a .NET program.
$DroppedFiles = @('diacritics.sayings', 'ngosen-update.exe', "$SettingsExe.config", 'Wpf.Ui.dll', 'Wpf.Ui.Abstractions.dll',
    'System.Buffers.dll', 'System.Memory.dll', 'System.Numerics.Vectors.dll',
    'System.Runtime.CompilerServices.Unsafe.dll',
    'WPF-UI-LICENSE.md', 'WPF-UI-ThirdPartyNotices.txt', 'NET-PACKAGES-LICENSE.txt')

# Every new file is staged first, then the swaps run back to back; an app that
# opens the files in between fails and tries again at its next activation.
# A file an uninstall queued for deletion at the next restart: a new copy on
# that path would be deleted with it. The DLL maps the table by its name, and
# the settings window's files keep theirs, so they cannot take another one.
# Read as the user, before asking for administrator rights.
function Get-PendingFixedFile {
    $pending = Get-PendingRestartPaths
    foreach ($name in $DiacriticsFiles + $SettingsFiles) {
        if ($pending -contains (Join-Path $Dest $name)) { return $name }
    }
}

function Install-DiacriticsFiles([string]$from) {
    $pending = Get-PendingRestartPaths
    $changed = @()
    try {
        foreach ($name in $DiacriticsFiles) {
            $src = Join-Path $from $name
            if (-not (Test-Path $src)) { throw "$name not found in $from" }
            $target = Join-Path $Dest $name
            # A path queued for deletion at restart would take the new copy with it.
            if ($pending -contains $target) {
                throw "$name is waiting for a restart to be deleted; restart Windows, then install again"
            }
            if ((Test-Path $target) -and ((Get-FileHash $target).Hash -eq (Get-FileHash $src).Hash)) { continue }
            Copy-Item $src "$target.new" -Force
            $changed += $name
        }
    } catch {
        foreach ($name in $DiacriticsFiles) { Remove-Item (Join-Path $Dest "$name.new") -Force -ErrorAction SilentlyContinue }
        throw
    }
    # The old files are moved aside, not deleted, until every new one is in
    # place: a swap that fails puts them all back.
    $swapped = @()
    try {
        foreach ($name in $changed) {
            $target = Join-Path $Dest $name
            Remove-Item "$target.old" -Force -ErrorAction SilentlyContinue
            if (Test-Path $target) { Move-Item $target "$target.old" -ErrorAction Stop }
            $swapped += $name
            Move-Item "$target.new" $target -ErrorAction Stop
        }
    } catch {
        foreach ($name in $swapped) {
            $target = Join-Path $Dest $name
            if (Test-Path "$target.old") {
                Remove-Item $target -Force -ErrorAction SilentlyContinue
                Move-Item "$target.old" $target -Force -ErrorAction SilentlyContinue
            }
            Remove-Item "$target.new" -Force -ErrorAction SilentlyContinue
        }
        throw
    }
    foreach ($name in $swapped) { [void](Remove-FileOrLater (Join-Path $Dest "$name.old")) }
}

# The number left for a restart.
function Remove-DiacriticsFiles {
    $left = 0
    foreach ($name in $DiacriticsFiles) {
        Remove-Item (Join-Path $Dest "$name.new") -Force -ErrorAction SilentlyContinue
        if (-not (Remove-FileOrLater (Join-Path $Dest "$name.old"))) { $left++ }
        $path = Join-Path $Dest $name
        if ((Test-Path $path) -and -not (Remove-FileOrLater $path)) { $left++ }
    }
    foreach ($name in $DroppedFiles) {
        foreach ($file in $name, "$name.new", "$name.old", "$name.bak") {
            $path = Join-Path $Dest $file
            if ((Test-Path -LiteralPath $path) -and -not (Remove-FileOrLater $path)) { $left++ }
        }
    }
    $left
}

function Install-SettingsWindow([string]$from) {
    # Every file is copied beside its target first: a copy that fails leaves
    # the installed window whole.
    try {
        foreach ($name in $SettingsFiles) {
            # Left by a run that was cut short, it would pass for this release's.
            Remove-Item (Join-Path $Dest "$name.new") -Force -ErrorAction SilentlyContinue
            try { Copy-Item (Join-Path $from $name) (Join-Path $Dest "$name.new") -Force -ErrorAction Stop }
            catch {
                if (Test-TakenError $_) { Stop-ForTakenFile $name }
                Assert-FileNotTaken (Join-Path $from $name) $name
                throw
            }
        }
        foreach ($name in $SettingsFiles) { Assert-FileNotTaken (Join-Path $Dest "$name.new") $name }
    } catch {
        foreach ($name in $SettingsFiles) { Remove-Item (Join-Path $Dest "$name.new") -Force -ErrorAction SilentlyContinue }
        throw
    }
    # Names touched so far, the failing one included: Replace can move the
    # old file to .bak and still fail.
    $touched = @()
    $placed = @()
    $keepBackups = $false
    try {
        foreach ($name in $SettingsFiles) {
            $target = Join-Path $Dest $name
            $touched += $name
            if (Test-Path $target) {
                try { [IO.File]::Replace("$target.new", $target, "$target.bak") }
                catch {
                    $err = $_
                    # Defender lets an old file it reports be deleted, but not
                    # replaced, renamed or read. Nothing is lost: the file was
                    # of no use any more. Any other failure stays one, as does
                    # a new file that is blocked.
                    if ((Test-Path "$target.bak") -or -not (Test-Path "$target.new")) { throw $err }
                    [IO.File]::OpenRead("$target.new").Dispose()
                    if (Test-Path $target) {
                        $code = 0
                        try { [IO.File]::OpenRead($target).Dispose() }
                        catch { $code = $_.Exception.GetBaseException().HResult -band 0xFFFF }
                        # ERROR_VIRUS_INFECTED, ERROR_VIRUS_DELETED
                        if ($code -ne 225 -and $code -ne 226) { throw $err }
                        Remove-Item $target -Force -ErrorAction SilentlyContinue
                        if (Test-Path $target) { throw $err }
                    }
                    [IO.File]::Move("$target.new", $target)
                }
            }
            else { [IO.File]::Move("$target.new", $target) }
            $placed += $name
        }
        # An antivirus may take a file a moment after it is in place. Later than
        # this, the old input method is gone and nothing is put back.
        Start-Sleep -Seconds 1
        foreach ($name in $SettingsFiles) { Assert-FileNotTaken (Join-Path $Dest $name) $name }
    } catch {
        $err = $_
        $last = $touched[-1]
        # A failed Replace may hide the antivirus behind an error of its own.
        $taken = (Test-TakenError $err) -or
            ($placed -notcontains $last -and (Test-FileTaken (Join-Path $Dest "$last.new")))
        # Put back what was replaced, so the installed window still opens.
        foreach ($name in $touched) {
            $target = Join-Path $Dest $name
            try {
                if (Test-Path "$target.bak") {
                    # Renamed over it (MOVEFILE_REPLACE_EXISTING): the old file
                    # may not be readable, which a copy needs.
                    if (-not [NgoSen.Native]::MoveFileEx("$target.bak", $target, 1)) {
                        # A blocked file may be deleted, but not written over.
                        if (Test-FileTaken $target) { Remove-Item $target -Force -ErrorAction SilentlyContinue }
                        Copy-Item "$target.bak" $target -Force -ErrorAction Stop
                    }
                }
                # A new file that was moved in goes. A missing .new proves nothing:
                # an antivirus may have taken it, with the old file still in place.
                elseif ($placed -contains $name -and (Test-Path $target)) { Remove-Item $target -Force -ErrorAction Stop }
            } catch { $keepBackups = $true }
        }
        if ($taken) { Stop-ForTakenFile $last }
        throw $err
    } finally {
        foreach ($name in $SettingsFiles) {
            Remove-Item (Join-Path $Dest "$name.new") -Force -ErrorAction SilentlyContinue
            # A backup that could not be put back is the only old copy.
            if (-not $keepBackups) { Remove-Item (Join-Path $Dest "$name.bak") -Force -ErrorAction SilentlyContinue }
        }
    }
}

# The Start menu entry of the settings window, in the user's own menu.
function New-SettingsShortcut {
    $path = Get-ShortcutPath
    if (-not $path) {
        Write-Host 'No Start menu folder for this account: the settings window has no shortcut.' -ForegroundColor Yellow
        return
    }
    try {
        $shell = New-Object -ComObject WScript.Shell
        $link = $shell.CreateShortcut($path)
        $link.TargetPath = Join-Path $Dest $SettingsExe
        $link.WorkingDirectory = $Dest
        $link.Description = "$AppName - C$([char]0xE0)i $([char]0x111)$([char]0x1EB7)t"
        $link.Save()
    } catch {
        Write-Host "The settings window has no Start menu shortcut: $_" -ForegroundColor Yellow
    }
}

# Windows runs the Run key's entries some seconds after the desktop is up. Until then no app has the
# keyboard, and the taskbar shows an X where V / E goes. This task starts the same program at once.
# The Run entry stays, and stays the switch: started at a sign-in, the program leaves when Windows
# would skip that entry. For any user (the Users group), with the user's own rights.
$SignInTask = 'NgoSen'
# A task of that name with another program is someone else's.
function Test-SignInTaskOurs {
    $task = Get-ScheduledTask -TaskName $SignInTask -TaskPath '\' -ErrorAction SilentlyContinue
    -not $task -or @($task.Actions | Where-Object { $_.Execute -and (Split-Path $_.Execute -Leaf) -ieq $TrayExe }).Count -gt 0
}
function Register-SignInTask {
    try {
        if (-not (Test-SignInTaskOurs)) { throw "another task is named '$SignInTask'" }
        $action = New-ScheduledTaskAction -Execute (Join-Path $Dest $TrayExe) -Argument '--sign-in'
        $trigger = New-ScheduledTaskTrigger -AtLogOn
        $principal = New-ScheduledTaskPrincipal -GroupId 'S-1-5-32-545' -RunLevel Limited
        # Priority 4 is an app's; a task's own 7 is below that. One run for each user signed in: the
        # program itself keeps to one copy a session.
        $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances Parallel -Priority 4
        Register-ScheduledTask -TaskName $SignInTask -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null
    } catch {
        # The Run entry still starts it, later.
        Write-Host "No early start at sign-in: $_" -ForegroundColor Yellow
    }
}
function Unregister-SignInTask {
    if (-not (Get-ScheduledTask -TaskName $SignInTask -TaskPath '\' -ErrorAction SilentlyContinue) -or -not (Test-SignInTaskOurs)) { return }
    try {
        Unregister-ScheduledTask -TaskName $SignInTask -Confirm:$false -ErrorAction Stop
    } catch {
        Write-Host "The task '$SignInTask' in Task Scheduler is left; remove it by hand: $_" -ForegroundColor Yellow
    }
}

function Test-TrayStartsAtSignIn {
    $record = (Get-ItemProperty $ApprovedKey -ErrorAction SilentlyContinue).$RunValue
    -not ($record -and ($record[0] % 2 -eq 1))
}

# Started at sign-in from the Run key, and now for the signed-in user: from
# Explorer, so it runs with the user's rights, not this script's elevated ones.
# Not now for a user who switched the start at sign-in off: the entry is kept
# up to date, and Windows goes on skipping it.
function Start-Tray {
    $exe = Join-Path $Dest $TrayExe
    # Explorer would open the Documents folder instead.
    if (-not (Test-Path $exe)) {
        # An antivirus that stopped it left Windows' switch key off.
        Restore-TakenHotkey
        Stop-ForTakenFile $TrayExe
    }
    # A new profile may not have the Run key yet.
    if (-not (Test-Path $RunKey)) { New-Item -Path $RunKey -Force | Out-Null }
    # The argument lets the tray go back to Vietnamese when the last session ended in it.
    Set-ItemProperty $RunKey $RunValue "`"$exe`" --sign-in" -Type String
    # explorer.exe lingers a few seconds after handing the start over; started
    # from the setup's folder it would keep that folder from being removed.
    if (-not ((Test-SignedInUser) -and (Test-TrayStartsAtSignIn))) { return }
    Start-Process "$env:SystemRoot\explorer.exe" -ArgumentList "`"$exe`"" -WorkingDirectory $Dest
    # setup.exe looks for this line: that window says the rest, so setup does not.
    if ((Get-ItemProperty $SettingsKey -ErrorAction SilentlyContinue).AskSwitching -eq 1) { Write-Host $AskLine }
}
$AskLine = 'Choose how to switch between English and Vietnamese in the window that opens.'

# The user's own entries: the tray's start at sign-in, the shortcut and what
# the update check remembers. Settings, UpdateCheck among them, stay.
function Remove-UserEntries {
    Remove-ItemProperty $RunKey $RunValue -ErrorAction SilentlyContinue
    foreach ($name in 'UpdateLastCheck', 'UpdateLatest', 'UpdateAnnounced', 'KeyboardRemovalTold', 'KeyboardLastListed', 'TrayLeftOn', 'OwnModeEnglish', 'AskSwitching') {
        Remove-ItemProperty 'HKCU:\Software\NgoSen' $name -ErrorAction SilentlyContinue
    }
    $shortcut = Get-ShortcutPath
    if ($shortcut) { Remove-Item $shortcut -Force -ErrorAction SilentlyContinue }
}

function Remove-SettingsWindow {
    Stop-SettingsWindow
    # The number left for a restart: the folder cannot go before them.
    $left = 0
    foreach ($name in $SettingsFiles) {
        $path = Join-Path $Dest $name
        if ((Test-Path $path) -and -not (Remove-FileOrLater $path)) { $left++ }
    }
    $left
}

function Get-AppPackagesRule([int]$rights) {
    $sid = New-Object Security.Principal.SecurityIdentifier $AppPackagesSid
    New-Object Security.AccessControl.RegistryAccessRule($sid, [Security.AccessControl.RegistryRights]$rights, 'ContainerInherit', 'None', 'Allow')
}

# Set when this installer added the grant; a grant that was there before
# stays at uninstall.
$GrantMark = 'InstallerGrantedAppPackagesRights'

# The rights ALL APPLICATION PACKAGES already has on the key, explicitly.
function Get-AppPackagesRights {
    $sid = New-Object Security.Principal.SecurityIdentifier $AppPackagesSid
    $rights = 0
    foreach ($r in (Get-Acl $SettingsKey).GetAccessRules($true, $false, [Security.Principal.SecurityIdentifier])) {
        # Rights on the key itself, which the input method reads; InheritOnly
        # rules give it nothing.
        if ($r.IdentityReference -eq $sid -and $r.AccessControlType -eq 'Allow' -and
            -not ($r.PropagationFlags -band [Security.AccessControl.PropagationFlags]::InheritOnly)) {
            $rights = $rights -bor [int]$r.RegistryRights
        }
    }
    $rights
}

function Grant-AppPackagesRead {
    # New-Item -Force on an existing key would wipe the user's other values.
    if (-not (Test-Path $SettingsKey)) { New-Item $SettingsKey | Out-Null }
    $read = [int][Security.AccessControl.RegistryRights]::ReadKey
    $added = $read -band (-bnot (Get-AppPackagesRights))
    if ($added -eq 0) { return }
    # Rights an earlier install added and someone took away are still ours.
    $added = $added -bor [int](Get-ItemProperty $SettingsKey -ErrorAction SilentlyContinue).$GrantMark
    $acl = Get-Acl $SettingsKey
    $acl.AddAccessRule((Get-AppPackagesRule $added))
    Set-Acl $SettingsKey $acl
    # A partial grant from someone else merges into ours: uninstall takes
    # back only the rights recorded here.
    Set-ItemProperty $SettingsKey $GrantMark $added -Type DWord
}

function Revoke-AppPackagesRead {
    if (-not (Test-Path $SettingsKey)) { return }
    $added = (Get-ItemProperty $SettingsKey -ErrorAction SilentlyContinue).$GrantMark
    if (-not $added) { return }
    $acl = Get-Acl $SettingsKey
    [void]$acl.RemoveAccessRule((Get-AppPackagesRule ([int]$added)))
    Set-Acl $SettingsKey $acl
    Remove-ItemProperty $SettingsKey $GrantMark -ErrorAction SilentlyContinue
}

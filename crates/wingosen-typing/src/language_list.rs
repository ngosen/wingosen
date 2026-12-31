//! PowerShell shared by the programs that write the user's language list.

/// Put before a script that calls `Set-WinUserLanguageList`; stands in for that cmdlet. Writing the
/// list also resets the date, time and number formats to those of its first language when the user
/// never picked any, so that is turned off for the write. It also makes the first language the default
/// keyboard, so the one the user picked is set again. As in installer/common.ps1. No double quotes:
/// it goes on a command line.
pub const KEEP_FORMATS: &str = r"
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
";

#[cfg(test)]
mod tests {
    use super::KEEP_FORMATS;

    #[test]
    fn installer_has_the_same_function() {
        let installer = include_str!("../../../installer/common.ps1").replace("\r\n", "\n");
        assert!(installer.contains(KEEP_FORMATS.trim()));
        assert!(!KEEP_FORMATS.contains('"'));
    }
}

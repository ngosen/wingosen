; Shared by setup.nsi and uninstaller.nsi: they unpack the scripts and run
; them, and keep none of the install logic themselves.

!include LogicLib.nsh
!include FileFunc.nsh
!include x64.nsh

; Where an elevated run unpacks its scripts, one folder per run: under
; Program Files, which only administrators write. The user's temporary folder
; is never used for scripts run elevated: anything running as the user could
; change one there before it runs.
!define STAGE "$PROGRAMFILES64\NgoSen Setup"
; This program is 32-bit: System32 would give the 32-bit PowerShell, which
; installs into the wrong Program Files and registry view.
!define POWERSHELL "$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe"

; The exit codes of install.ps1 and uninstall.ps1.
!define EXIT_DONE 0
!define EXIT_FAILED 1
!define EXIT_REFUSED 2
!define EXIT_RESTART 3010

Var Machine
Var Stage

; Started with "Run as administrator", the wizard loads plugins (its own
; pages need nsDialogs) from the plugins folder under the user's temp, as any
; NSIS wizard does; only the /machine run is kept plugin-free. Refusing such
; starts would refuse every start on a computer with UAC turned off.

; Sets $Machine to 1 for "/machine", the elevated run a script asks for, and
; makes that run silent. Otherwise refuses 32-bit Windows before anything
; changes (the scripts check the rest: ARM64, the Windows version).
; The /machine run skips that check: RunningX64 loads a plugin, and the
; scripts refuse 32-bit Windows too.
!macro StartMode
  StrCpy $Machine 0
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/machine" $R1
  ${IfNot} ${Errors}
    StrCpy $Machine 1
    SetSilent silent
  ${ElseIfNot} ${RunningX64}
    IfSilent +2
      MessageBox MB_ICONSTOP "Ngó Sen cần Windows 64-bit. Chưa có gì thay đổi."
    SetErrorLevel ${EXIT_REFUSED}
    Quit
  ${EndIf}
!macroend

; Makes a new folder under ${STAGE} for this run and puts it in $Stage, or
; leaves $Stage empty when this process cannot write there (not elevated).
; Built-in instructions only.
!macro NewStage
  StrCpy $Stage ""
  CreateDirectory "${STAGE}"
  GetTempFileName $Stage "${STAGE}"
  ${If} $Stage != ""
    Delete "$Stage"
    ClearErrors
    CreateDirectory "$Stage"
    ${If} ${Errors}
      StrCpy $Stage ""
    ${EndIf}
  ${EndIf}
!macroend

; The /machine run, elevated by the script that asked for it: unpacks into a
; protected folder, runs SCRIPT's machine part and quits with its exit code.
; Built-in instructions only, so no plugin DLL is loaded from the user's
; temporary folder while elevated. Not elevated, it refuses.
!macro MachineRun SCRIPT FILES
  !insertmacro NewStage
  ${If} $Stage == ""
    SetErrorLevel ${EXIT_REFUSED}
    Quit
  ${EndIf}
  SetOutPath "$Stage"
  !insertmacro ${FILES}
  ClearErrors
  ExecWait '"${POWERSHELL}" -NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File "$Stage\${SCRIPT}" -Machine -Quiet' $0
  ${If} ${Errors}
    StrCpy $0 ${EXIT_FAILED}
  ${EndIf}
  !insertmacro CleanStage
  SetErrorLevel $0
  Quit
!macroend

; Unpacks the scripts into a new folder under ${STAGE} when elevated (the
; user ran this as administrator), else into the plugins folder. FILES is a
; macro that runs the File commands.
!macro Unpack FILES
  !insertmacro NewStage
  ${If} $Stage == ""
    InitPluginsDir
    StrCpy $Stage "$PLUGINSDIR\files"
  ${EndIf}
  SetOutPath "$Stage"
  !insertmacro ${FILES}
!macroend

; Says where the UAC prompt may be, while the script waits for its answer.
; Not in an elevated run ($Stage under ${STAGE}), which asks for nothing.
!macro TellAboutPrompt
  StrLen $R8 "${STAGE}\"
  StrCpy $R7 $Stage $R8
  ${If} $R7 != "${STAGE}\"
    ; One line in the window, cut at its width.
    DetailPrint "Hãy chọn Có khi Windows hỏi quyền (tìm cái khiên trên thanh taskbar)."
  ${EndIf}
!macroend

; Runs SCRIPT from $Stage with ARGS and leaves its exit code in $0, its
; output in the details view. Stopped after 10 minutes without a line of
; output; the script itself gives up on its elevated part after 5. No limit
; in an elevated run: stopping it would leave half-replaced files.
!macro RunScript SCRIPT ARGS
  ClearErrors
  StrLen $R8 "${STAGE}\"
  StrCpy $R7 $Stage $R8
  ${If} $R7 == "${STAGE}\"
    nsExec::ExecToLog '"${POWERSHELL}" -NoProfile -ExecutionPolicy Bypass -File "$Stage\${SCRIPT}" ${ARGS}'
  ${Else}
    nsExec::ExecToLog /TIMEOUT=600000 '"${POWERSHELL}" -NoProfile -ExecutionPolicy Bypass -File "$Stage\${SCRIPT}" ${ARGS}'
  ${EndIf}
  ${If} ${Errors}
    ; The plugin did not load: the stack holds no exit code.
    StrCpy $0 ${EXIT_FAILED}
  ${Else}
    Pop $0
    IntOp $R9 $0 + 0
    ${If} $0 == "timeout"
      DetailPrint "Bước trên đứng quá 10 phút nên đã dừng, có thể do phần mềm diệt virus. Hãy khởi động lại máy rồi chạy lại."
      StrCpy $0 ${EXIT_FAILED}
    ${ElseIf} "$R9" != "$0"
      DetailPrint "PowerShell could not run: $0"
      StrCpy $0 ${EXIT_FAILED}
    ${EndIf}
  ${EndIf}
!macroend

; Removes this run's folder under ${STAGE}, and ${STAGE} once no other run
; uses it. A folder in the plugins folder goes with it.
!macro CleanStage
  StrLen $R8 "${STAGE}\"
  StrCpy $R7 $Stage $R8
  ${If} $R7 == "${STAGE}\"
    SetOutPath "$WINDIR"
    RMDir /r "$Stage"
    RMDir "${STAGE}"
  ${EndIf}
!macroend

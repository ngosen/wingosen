; Shared by setup.nsi and uninstaller.nsi: they unpack the scripts and run
; them, and keep none of the install logic themselves.
;
; Both programs ask for administrator rights when they start (their manifest)
; and use built-in NSIS instructions only: a plugin is a DLL unpacked into the
; temporary folder and loaded from there, which an elevated program must not
; do. So no plugin call, and no welcome or finish page, which need one.
; tools/package.sh checks.

!include LogicLib.nsh

; Where the scripts are unpacked, one folder per run: under Program Files,
; which only administrators write. Anything running as the user could change
; a script in the user's temporary folder before it runs.
!define STAGE "$PROGRAMFILES64\NgoSen Setup"
; Where the log of a run that failed is kept, for the user to send. While a
; run goes on its log is in its own folder ($Log): two runs then never read
; each other's lines.
!define KEPT_LOG "${STAGE}\setup.log"
; This program is 32-bit: System32 would give the 32-bit PowerShell, which
; installs into the wrong Program Files and registry view.
!define POWERSHELL "$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe"

; The exit codes of install.ps1 and uninstall.ps1.
!define EXIT_DONE 0
!define EXIT_FAILED 1
!define EXIT_REFUSED 2
!define EXIT_RESTART 3010
; $AskLine in common.ps1.
!define ASK_LINE "Choose how to switch between English and Vietnamese in the window that opens."
; 1 when the tray program asks a first user how to switch.
Var Asks
; $BlockedLine in common.ps1, its length, and the file named after it.
!define BLOCKED_LINE "Blocked file: "
!define BLOCKED_LENGTH 14
Var Blocked

; How long the script may say nothing before the window says so, and before
; the wait is given up. The script is not stopped: it may be replacing files.
!define QUIET_TOLD 60000
!define QUIET_LIMIT 600000

Var Stage
; What this run did, line by line. The scripts write their lines to it too.
Var Log
; The script's exit code, or "ended" (it ended without one), "timeout".
Var Code
; How far the log was read, in bytes.
Var Seen
; The last line shown, for the message about a script that stands still.
Var Last
Var Idle
Var Told
Var Free

; Adds the line on the stack to the log.
Function Note
  Exch $R0
  Push $R1
  ClearErrors
  FileOpen $R1 "$Log" a
  ${IfNot} ${Errors}
    FileSeek $R1 0 END
    FileWriteUTF16LE /BOM $R1 "setup: $R0$\r$\n"
    FileClose $R1
  ${EndIf}
  Pop $R1
  Pop $R0
FunctionEnd

!macro Note TEXT
  Push "${TEXT}"
  Call Note
!macroend

; Refuses 32-bit Windows and a start without administrator rights (a standard
; user on a computer with UAC turned off) before anything changes.
!macro CheckStart
  ${IfNot} ${FileExists} "$WINDIR\SysWOW64\*.*"
    IfSilent +2
      MessageBox MB_ICONSTOP "Ngó Sen cần Windows 64-bit. Chưa có gì thay đổi."
    SetErrorLevel ${EXIT_REFUSED}
    Quit
  ${EndIf}
  !insertmacro NewStage
  ${If} $Stage == ""
    IfSilent +2
      MessageBox MB_ICONSTOP "Cần quyền quản trị để tiếp tục. Chưa có gì thay đổi.$\r$\n$\r$\nHãy bấm chuột phải vào tệp này rồi chọn Run as administrator."
    SetErrorLevel ${EXIT_REFUSED}
    Quit
  ${EndIf}
!macroend

; Makes a new folder under ${STAGE} for this run and puts it in $Stage, or
; leaves $Stage empty when this process cannot write there.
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
  StrCpy $Log "$Stage\setup.log"
!macroend

; Starts the log of this run.
!macro StartLog WHAT
  ${If} ${Silent}
    !insertmacro Note "${WHAT}, silent"
  ${Else}
    !insertmacro Note "${WHAT}"
  ${EndIf}
!macroend

; Moves the log to DEST, before this run's folder is removed. Not after a
; wait that was given up: the script still writes to it.
!macro KeepLog DEST
  ${If} $Code != "timeout"
    Delete "${DEST}"
    ClearErrors
    Rename "$Log" "${DEST}"
    ${IfNot} ${Errors}
      StrCpy $Log "${DEST}"
    ${EndIf}
  ${EndIf}
!macroend

; Shows the lines the script added to the log since the last call. Sets $Code
; at the script's last line, "exit <code>". The script opens the file for
; each line, so an open that fails here is tried again at the next call.
Function ReadLog
  ClearErrors
  FileOpen $R1 "$Log" r
  ${If} ${Errors}
    Return
  ${EndIf}
  FileSeek $R1 $Seen SET
  ${Do}
    ClearErrors
    FileReadUTF16LE $R1 $R2
    ${If} ${Errors}
      ${Break}
    ${EndIf}
    FileSeek $R1 0 CUR $Seen
    ${Do}
      StrCpy $R3 $R2 1 -1
      ${If} $R3 != "$\r"
      ${AndIf} $R3 != "$\n"
        ${Break}
      ${EndIf}
      StrCpy $R2 $R2 -1
    ${Loop}
    ; This program's own lines.
    StrCpy $R3 $R2 7
    ${If} $R3 == "setup: "
      ${Continue}
    ${EndIf}
    StrCpy $Idle 0
    ; The script's lines start with the time, "HH:mm:ss ".
    StrCpy $R2 $R2 "" 9
    StrCpy $R3 $R2 5
    ${If} $R3 == "exit "
      StrCpy $Code $R2 "" 5
      ${Continue}
    ${EndIf}
    ; Lines with "#" are facts for the log only.
    ${If} $R2 == "${ASK_LINE}"
      StrCpy $Asks 1
    ${EndIf}
    StrCpy $R3 $R2 ${BLOCKED_LENGTH}
    ${If} $R3 == "${BLOCKED_LINE}"
      StrCpy $Blocked $R2 "" ${BLOCKED_LENGTH}
      ${Continue}
    ${EndIf}
    StrCpy $R3 $R2 1
    ${If} $R3 != "#"
    ${AndIf} $R2 != ""
      DetailPrint "$R2"
      StrCpy $Last $R2
    ${EndIf}
  ${Loop}
  FileClose $R1
FunctionEnd

; Waits for the script started by RunScript and leaves its result in $Code.
Function WaitScript
  StrCpy $Code ""
  StrCpy $Idle 0
  StrCpy $Told 0
  StrCpy $Free 0
  ${Do}
    Sleep 200
    IntOp $Idle $Idle + 200
    Call ReadLog
    ${If} $Code != ""
      ; PowerShell and cmd.exe still hold files in the folder for a moment.
      StrCpy $Idle 0
      ${DoUntil} ${FileExists} "$Stage\ended"
        Sleep 100
        IntOp $Idle $Idle + 100
        ${If} $Idle >= 15000
          ${Break}
        ${EndIf}
      ${Loop}
      ; cmd.exe may still have "ended" open, and the folder could not be removed.
      Sleep 300
      ${Break}
    ${EndIf}
    ${If} ${FileExists} "$Stage\ended"
      ; Once more: the last lines may have come after the read above.
      Call ReadLog
      ${If} $Code == ""
        StrCpy $Code "ended"
      ${EndIf}
      ${Break}
    ${EndIf}
    ; cmd.exe holds console.txt open for writing while PowerShell runs. Free for
    ; two seconds, or not there for ten, with no "ended" file: the window was closed.
    ${IfNot} ${FileExists} "$Stage\console.txt"
      IntOp $Free $Free + 1
    ${Else}
      ClearErrors
      FileOpen $R1 "$Stage\console.txt" a
      ${If} ${Errors}
        StrCpy $Free 0
      ${Else}
        FileClose $R1
        IntOp $Free $Free + 5
      ${EndIf}
    ${EndIf}
    ${If} $Free >= 50
      !insertmacro Note "the PowerShell window was closed"
      StrCpy $Code "ended"
      ${Break}
    ${EndIf}
    ${If} $Idle >= ${QUIET_TOLD}
    ${AndIf} $Told == 0
      StrCpy $Told 1
      !insertmacro Note "nothing new for 1 minute, after: $Last"
      DetailPrint "Bước này lâu hơn thường lệ, có thể do phần mềm diệt virus. Xin chờ thêm…"
    ${EndIf}
    ${If} $Idle >= ${QUIET_LIMIT}
      StrCpy $Code "timeout"
      ${Break}
    ${EndIf}
  ${Loop}
FunctionEnd

; Adds what PowerShell itself printed (a script that could not be read, a
; policy that refused it) to the log, and to the window when $R0 is 1.
Function ShowConsole
  ClearErrors
  FileOpen $R1 "$Stage\console.txt" r
  ${If} ${Errors}
    Return
  ${EndIf}
  StrCpy $R4 0
  ${Do}
    ClearErrors
    FileRead $R1 $R2
    ${If} ${Errors}
    ${OrIf} $R4 >= 40
      ${Break}
    ${EndIf}
    ${Do}
      StrCpy $R3 $R2 1 -1
      ${If} $R3 != "$\r"
      ${AndIf} $R3 != "$\n"
        ${Break}
      ${EndIf}
      StrCpy $R2 $R2 -1
    ${Loop}
    ${If} $R2 != ""
      IntOp $R4 $R4 + 1
      !insertmacro Note "powershell: $R2"
      ${If} $R0 == 1
        DetailPrint "$R2"
      ${EndIf}
    ${EndIf}
  ${Loop}
  FileClose $R1
FunctionEnd

; Runs SCRIPT from $Stage and leaves its exit code in $0, its lines in the
; details view and the log. Started through cmd.exe, which keeps what
; PowerShell itself prints and leaves a file when PowerShell has ended: a
; script that ends without its last line is then not waited for. Its
; window is shown, as antivirus programs distrust a hidden PowerShell, and says
; what it is; WaitScript notices when it is closed. Hidden with /S, which
; promises no window. The profiler variables
; would make PowerShell load a DLL named in the user's environment.
!macro RunScript SCRIPT OPTIONS
  Delete "$Stage\ended"
  Delete "$Stage\console.txt"
  !insertmacro Note "starting ${SCRIPT}"
  StrCpy $Seen 0
  ClearErrors
  FileOpen $R1 "$Log" r
  ${IfNot} ${Errors}
    FileSeek $R1 0 END $Seen
    FileClose $R1
  ${EndIf}
  StrCpy $Last "starting Windows PowerShell"
  ClearErrors
  SetDetailsPrint none
  StrCpy $R4 '/d /c "title Ngó Sen&"$SYSDIR\mode.com" con cols=68 lines=4&echo Ngó Sen đang chạy. Cửa sổ này tự đóng khi xong, xin đừng tắt.&set COR_ENABLE_PROFILING=&set COR_PROFILER=&set COR_PROFILER_PATH=&"${POWERSHELL}" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$Stage\${SCRIPT}" -Quiet${OPTIONS} -Log "$Log" > "$Stage\console.txt" 2>&1 & echo.> "$Stage\ended""'
  ClearErrors
  ${If} ${Silent}
    ExecShell "open" "$SYSDIR\cmd.exe" $R4 SW_HIDE
  ${Else}
    ExecShell "open" "$SYSDIR\cmd.exe" $R4 SW_SHOWNORMAL
  ${EndIf}
  SetDetailsPrint both
  ${If} ${Errors}
    StrCpy $Code "ended"
    !insertmacro Note "cmd.exe could not be started"
    DetailPrint "Windows could not start cmd.exe."
  ${Else}
    Call WaitScript
  ${EndIf}
  !insertmacro Note "${SCRIPT}: $Code"
  IntOp $0 $Code + 0
  ${If} $Code == "timeout"
    DetailPrint "Đã chờ 10 phút mà bước này không xong: $Last"
    DetailPrint "Có thể phần mềm diệt virus đang giữ. Hãy khởi động lại máy rồi chạy lại."
    StrCpy $0 ${EXIT_FAILED}
  ${ElseIf} "$0" != "$Code"
    DetailPrint "Windows PowerShell dừng giữa chừng, sau bước: $Last"
    StrCpy $R0 1
    Call ShowConsole
    StrCpy $0 ${EXIT_FAILED}
  ${Else}
    StrCpy $R0 0
    Call ShowConsole
  ${EndIf}
!macroend

; Removes this run's folder under ${STAGE}, and ${STAGE} once nothing is
; left in it. Not after a wait that was given up: the script may still run.
!macro CleanStage
  ${If} $Stage != ""
  ${AndIf} $Code != "timeout"
    SetDetailsPrint none
    SetOutPath "$WINDIR"
    RMDir /r "$Stage"
    RMDir "${STAGE}"
    SetDetailsPrint both
  ${EndIf}
!macroend

; Offers the log after a failure. Explorer shows it: the user sends the file.
!macro OfferLog TEXT
  ${IfNot} ${Silent}
    MessageBox MB_YESNO|MB_ICONEXCLAMATION "${TEXT}$\r$\n$\r$\nNhật ký của lần chạy này nằm ở:$\r$\n$Log$\r$\n$\r$\nMở thư mục chứa nhật ký, để gửi kèm khi báo lỗi?" IDNO +2
      Exec '"$WINDIR\explorer.exe" /select,"$Log"'
  ${EndIf}
!macroend

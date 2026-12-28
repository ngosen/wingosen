; NgoSen-Setup-<version>.exe: unpacks a package (tools/package.sh) and runs
; install.ps1, which holds the install logic. Built by tools/build/setup.sh
; with -DVERSION=x.y.z -DPACKAGE=<package folder> -DOUTFILE=<exe> -DICON=<ico>.
; Exit codes are install.ps1's: 0 done, 3010 sign-in needed, 2 refused, 1 failed.
; Asks for administrator rights when it starts; see run.nsh.

Unicode true
SetCompressor /SOLID lzma
; Asked for when it starts, not halfway from a hidden PowerShell: on some
; computers that later request never showed and setup stood still.
RequestExecutionLevel admin
AllowSkipFiles off
ManifestDPIAware true

!include MUI2.nsh
!include run.nsh

Name "Ngó Sen"
Caption "Cài đặt Ngó Sen"
OutFile "${OUTFILE}"
BrandingText "Ngó Sen ${VERSION}"
ShowInstDetails hide
AutoCloseWindow true

VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "Ngó Sen"
VIAddVersionKey CompanyName "Ngó Sen"
VIAddVersionKey FileDescription "Cài đặt Ngó Sen – bộ gõ tiếng Việt"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey LegalCopyright "GNU GPL v3"

; The one page that needs no plugin. What a welcome and a finish page would
; say is asked and told in message boxes.
!define MUI_ICON "${ICON}"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Vietnamese"

!define SWITCH_KEYS "Bấm Win+Space để đổi giữa tiếng Anh và tiếng Việt. Muốn dùng Ctrl+Shift hay Alt+Shift thì chọn trong cài đặt Ngó Sen, trang Gõ chữ."

Var Ran
; 1 when another build was there before: open apps keep using it until they close.
Var Updating

!define DLL_KEY "SOFTWARE\Classes\CLSID\{FEF335C1-45C7-4881-BD3F-EFF4DE739B68}\InprocServer32"

; Whether the DLL registered now is of another build than the one unpacked.
; The same package run again, as for a second user, changes nothing in open
; apps; its DLL may then be registered as <name>-2.dll (Get-FreeDllPath).
Function CheckUpdating
  Push $R0
  Push $R1
  Push $R2
  Push $R3
  SetRegView 64
  ReadRegStr $R0 HKLM "${DLL_KEY}" ""
  SetRegView 32
  ${If} $R0 == ""
    ReadRegStr $R0 HKLM "${DLL_KEY}" ""
  ${EndIf}
  ${If} $R0 != ""
    StrCpy $Updating 1
    FindFirst $R1 $R2 "$Stage\ngosen-tsf-*.dll"
    FindClose $R1
    StrCpy $R2 "$PROGRAMFILES64\NgoSen\$R2" -4
    StrLen $R3 $R2
    StrCpy $R3 $R0 $R3
    ${If} $R3 == $R2
      StrCpy $Updating 0
    ${EndIf}
  ${EndIf}
  ClearErrors
  Pop $R3
  Pop $R2
  Pop $R1
  Pop $R0
FunctionEnd

Function .onInstFailed
  ${If} $Ran != 1
    !insertmacro KeepLog "${KEPT_LOG}"
  ${EndIf}
  !insertmacro CleanStage
  ${If} $Ran != 1
    SetErrorLevel ${EXIT_FAILED}
  ${EndIf}
FunctionEnd

Function .onInit
  !insertmacro CheckStart
  ${IfNot} ${Silent}
  ${AndIf} ${Cmd} `MessageBox MB_OKCANCEL|MB_ICONQUESTION|MB_SETFOREGROUND "Cài Ngó Sen ${VERSION}, bộ gõ tiếng Việt, vào máy này?" IDCANCEL`
    !insertmacro CleanStage
    SetErrorLevel ${EXIT_REFUSED}
    Quit
  ${EndIf}
FunctionEnd

Section
  !insertmacro StartLog "Ngó Sen ${VERSION} setup"
  DetailPrint "Đang cài Ngó Sen…"
  !insertmacro Note "unpacking to $Stage"
  SetDetailsPrint none
  SetOutPath "$Stage"
  File /r /x ngosen-tray.exe /x ngosen-update.exe "${PACKAGE}\*.*"
  ; An antivirus often refuses these two. Skipped here without NSIS's own retry
  ; box: install.ps1 finds them missing and stops with the reason.
  SetOutPath "$Stage\settings"
  SetOverwrite try
  File "${PACKAGE}\settings\ngosen-tray.exe"
  File "${PACKAGE}\settings\ngosen-update.exe"
  SetOverwrite on
  SetOutPath "$Stage"
  ClearErrors
  SetDetailsPrint both
  Call CheckUpdating
  StrCpy $R5 ""
  ${If} ${Silent}
    StrCpy $R5 " -Silent"
  ${EndIf}
  !insertmacro RunScript install.ps1 $R5
  StrCpy $1 $0
  StrCpy $Ran 1
  SetErrorLevel $1
  ${If} $1 = ${EXIT_DONE}
  ${OrIf} $1 = ${EXIT_RESTART}
    ; The log stays next to the program, for a later report.
    !insertmacro KeepLog "$PROGRAMFILES64\NgoSen\setup.log"
    Delete "${KEPT_LOG}"
    !insertmacro CleanStage
    DetailPrint "Đã cài xong Ngó Sen."
    ${If} ${Silent}
      Return
    ${EndIf}
    ; That window says what these messages would, and this one makes way for it.
    ${If} $Asks == 1
      SetAutoClose true
      Return
    ${EndIf}
    !insertmacro MUI_HEADER_TEXT "Đã cài xong" "Ngó Sen đã có trên máy này."
    ${If} $1 = ${EXIT_DONE}
    ${AndIf} $Updating == 1
      ${If} ${Cmd} `MessageBox MB_YESNO|MB_ICONINFORMATION|MB_DEFBUTTON2 "Đã cập nhật Ngó Sen lên ${VERSION}.$\r$\n$\r$\nỨng dụng đang mở vẫn dùng bản cũ, kể cả trình duyệt chạy ngầm. Hãy khởi động lại máy để mọi ứng dụng dùng bản mới.$\r$\n$\r$\nKhởi động lại ngay bây giờ?" IDYES`
        Reboot
      ${EndIf}
    ${ElseIf} $1 = ${EXIT_DONE}
      MessageBox MB_ICONINFORMATION "Đã cài xong Ngó Sen.$\r$\n$\r$\n${SWITCH_KEYS}$\r$\n$\r$\nỨng dụng đang mở có thể cần mở lại mới gõ được tiếng Việt."
    ${ElseIf} ${Cmd} `MessageBox MB_YESNO|MB_ICONINFORMATION|MB_DEFBUTTON2 "Đã cài xong Ngó Sen.$\r$\n$\r$\nWindows vừa thêm tiếng Việt vào danh sách ngôn ngữ. Hãy khởi động lại máy (hoặc đăng xuất rồi đăng nhập) một lần.$\r$\n$\r$\nSau đó: ${SWITCH_KEYS}$\r$\n$\r$\nKhởi động lại ngay bây giờ?" IDYES`
      Reboot
    ${EndIf}
  ${Else}
    !insertmacro KeepLog "${KEPT_LOG}"
    !insertmacro CleanStage
    SetDetailsView show
    ${If} $1 = ${EXIT_REFUSED}
      DetailPrint "Chưa cài, chưa có gì thay đổi. Dòng trên cho biết lý do: máy chưa hỗ trợ, hoặc cần khởi động lại máy rồi cài lại."
    ${ElseIf} $Blocked != ""
      DetailPrint "Cài không xong: tệp $Blocked đã bị xoá hoặc bị chặn, có thể do phần mềm diệt virus."
      !insertmacro OfferLog "Chưa cài xong Ngó Sen ${VERSION}.$\r$\n$\r$\nTệp $Blocked đã bị xoá hoặc bị chặn, có thể do phần mềm diệt virus. Hãy cho phép tệp này trong phần mềm diệt virus rồi chạy lại bộ cài."
    ${Else}
      DetailPrint "Cài không xong (mã $1). Xem lỗi ở trên, khởi động lại máy rồi thử lại."
      !insertmacro OfferLog "Cài Ngó Sen không xong. Các dòng trong cửa sổ cài đặt cho biết đã dừng ở đâu."
    ${EndIf}
    ${IfNot} ${Silent}
      Abort
    ${EndIf}
  ${EndIf}
SectionEnd

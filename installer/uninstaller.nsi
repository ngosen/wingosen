; NgoSen-Uninstall.exe: the program Settings > Apps runs. It carries only the
; uninstall scripts and runs uninstall.ps1, which holds the logic. Installed
; into Program Files by install.ps1, where only administrators write, so
; running it elevated is safe: it asks for administrator rights when it
; starts (see run.nsh). Built by tools/package.sh with -DVERSION,
; -DPACKAGE (the folder with uninstall.ps1 and common.ps1), -DOUTFILE, -DICON.
; What was learned stays: "Quên hết" in the settings window forgets it.

Unicode true
SetCompressor /SOLID lzma
RequestExecutionLevel admin
AllowSkipFiles off
ManifestDPIAware true

!include MUI2.nsh
!include run.nsh

Name "Ngó Sen"
Caption "Gỡ Ngó Sen"
OutFile "${OUTFILE}"
BrandingText "Ngó Sen ${VERSION}"
ShowInstDetails hide
AutoCloseWindow true

VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "Ngó Sen"
VIAddVersionKey CompanyName "Ngó Sen"
VIAddVersionKey FileDescription "Gỡ Ngó Sen"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey LegalCopyright "GNU GPL v3"

!define MUI_ICON "${ICON}"
!define MUI_PAGE_HEADER_TEXT "Đang gỡ"
!define MUI_PAGE_HEADER_SUBTEXT "Vui lòng đợi trong khi Ngó Sen được gỡ khỏi máy này."
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Vietnamese"

Var Ran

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
  ${AndIf} ${Cmd} `MessageBox MB_YESNO|MB_ICONQUESTION|MB_SETFOREGROUND "Gỡ Ngó Sen khỏi máy này?$\r$\n$\r$\nChữ Ngó Sen đã học vẫn được giữ." IDNO`
    !insertmacro CleanStage
    SetErrorLevel ${EXIT_REFUSED}
    Quit
  ${EndIf}
FunctionEnd

Section
  !insertmacro StartLog "Ngó Sen ${VERSION} uninstall"
  DetailPrint "Đang gỡ Ngó Sen…"
  SetDetailsPrint none
  SetOutPath "$Stage"
  File "${PACKAGE}\uninstall.ps1"
  File "${PACKAGE}\common.ps1"
  SetDetailsPrint both
  !insertmacro RunScript uninstall.ps1 ""
  StrCpy $1 $0
  StrCpy $Ran 1
  SetErrorLevel $1
  ${If} $1 = ${EXIT_DONE}
  ${OrIf} $1 = ${EXIT_RESTART}
    ; Nothing of Ngó Sen stays, its logs neither.
    Delete "${KEPT_LOG}"
    !insertmacro CleanStage
    DetailPrint "Đã gỡ Ngó Sen."
    ${If} ${Silent}
      Return
    ${EndIf}
    !insertmacro MUI_HEADER_TEXT "Đã gỡ" "Ngó Sen không còn trên máy này."
    ${If} $1 = ${EXIT_DONE}
      MessageBox MB_ICONINFORMATION "Ngó Sen đã được gỡ khỏi máy này."
    ${Else}
      MessageBox MB_ICONINFORMATION "Ngó Sen đã được gỡ. Vài tệp còn được ứng dụng đang mở dùng; Windows sẽ xoá chúng khi khởi động lại."
    ${EndIf}
  ${Else}
    !insertmacro KeepLog "${KEPT_LOG}"
    !insertmacro CleanStage
    SetDetailsView show
    DetailPrint "Gỡ không xong (mã $1). Xem các dòng trên để biết lỗi."
    ${If} $1 != ${EXIT_REFUSED}
      !insertmacro OfferLog "Gỡ Ngó Sen không xong. Các dòng trong cửa sổ cho biết đã dừng ở đâu."
    ${EndIf}
    ${IfNot} ${Silent}
      Abort
    ${EndIf}
  ${EndIf}
SectionEnd

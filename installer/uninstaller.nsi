; NgoSen-Uninstall.exe: the program Settings > Apps runs. It carries only the
; uninstall scripts and runs uninstall.ps1, which holds the logic. Installed
; into Program Files by install.ps1, where only administrators write, so
; running it elevated is safe. Built by tools/package.sh with -DVERSION,
; -DPACKAGE (the folder with uninstall.ps1 and common.ps1), -DOUTFILE, -DICON.
; What was learned stays: "Quên hết" in the settings window forgets it.

Unicode true
SetCompressor /SOLID lzma
RequestExecutionLevel user
; A file that cannot be written fails the run: silent runs would skip it.
AllowSkipFiles off
ManifestDPIAware true

!include MUI2.nsh
!include run.nsh

Name "Ngó Sen"
Caption "Gỡ Ngó Sen"
OutFile "${OUTFILE}"
BrandingText "Ngó Sen ${VERSION}"
ShowInstDetails hide

VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "Ngó Sen"
VIAddVersionKey CompanyName "Ngó Sen"
VIAddVersionKey FileDescription "Gỡ Ngó Sen"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey LegalCopyright "GNU GPL v3"

Var Done

!define MUI_ICON "${ICON}"
; The app icon on white, 164x314 as MUI expects; drawn from settings/ngosen.ico.
!define MUI_WELCOMEFINISHPAGE_BITMAP sidebar.bmp
!define MUI_INSTFILESPAGE_FINISHHEADER_TEXT "Đã gỡ"
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipFinishOnFailure
!define MUI_FINISHPAGE_TITLE "Đã gỡ Ngó Sen"
!define MUI_FINISHPAGE_TEXT "$Done"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_LANGUAGE "Vietnamese"

!macro ScriptFiles
  File "${PACKAGE}\uninstall.ps1"
  File "${PACKAGE}\common.ps1"
!macroend

Function SkipFinishOnFailure
  ${If} $Done == ""
    Abort
  ${EndIf}
FunctionEnd

Var Ran

; Extraction failed (disk full, a file not writable): no script ran.
Function .onInstFailed
  !insertmacro CleanStage
  ${If} $Ran != 1
    SetErrorLevel ${EXIT_FAILED}
  ${EndIf}
FunctionEnd

Function .onInit
  !insertmacro StartMode
  ${If} $Machine == 0
    IfSilent +3
      MessageBox MB_YESNO|MB_ICONQUESTION "Gỡ Ngó Sen khỏi máy này?$\r$\n$\r$\nChữ Ngó Sen đã học vẫn được giữ." IDYES +2
      Quit
  ${EndIf}
FunctionEnd

Section
  ${If} $Machine == 1
    !insertmacro MachineRun uninstall.ps1 ScriptFiles
  ${EndIf}

  DetailPrint "Đang gỡ Ngó Sen…"
  !insertmacro Unpack ScriptFiles
  !insertmacro TellAboutPrompt
  !insertmacro RunScript uninstall.ps1 '-Quiet -Elevator "$EXEPATH" -Window $HWNDPARENT'
  StrCpy $1 $0
  StrCpy $Ran 1
  !insertmacro CleanStage
  SetErrorLevel $1
  ${If} $1 = ${EXIT_DONE}
    StrCpy $Done "Ngó Sen đã được gỡ khỏi máy này."
  ${ElseIf} $1 = ${EXIT_RESTART}
    StrCpy $Done "Ngó Sen đã được gỡ. Vài tệp còn được ứng dụng đang mở dùng; Windows sẽ xoá chúng khi khởi động lại."
  ${Else}
    SetDetailsView show
    DetailPrint "Gỡ không xong (mã $1). Xem các dòng trên để biết lỗi."
    IfSilent +2
      Abort
  ${EndIf}
SectionEnd

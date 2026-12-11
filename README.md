# wingosen

I only **vibecode** this project.

A Vietnamese input method for Windows, built as a Text Services Framework (TSF)
text service. Windows lists it as "Ngó Sen": wingosen is only the repository name.
Words are corrected in place, without an underlined composition, wherever the app
allows it. Where a composition is needed it asks for no underline, though some apps
draw their own.

Status: test builds, for 64-bit Windows. Both an x64 and an x86 DLL are installed: 32-bit
apps such as WPS Office load the x86 one.

## Typing

- Input methods: Telex, VNI, Telex + VNI, Telex + VNI + VIQR, VIQR and Microsoft layout.
  Tones go in the modern place by default (`hoà`, `thuý`); the old style is a setting.
- Ctrl+Shift tapped on their own switches between Vietnamese and English, as does a click
  on the taskbar icon (V / E). The installer turns off Windows' own Ctrl+Shift layout
  hotkey and the uninstaller puts it back. The mode is remembered across sign-ins.
- Lock key: a tap of Ctrl alone (or Shift, or off) keeps the word being typed as shown,
  so the next keys do not combine with it. Where words are rewritten in place (Notepad,
  WPF apps), taps in a row swap a word typed with letters only between its keys and its
  marks (`tiếng`, `tieengs`, `tiếng`); a word shown as its keys (`tunx`) gets its marks
  at the first tap. Any other key ends the swapping.
- Space and punctuation that types no mark end a word, and an English word the keys
  turned Vietnamese comes back (`issue`, not `isue`). In terminals Enter brings it back
  too (`less`, not `les`), with no macro or abbreviation. Where Backspace can take it back
  (not in terminals or Zalo, for example), Space also drops extra keys (`dduowjcd` gives
  `được `) and splits a kept word (`coongty` gives `công ty `); Backspace right after
  that Space brings back the word as it was shown before the Space (`đượcd`, `côngty`).
- Macros (Gõ tắt): an abbreviation followed by Space or punctuation becomes its text,
  by default in the case the abbreviation was typed in. Enter expands it too where the
  word is rewritten in place or in a composition (Notepad, browsers, Electron apps), not in
  terminals, Notepad++ or other apps rewritten through their window.
  Macros do not reach Start search and other app-container apps, which may not read the
  table.
- Chat abbreviations: common ones such as `ko` → `không` and `dc` → `được` expand,
  on by default, only where Backspace can take them back (not in terminals or Zalo, for
  example). They expand at Space, Enter or sentence punctuation; inside `ae@x` or `ko_x`
  they stay as typed, and Shift+Space does not expand them. Backspace right after the
  Space that expanded one brings the abbreviation back; after Enter or punctuation it
  only deletes that key. Taken back twice in a row, it stays as typed
  from then on (listed in `%LOCALAPPDATA%\NgoSen\kept-chat-shorthand`, and expanded
  again from the settings window). A macro with the same abbreviation wins.
- Code editors built from VS Code (VS Code, Cursor, Windsurf, Antigravity and others with
  its files): their integrated terminal is treated as a console. A field there counts as
  the terminal until it shows a key it was given (a digit, punctuation, a Backspace that
  deletes, or text after the caret), so commands never get chat abbreviations, guesses,
  dropped keys or macros at Enter; the editor's own fields may miss these for their first
  words. Đoán dấu learns in the editor's own fields, never in the terminal, and
  not at all there while a screen reader runs.

## Apps

The input method picks how to rewrite a word for each app:

- Apps that expose their text to TSF (Notepad): edited in place, then read back.
- Word and PowerPoint: a composition from the first letter, so a word undoes in one step.
- Chromium windows (browsers, Electron apps, WebView2): a composition.
- IMM32 apps that report their text: rewritten through the app's window, with editor
  commands in Notepad++ and other Scintilla editors, Backspace and characters elsewhere.
- IMM32 apps that do not (Java apps, LibreOffice, WPS Office): a composition.
- Consoles (Windows Terminal, conhost, Alacritty): words rewritten with DEL characters.
- Zalo: Backspace and characters sent to its window.

## Settings window

"Ngó Sen" in the Start menu, or "Cài đặt…" in the taskbar icon's menu. Changes save at
once and reach running apps. Pages:

- Gõ chữ: input method, tone placement, a field to try them.
- Gõ tắt: macros on/off, capitalization, chat abbreviations on/off and the list of kept
  ones, and the macro table with search, import and export.
- Phím: the lock key; shows the Ctrl+Shift switch.
- Giao diện: colour icons or plain V / E letters in the taskbar.
- Kiểm tra máy: checks what the installer set up, the Log switch, and a copyable report.
- Giới thiệu: version, website, where to report a problem, credits.

The settings live in `HKCU\Software\NgoSen` (`settings/keys.tsv` lists the ones the window
edits); the macro table is in its `Macros` subkey.

`Log` (DWORD): `0` off (default), `1` writes events to `%LOCALAPPDATA%\NgoSen\ime.log`,
`2` adds one line per key decision. The log holds events and counts, never typed text or
macro lines.

`Mode` (string, not in the window): `auto` (default), `inplace` or `composition` picks
how TSF edits a word. Terminals and the apps rewritten through their window keep their
own route.

## Layout

- `crates/wingosen-typing`: platform-independent word tracking, macros and settings rules;
  tested on Linux.
- `crates/wingosen-tsf`: the TSF DLL (Windows only).
- `settings/`: the settings window (WPF, .NET Framework 4.8).
- `installer/`: install/uninstall scripts for test builds.
- `tools/build/`: containers that cross-compile the DLL with llvm-mingw and build the
  settings window with the .NET SDK.
- `tools/vmtest/`, `crates/vmtest-probe`: measurement kit for a Windows VM.

## Build

Needs Docker for the DLLs and the settings window.

```sh
cargo test -p wingosen-typing   # on Linux
tools/build/build.sh x64        # DLL only: x64, x86 or all, into dist/
tools/package.sh                # both DLLs, settings window and scripts in dist/ngosen-<version>-<stamp>/
```

## Install a test build

Copy the `dist/ngosen-…` folder to Windows and run `install.cmd`. It asks for
administrator rights, installs to `C:\Program Files\NgoSen` (the x86 DLL to
`C:\Program Files (x86)\NgoSen`), registers the DLLs as `ngosen-tsf-*.dll` (x64) and
`ngosen-tsf32-*.dll` (x86) and adds
Ngó Sen to the Vietnamese input methods of the current user. Each build has a new DLL
name, since a DLL loaded in a running app cannot be overwritten. Switch with Win+Space.
`uninstall.cmd` removes it.

On a machine without Vietnamese in the language list, restart Windows (or sign out and in)
once after installing: until then Windows keeps the Vietnamese keyboard layout under
Ngó Sen and the number row types Vietnamese letters.

## License

GPL-3.0-only. The typing core comes from `ngosen-bamboo` in
[ngosen/ngosen](https://github.com/ngosen/ngosen) (LGPL-2.1-or-later), which builds on
[bamboo-core](https://github.com/bamboo-vi/bamboo-core) (MIT).

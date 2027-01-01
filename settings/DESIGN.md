---
name: Ngó Sen settings (Windows)
description: A settings window drawn on plain Windows calls, with an enamel pane and the same few Ngó Sen marks as the Linux window.
colors: see crates/ngosen-settings/src/theme.rs
typography:
  family: "Segoe UI"
  title: "28px"
  group: "16px semibold"
  label, body: "15px"
  help: "13px"
  example: "16px"
  try: "17px"
---

# Design: Ngó Sen settings window on Windows

The window is `crates/ngosen-settings`: one Windows window that draws its own pages (GDI, `ui/draw.rs`), so
that it opens at once and takes a few MB of memory. What each page holds is plain data in `pages.rs`, tested on
Linux; `ui/` places, draws and answers for it.

## Rules

1. **Drawn, but it behaves like Windows.** The text fields and the file dialogs are Windows' own, so Ngó Sen types in
   them as in any app. Everything drawn answers UI Automation (`ui/access.rs`), so screen readers read a switch
   as a switch. The window follows the system's light, dark and high-contrast themes while it is open, title bar
   included; high contrast uses the system's colours only.
2. **Enamel is the pane and the accent**, whatever accent Windows uses. The page is paper: rows between hairlines, no
   cards in cards and no shadows. The one primary button of a page is filled.
3. **Three brand marks.**
   - The app icon (`ngosen.ico`, from the Linux icon).
   - The name "Ngó Sen" at the top of the navigation pane.
   - Typed text: the keys-to-result examples at 16px, never larger than the setting they explain, and Gõ thử at 17px.

   The Linux window's fourth mark, the typing-mode row, is left out: on Windows the input method
   picks the way to edit for each app, so there is no mode for the user to choose.
4. **Changes save at once.** No OK or Apply. A change writes `HKCU\Software\NgoSen`, then bumps
   a global TSF compartment so every running copy of the input method reads its settings again.
   A message over the bottom of the page says "Đã lưu “<setting>”." with Hoàn tác; it leaves after 5 seconds unless
   the pointer or focus is on it. Ctrl+Z undoes the last change while the window is open, since Tab cannot reach the
   message in time. After a restore the message stays, with a button to close it.
5. **One table of settings.** `keys.tsv` lists each setting the window edits, with its type,
   default and values. The window embeds it; a Linux test checks the input method reads the same
   names and defaults.
6. **Vietnamese text lives in `words.rs`** and the page files, never in `ui/draw.rs`.

## Layout

- Space comes in steps of 4, 8, 12, 16, 24 and 32px: 12 above and below a setting, 16 in a tinted card, 24 above a
  heading. Text beside a control is at most 560px wide. Headings are 16px over a hairline.
- A button is filled (`btn`), a field is not, so the two are told apart before their words are read. One that cannot be
  used has only an outline. A key to press is drawn as a key. The page in use has a bar at its left in the pane.
- Window 1040×800 (min 640×480, or the work area if smaller), title bar 40px, navigation pane
  236px: the wordmark, then each page with its icon. It keeps its width in a small window.
- Pages, as on Linux since 1.20: Gõ chữ (what everyone needs, on one screen), Gõ nhanh (fewer keys), Nâng cao
  (what few people change), Theo từng app, then Chuyển mã, Sao lưu, Kiểm tra máy, Giới thiệu. A long list opens as a page of its own
  with a back button beside its title, while the pane keeps its parent lit: Chữ đã học from Gõ chữ, Chữ của tôi
  from Nâng cao, Gõ tắt của bạn from Gõ nhanh. Opening one puts the focus on the back button; going back puts it on the button that led there.
- Every setting of `keys.tsv` is on one page, checked by a test, but two that Linux left out of its window too:
  "Gõ nguyên chữ bắt đầu bằng /" (RawWordAfterSlash) and "Viết hoa theo chữ tắt" (CapitalizeMacros, still in the tray
  menu). A value set before stays in use and in backups. "Cách bỏ dấu" (ModernStyle) stays, unlike on Linux: people
  used to `hòa` look for it.
- Page: title, then one row per setting (label, one line of help or an example, the control on
  the right). Gõ thử is last on Gõ chữ, so that it is tried with the settings above it.
- Gõ chữ: first "Gõ tiếng Việt", set apart from the settings below it: not a saved setting but the
  keyboard in use, so it has no Undo. It always shows what the tray icon shows; the tray program does
  the switching, for the whole session, and tells the window of changes made elsewhere. While that
  program is not running the switch is disabled and its line says how to start it.
  Then Kiểu gõ (Telex, VNI, Telex + VNI; one no longer offered stays in the lists while it is chosen), "Phím chuyển Anh/Việt" (Windows' own key: Ctrl+Shift, Alt+Shift or none; not a saved setting, it changes Windows' keys aside. Or a chord of the user's own, Alt+Z ready-made or one pressed in a box that opens under the row: the box says what the chord costs before it is used, refuses chords every app needs, names well-known clashes and asks Windows whether another program holds it. The chord is SwitchHotkey, held by the tray program, which writes the one Windows gave it to SwitchHotkeyHeld; Windows' own key is then none), "Cách chuyển Anh/Việt" (the box offers Theo Windows and Chỉ Ngó Sen. Like Kiểu gõ, it keeps an old choice, Kiểu UniKey, in the list only while it is in use. The style follows Windows' keyboard list), "Khởi động cùng Windows" (whether the tray program starts at sign-in; kept by Windows, read again when the page opens because Task Manager can switch it), "Sửa lỗi trượt phím" (FixTypos,
  off by default) and "Học từ chữ bạn gõ" (LearnDiacritics, on by default) with "Xem chữ đã học". Fixing has no level:
  on, it fixes at its strongest, words two or three keys off included, as on Linux; its line names where it does not
  run. Learning is disabled while neither fixing nor Đoán dấu is on, and its line says so; what was learned can still be
  seen. The switches read as the input method does: only 1 turns fixing or marks on, only 0 turns learning off.
- Chữ đã học: how many learned words the guessing table lacks, a search box and the words in Vietnamese order, each with
  "Quên" (`NgoSenLearnedWords`, `NgoSenForgetWord`, off the UI thread). On a page of its own, as the words show what was
  typed. Counts are not shown: they fade, so they are not how often a word was typed. Forgetting one word asks nothing
  and has no Undo: typed on, the word is learned again. Focus then goes to the row that took its place. An app opened
  before an upgrade keeps the old DLL, which can save a word it had just learned once more after it was forgotten.
  Then "Quên hết…", which asks first and has no Undo: it calls the installed input method's DLL
  (`NgoSenForgetLearned`), so the window never writes the learned files itself. Last a closed expander "Học thế nào,
  lưu ở đâu" with what is kept, when and where.
- Nâng cao: groups that open, "Sửa chữ" open at first; which are open is kept while
  the window is.
  - Sửa chữ: "Sửa lỗi hỏi, ngã" (FixMisspellings, on by default as on Linux), "Đoán dấu" (GuessDiacritics, off by default), "Giữ chữ như đã gõ khi trả về" (Một, Hai, Ba
    lần; disabled while not learning), "Giữ nguyên từ không phải tiếng Việt" (AutoNonVnRestore, on as on Linux), "Ưu tiên từ tiếng Anh trùng phím" (PreferEnglish, off as on Linux;
    disabled without Telex or restoring, and its line says so), "Tự bỏ phím thừa và thêm dấu cách" (DropExtraKeys, on
    as on Linux; disabled without restoring, and its line says so), and Phím chốt chữ.
    With restoring off, a word that is not Vietnamese keeps the marks its keys made; Đoán dấu still keeps an English word
    from its sentence, as the core does not tie its guesses to this switch, so the line says so.
  - Bảng mã và cách bỏ dấu: OutputCharset (Unicode, TCVN3 (ABC), VNI Windows) and ModernStyle. The group's line names
    both, so a legacy charset left on is seen while the group is closed; the V icon carries an orange dot then, and the
    tray tip names the charset, as on Linux.
  - Below the groups, under "Khác", what would be a group of one: Chữ của tôi (EnableDictionary, off as on Linux) with
    "Xem và thêm chữ", "Hai gạch nối ra gạch dài" (DoubleHyphenToEmDash, `a--b → a—b`, kept as typed in consoles and
    address bars) and the taskbar icon.
- Chữ của tôi: a box to add one word (letters only; Enter adds, Escape clears) and the added words with Xoá. The words,
  DictionaryWords, are a REG_MULTI_SZ in the main key, added to the core's built-in list rather than a copy of it, so a
  newer built-in list still arrives with an upgrade. Unlike macros they are not secret: Start search reads them.
  One list does two things, where Linux has two (Custom Dictionary and Your words): a word in it counts as
  Vietnamese, so it keeps its marks, and "Sửa lỗi trượt phím" never changes it, nor does Đoán dấu add marks to
  one listed without any. Nothing is written into what was learned, so forgetting all leaves the
  list. A line says when the switch is off while there are words, or that only guessing uses them while "Giữ
  nguyên từ không phải tiếng Việt" is off.
- Theo từng app: settings of single apps, on a page of its own rather than under Nâng cao, laid out as on Linux. A list
  of the apps that have some, each a row with its name and what differs ("VNI · TCVN3 (ABC)", "Luôn tắt tiếng Việt").
  A row opens in place, in a frame with what it opens to, one at a time, to four boxes: Tiếng Việt (Như chung, Luôn tắt), Kiểu gõ, Bảng mã and Sửa lỗi trượt phím (Như chung, Bật, Tắt), each with
  "Như chung" first, which follows the other pages. A pick is saved at once, with Undo, as on every page. Luôn tắt
  leaves keys as typed and locks the other three, which keep their values; consoles lock Bảng mã, as they always type
  Unicode. In a console Như chung leaves typos alone, and so it does in the terminal inside a code editor, as the line
  under the box says for both. A locked box shows what the app gets. Under the boxes are the program's file and "Xoá cài đặt riêng", in red.
  "Thêm app…" lists the apps with a window open ("Notepad (notepad.exe)", as two programs may share a name), then
  "Chọn tệp…"; one that is there already opens its row. An app added stays on the page until it is left, but is saved
  only once something is picked for it. The rules are AppRules, a REG_MULTI_SZ in the main key
  (`crates/wingosen-typing/src/app_rules.rs`), matched by the program's file name; a WebView2 process counts as the
  app it belongs to. Windows shows a console window as the program in it, but Ngó Sen runs in conhost.exe, so the list
  offers "Cửa sổ dòng lệnh". The V menu keeps its marks on the settings for all apps, which it changes, and names the
  app's own beside them.
- Gõ nhanh, as on Linux: under the title, in Telex and VNI only, about how many fewer keys the settings take
  (`savings.rs`, the Linux table). First Gõ tắt (below), then "Bớt phím": "Gõ w ra ư" and "Gõ [ ] ra ơ ư", the Linux W2U and
  BracketTransform: Không, Trừ đầu chữ, Cả đầu chữ, each item with an example (defaults Trừ đầu chữ
  and Không, as on Linux). Both work with VNI too. Microsoft layout, no longer offered, types ư and ơ on [ ] itself, so the bracket box
  is disabled while it is chosen, with a line that says so.
  Two switches, off as on Linux, "Âm cuối một phím" (ShortFinals, `khoog → không`) and "Phụ âm
  đầu một phím" (ShortOnsets, `zi → đi`). Each line says which English words change too, and follows the input
  method. They do something in Telex and VNI only: otherwise they are disabled and a line says what to choose.
  "Hai dấu cách ra dấu chấm" (DoubleSpaceToPeriod, `xong␣␣ → xong. `), off as on Linux. Decided from the keys, as
  on Linux (four Spaces give ". . "); the input method replaces the first character only where it can read it just
  before the caret, so apps that report no text (LibreOffice, consoles) type the keys as usual.
  Last switch, off as on Linux: "Tự viết hoa đầu câu và đầu dòng" (AutoCapitalizeAfterPunctuation:
  the first letter after `. ! ?` and a Space, after Enter, or at the start of the text where the
  field shows its text). One switch, as Linux merged its two (ngosen/ngosen#1426); the earlier
  CapitalizeStartOfText at 1 still turns it on, and the window removes that value when the switch
  changes. Capitals are typed only where the input method writes the letter itself (in place or in a
  composition); keys sent as keys, IMM32 windows and consoles keep the letter the app types.
- An action that cannot be undone asks first in a dialog: the question as the title, one line on
  what it changes and that it cannot be undone, the action as a red primary button named with the
  same words, and Huỷ. Afterwards a note says it is done, without Undo.
- Gõ tắt của bạn, from "Soạn mẫu nhiều dòng…" on Gõ nhanh: the same table with room for texts of several lines. The list
  is on the left (abbreviation, number of lines, first line) and the open entry on the right; below each other in a narrow
  window. "Dùng khi" beside the abbreviation is saved as soon as it is picked. It opens on a new entry, or on the one asked for. Choosing a row, also with the arrow keys, opens it; choosing it
  again goes to its text. There is no Save button: the abbreviation and the text are saved when their field is left, and
  each opening of an entry has one Undo, back to how it was opened. What cannot be saved (an abbreviation in use, over
  2.000 characters, a part still empty) says why under the text and stays: another entry cannot be opened before it is put
  right or dropped with "Bỏ thay đổi", and closing the window asks first. Several lines pasted into the one-line field of
  Gõ nhanh are carried here with the abbreviation typed there. A table that cannot be read is never written over.
- Gõ tắt, on Gõ nhanh: the switch, "Dùng cả khi gõ tiếng Anh" (MacrosInEnglish, the Linux EnableMacroInOffMode; off for
  earlier users, on for new ones), a card to add or edit one macro line (Chữ tắt, Thay bằng, Thêm/Thay/Lưu, and under them
  the box "Dùng khi") with a hint that says why a key is refused, then the table with search, import and export. Abbreviations and texts show at the
  typed size. Each add, edit, delete or import saves the whole table at once, with Undo. A text of several lines shows as its first line and
  "(6 dòng)"; its pencil, two clicks on its row, or its abbreviation typed in the card (the button is then "Sửa mẫu…") opens
  it on the page below, so that one line never takes the place of several. The table scrolls by itself, so
  a long one leaves the settings below within reach. "Dùng khi" is the Linux scope: Cả hai, Gõ tiếng Việt, Gõ tiếng Anh. Only
  a macro limited to one of them says so, under its text and in the name screen readers get. The switch is for those of
  Cả hai: one for Gõ tiếng Anh always expands in English. With "Theo Windows" Ngó Sen gets no key while English is typed,
  so the switch is off limits there, its line says which choice changes that, and so does the hint of a macro for Gõ tiếng
  Anh. Then the chat abbreviations: a card with a switch ("Bung chữ
  viết tắt khi chat", off by default, two examples at the typed size), one line
  naming the abbreviations kept as typed and a "Xem danh sách" button that opens the whole list
  (kept ones first, "Bung lại" on each, "Để nguyên" on the others; the button keeps one width so the
  columns line up). The list is the table the input method is built with, embedded in the window; which
  are kept is read from `%LOCALAPPDATA%\NgoSen\kept-chat-shorthand` each time the page shows, as
  apps change it. Both buttons edit that file the way the input method does (opened alone, written
  in place; keeping appends a line), tell apps to read their settings again, and have no Undo: the
  other button puts it back. Backspace after an expansion never keeps an abbreviation.
- Chuyển mã: Từ bảng mã and Sang bảng mã over the two texts they are for, a swap button between (the core's charsets, TCVN3 (ABC) to Unicode by default),
  Chữ hoa, chữ thường (Giữ nguyên, CHỮ HOA, chữ thường, Hoa đầu câu, Hoa Mỗi Chữ) and a Bỏ dấu switch, the
  Linux ConvertFrom, ConvertTo, ConvertCase and ConvertStripDiacritics. Then Chữ gốc and
  Kết quả side by side at the typed size, converted as the text changes, then a status line beside Dán, Xoá,
  Chép kết quả (the one primary button). The window converts through the installed input method's DLL
  (`NgoSenConvertText`, which reads the saved settings), so the page and the conversion hotkey agree.
  The swap is one change: Undo puts both boxes back.
  Then "Chuyển mã ngay trong app": Phím chuyển mã (Không dùng, the default as on Linux, Ctrl+Shift+F9 as
  in UniKey, Ctrl+Alt+F9) and an informational bar saying that Word keeps each letter's style while
  elsewhere text in several styles takes the first one's. In Word the input method replaces the
  changed letters where they stand through TSF, the caret moved after each one first (Word styles
  what an input method writes from the caret), all undone by one Ctrl+Z; Word copies the edited
  text to the clipboard, so the user's clipboard is kept and put back around the edit. Elsewhere
  the key works through the clipboard: once the keys are up, the input method sends
  Ctrl+C, converts, sends Ctrl+V, and puts the user's clipboard back, each write kept out of clipboard
  history. Text the source charset cannot hold (Unicode taken for TCVN3) is left alone, and so is
  VS Code's whole-line copy without a selection. When nothing is converted a notice in the screen's
  corner says why, drawn by the input method: a taskbar balloon showed nothing on Windows 11.
- Sao lưu: two cards, each with one button. "Sao lưu…" writes a JSON file with every setting of `keys.tsv`
  but Log, the settings of single apps, the macro table, "Chữ của tôi" and the chat abbreviations kept as typed; its line warns that
  anyone with the file can read it. A setting never changed is null there, and restoring unsets it, so it goes on
  following the default. When any part cannot be read no file is made: an empty list in its place would
  clear the user's on restoring. "Khôi phục…" applies the picked file at once: what it holds replaces what
  is in use, lists included; what it lacks stays. The whole file is checked before anything is written, and a
  write refused halfway puts everything back, or the message says that it could not and offers Undo for the
  rest. The message says how much went in and how many entries were
  skipped, and stays until closed, as Undo is the only way back from replacing whole lists. Undo leaves a
  value changed again since (by the tray menu, say), puts the others back and says so.
  A box under the first card's line, "Kèm chữ đã học", not ticked each time the page opens, adds what Đoán dấu
  learned: its line says the words can show what was typed. The window gets and adds them through the input
  method's DLL (`NgoSenLearnedText`, `NgoSenTakeInLearned`), never the files itself. Asked for and not to be had
  (a window run as administrator, an older DLL), no backup is made. A file that holds them asks first whether to
  add them, as Undo leaves them: each goes in at the larger of its two counts, after the settings; as when
  learning, many new words make the least learned ones fade. Words kept as typed
  after being put back, and corrections, stay out, as on Linux.
  Everything in the file sits under `windows`, because the Linux editions take any file with a top-level `config`,
  `macros`, `dictionary` or `learned` for their own. Files of the Linux editions restore too (`linux_backup.rs`):
  settings are renamed and the macros replace the ones here, unless the file has none to use. The added words join
  the ones here, as that file holds the whole spelling dictionary and a newer one has words this version does not
  know to take out; words from "Your words" turn the switch on, as Linux uses them without one. The message says
  the file is a Linux one and what of it has no place here. The keyboard switch key is Windows' own, so it is not
  in the file, and the page says so.
- Kiểm tra máy: one card with what the installer set up, read each time the page shows (Kiểm tra
  lại reads again): a summary line, then a row per check with a filled icon (checkmark in the
  system's success colour, error circle in its critical colour; shape and words carry the state,
  not colour alone) and one line on what the user sees. A failed check says to run the installer
  again. While Windows still needs a restart or sign-in after the install added Vietnamese, a row on
  top says so, and the summary too when nothing else is wrong; the row is not there otherwise, and has
  no restart button, as other apps may hold unsaved work. Two have a button. "Thêm lại" puts Ngó Sen back on
  Windows' list and nothing else, when it was taken off (removing Vietnamese in Windows' Settings does it); if that adds
  Vietnamese, the restart row follows. "Gỡ giúp tôi" takes other Vietnamese keyboards off Windows' list, kept
  for the uninstaller to put back; never done without the click, as some users want both. Below, under "Gửi lỗi": the Log switch (on writes 2), the log folder with
  its size, and "Chép thông tin máy" (the one primary button on the page).
- Giới thiệu: icon at 64px beside the name at 22px, version with the build day, one line on what it
  is, one on who makes it; while the tray's last check found a newer release (UpdateLatest above the running version),
  a card "Đã có Ngó Sen <version>" with "Tải về" (the one primary button on the page, opening that
  release's page, built from the numbers); cards for the website, for "Báo khi có bản mới"
  (UpdateCheck, on by default; its line says what GitHub sees; disabled with a line saying so when
  HKLM\SOFTWARE\NgoSen UpdateCheck is 0) and for reporting a problem (Messenger or the issue forms on
  GitHub, with the same copy button); credits; the licence line in secondary text.

## Keyboard

- Tab: navigation item, then the page's controls from top to bottom, a closed group being one stop (Chuyển mã: Từ bảng mã,
  Đảo chiều, Sang bảng mã, Chữ hoa chữ thường, Bỏ dấu, Chữ gốc, Kết quả,
  Dán, Xoá, Chép kết quả, Phím chuyển mã; Sao lưu: Kèm chữ đã học, Sao lưu, Khôi phục; Kiểm tra máy: Kiểm
  tra lại, Gỡ giúp tôi when shown, the Log switch, Mở thư mục, Chép thông tin máy; Giới thiệu: Tải về when shown, Mở website,
  Báo khi có bản mới, Chép thông tin máy, Mở Messenger, Báo lỗi trên GitHub). Cards are not stops.
- Gõ tắt: Enter in either field adds or saves; Escape leaves editing.
- The taskbar icon choice shows the icons themselves, and "Không hiện" for none; the one-colour letters are drawn in the
  label's text colour, so every theme (high contrast included) keeps them visible.

## Not here

Macros do not reach app containers (Start search): the table sits in its own key that they may not
read, since it may hold addresses or account numbers. The page says so under the table.

The copied report and the log never hold typed text or macro lines. The report takes from the
log only each app's last focus line, matched to a fixed shape; it shows the log folder as
`%LOCALAPPDATA%\NgoSen`, without the user's name. The log is `ime.log`: the first test builds wrote words into `tsf.log`, which
the installer deletes (Store apps' own copies included). Turning the Log switch on starts an
empty log.

A double-click on the tray icon opens the window and leaves the keyboard as it was; a single click
still switches at once. On Windows 10 the input method's own V button is left out while the tray
program runs: coming and going with V/E, it moved the icon, and the window behind the arrow, from
under the second click.

While Ngó Sen is off Windows' keyboard list the icon is faded, its tip says so, and a click or
double-click opens the check page (`--check`) instead of switching. A notification says it once per removal,
kept as KeyboardRemovalTold beside the settings; it does not add Ngó Sen back by itself, as some take it off on purpose.

"Không hiện" (TrayIcon=hidden) leaves out the icon and the input method's own V button; the tray program goes on
with everything else. The icon stays when Ngó Sen switches V / E itself, as in "Chỉ Ngó Sen".
A notice then comes
from an icon of its own, taken away after 30 seconds or the click.

"Thoát Ngó Sen", last in the tray menu, switches to English and ends the tray program. Opening the
window starts it again, as does the next sign-in. Ngó Sen stays in Windows' keyboard list; chosen from
there meanwhile, it shows the input method's own V button, unless the icon is hidden.

The tray menu opens the window ("Cài đặt…") except in app-container processes such as Start
search, which may not start programs; the item is left out there. Beside Kiểu gõ and Gõ tắt it
has "Viết hoa theo chữ tắt" (CapitalizeMacros, the Linux "Capitalize Macro", no longer in the window), "Tự viết hoa", the one capital switch, as on Linux, saved through `--menu-toggle Capitals`, and
"Giữ nguyên từ không phải tiếng Việt" (AutoNonVnRestore) and "Chữ của tôi" (EnableDictionary). A submenu
"Bảng mã: <name>" after Kiểu gõ names the charset in use, as a legacy one left on garbles every other
field, and picks one of the three (`--menu-set OutputCharset`). An app opened before an upgrade keeps the old DLL, which
does not read AutoNonVnRestore: the switch reaches it once it is opened again.
"Chuyển mã clipboard sang <to>" replaces the copied text by itself in the other charset, with the choices of the
page "Chuyển mã", for apps where the key cannot change the selection. Only plain text is left. A notification says how it
went. A text that reads as Vietnamese only in TCVN3, VNI Windows or Unicode is taken to be in that charset, whatever the
page says; a short or doubtful one is read as chosen there. The result of the last conversion is not converted again, and text with letters the source charset lacks is refused.
Only in this menu, not in the input method's own: the notice comes from the tray program.
An input method from before the merge, still loaded in an app opened before an upgrade, sends the
two setting names instead; each flips its own value as it did then.

The tray program asks GitHub for the latest release at most once a day (two minutes after start at
the earliest, looked at on window changes, a failed check again after an hour), from a short-lived
copy of itself so the copy that runs all day never loads WinHTTP. A newer release is told once, as
a notification from the tray icon that opens its page; until the user installs it, the tray menu
starts with "Đã có bản <version>, tải về…". The tray keeps UpdateLastCheck, UpdateLatest and
UpdateAnnounced beside the settings (not in keys.tsv); uninstalling removes them.

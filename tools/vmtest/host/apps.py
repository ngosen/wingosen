"""The places the kit types into: how to open each one, focus its text field
and empty it. `ready()` returns only when the field's process has the keys."""
import tempfile
import time
from pathlib import Path

import vm
from vm import click, foreground, gput, key, maximize, read_all, shot, type_, u

PAGE = r'C:\t\p.html'
PAGE_HTML = (b'<!doctype html><meta charset="utf-8"><title>probe</title>'
             b'<textarea id="t" style="width:90vw;height:60vh;font:24px Arial" autofocus></textarea>')
VSCODE = r'C:\Program Files\Microsoft VS Code\Code.exe'
NPP_CONFIG = ('<?xml version="1.0" encoding="UTF-8" ?><NotepadPlus><GUIConfigs>'
              '<GUIConfig name="Caret" width="1" blinkRate="0" /></GUIConfigs></NotepadPlus>')
# Settings that keep VS Code's own animations out of the measured band.
VSCODE_SETTINGS = ('{"editor.cursorBlinking":"solid","editor.quickSuggestions":{"other":false},'
                   '"editor.wordBasedSuggestions":"off","editor.suggestOnTriggerCharacters":false,'
                   '"workbench.startupEditor":"none","editor.fontSize":20,"window.restoreWindows":"none",'
                   '"chat.disableAIFeatures":true%s}')


def _vscode(extra=''):
    return (r"New-Item -Force -ItemType Directory $env:APPDATA\Code\User | Out-Null; "
            r"Set-Content $env:APPDATA\Code\User\settings.json '" + VSCODE_SETTINGS % extra + r"'; "
            r'Set-Content C:\t\v.txt ""; Start-Process "' + VSCODE +
            r'" "--disable-workspace-trust --disable-extensions C:\t\v.txt"')


class App:
    def __init__(self, name, proc, launch, wait, prep=None, field=(0.35, 0.3), addr=False, setup=None,
                 whole_change=False, read=None, clear=None, maximize=True, signed_in=False, verify=None,
                 caps_first=False, close=None):
        self.name, self.proc, self.launch, self.wait = name, proc, launch, wait
        # Fields that Ctrl+A, Ctrl+C cannot read or Ctrl+A, Backspace cannot
        # empty (a spreadsheet cell) bring their own.
        self.read, self.clear = read, clear
        # The Start menu is no window to maximize.
        self.maximize = maximize
        # A signed-in chat app: Enter is refused while it is under test, its
        # screen is not saved, and `verify` checks the safe chat before every
        # clear, so before each case.
        self.signed_in, self.verify = signed_in, verify
        # The app capitalizes the first letter of a sentence (Office AutoCorrect).
        self.caps_first = caps_first
        # Puts away what kill_all cannot: Start search is no app process.
        self.close = close
        self.prep, self.field, self.addr = prep, field, addr
        # Latency watches every area that typing changes, not only the top one:
        # a sheet shows the text in the formula bar and in the cell.
        self.whole_change = whole_change
        # Host-side step before launch, e.g. copying files into the VM.
        self.setup = setup


ELECTRON_APP = Path(__file__).resolve().parent.parent / 'electron-app'
JAVA_PROBE = Path(__file__).resolve().parent.parent / 'java-probe' / 'SwingProbe.java'


def _put_java_probe():
    gput(r'C:\t\SwingProbe.java', JAVA_PROBE.read_bytes())


def _swing(kind):
    # A JDK unpacked to C:\t\jdk runs the probe straight from source.
    return App('swing' + kind, 'javaw', r"Start-Process C:\t\jdk\bin\javaw.exe 'C:\t\SwingProbe.java %s'" % kind, 6,
               setup=_put_java_probe)


# Caret blinking, smooth caret movement and animated scrolling show up as
# screen changes in latency runs.
IDEA_EDITOR = ('<application><component name="EditorSettings">'
               '<option name="IS_CARET_BLINKING" value="false" />'
               '<option name="IS_SMOOTH_CARET_BLINKING" value="false" />'
               '<option name="IS_SMOOTH_CARET_MOVEMENT" value="false" />'
               '<option name="IS_ANIMATED_SCROLLING" value="false" />'
               '</component></application>')
IDEA = (r"$o = Get-ChildItem $env:APPDATA\JetBrains -Directory -Filter IntelliJIdea* | Select-Object -First 1; "
        r"if ($o) { Set-Content (Join-Path $o.FullName 'options\editor.xml') '" + IDEA_EDITOR + r"' }; "
        r'New-Item -Force -ItemType Directory C:\t\ij | Out-Null; Set-Content C:\t\ij\probe.txt $null; '
        r'Start-Process C:\t\idea\bin\idea64.exe C:\t\ij\probe.txt')


# The public test sheet anyone may edit; its second tab is kept empty.
GSHEET = ('https://docs.google.com/spreadsheets/d/1yaSjXDYO2bRCwV2DR8DatN1QGBowzmo67J7LrkAmHF0/edit')


def _gsheet_prep():
    click(308 / 1600, 883 / 900)
    time.sleep(1.5)


def _idea_prep():
    # Each start opens a "Trial" tab over the file and a toast at the top
    # right; close both. With neither shown, the clicks land on empty space.
    click(0.8888, 0.1733)
    time.sleep(1)
    click(0.4588, 0.07)
    time.sleep(2)


def _put_electron_app():
    u(r'New-Item -Force -ItemType Directory C:\t\eapp | Out-Null')
    for f in ELECTRON_APP.iterdir():
        gput('C:\\t\\eapp\\' + f.name, f.read_bytes())


# A vault with one empty note, opened at start. CodeMirror draws its own
# blinking caret; a CSS snippet stops it.
OBSIDIAN = r"""
$v = 'C:\t\vault'
Remove-Item $v -Recurse -Force -ea 0
New-Item -Force -ItemType Directory "$v\.obsidian\snippets" | Out-Null
New-Item -Force -ItemType File "$v\probe.md" | Out-Null
Set-Content "$v\.obsidian\snippets\noblink.css" '.cm-cursor, .cm-dropCursor { animation: none !important; }'
Set-Content "$v\.obsidian\appearance.json" '{"enabledCssSnippets":["noblink"]}'
Set-Content "$v\.obsidian\app.json" '{"spellcheck":false}'
Set-Content "$v\.obsidian\workspace.json" '{"main":{"id":"m","type":"split","children":[{"id":"t","type":"tabs","children":[{"id":"l","type":"leaf","state":{"type":"markdown","state":{"file":"probe.md","mode":"source","source":false}}}]}],"direction":"vertical"},"active":"l","lastOpenFiles":["probe.md"]}'
New-Item -Force -ItemType Directory "$env:APPDATA\obsidian" | Out-Null
Set-Content "$env:APPDATA\obsidian\obsidian.json" '{"vaults":{"wgprobe000000001":{"path":"C:\\t\\vault","ts":1733300000000,"open":true}}}'
Start-Process "$env:LOCALAPPDATA\Programs\Obsidian\Obsidian.exe"
"""


OFFICE = r'C:\Program Files\Microsoft Office\root\Office16'
WPS = r'$env:LOCALAPPDATA\Kingsoft\"WPS Office"\12.2.0.23196\office6\wps.exe'


def _excel_prep():
    # Ctrl+N before the start screen is up opens nothing: the keys would go
    # to an Excel window with no sheet.
    _front('EXCEL', (0.5, 0.6))
    key('CTRL', 'n')
    for _ in range(15):
        time.sleep(1)
        if 'Book' in u('(Get-Process EXCEL -ea 0 | ?{$_.MainWindowTitle}).MainWindowTitle'):
            return
    raise RuntimeError('excel: no new workbook')


def _cell_read():
    """Ctrl+Enter ends the edit and keeps the cell selected, whichever way
    Enter is set to move; the copied cell ends with a line break."""
    key('CTRL', '\n')
    time.sleep(0.3)
    got = read_copy()
    key('ESC')
    time.sleep(0.2)
    return got


def _cell_clear():
    key('ESC')
    time.sleep(0.2)
    key('DEL')
    time.sleep(0.3)


def read_copy():
    """Ctrl+C alone (the selection is already the whole field)."""
    # A clipboard held by another process keeps the last copy, which could
    # pass for this one.
    # The app that copied last may hold the clipboard for a moment.
    if u("$n=0; do{ Set-Clipboard 'NOCOPY' -ea 0; if((Get-Clipboard -Raw) -ceq 'NOCOPY'){'NOCOPY'; break}; sleep -m 100; $n++ }while($n -lt 10)").strip() != 'NOCOPY':
        raise RuntimeError('clipboard not reset')
    key('CTRL', 'c')
    time.sleep(0.25)
    return u("$n=0; do{ $c=Get-Clipboard -Raw; if($c -cne 'NOCOPY' -and $c){break}; sleep -m 100; $n++ }while($n -lt 30); $c")


def _pptx_prep():
    _front('POWERPNT', (0.3, 0.012))
    # Blank Presentation on the start screen.
    click(0.1575, 0.233)
    time.sleep(5)


def _wps_prep():
    # WPS can take half a minute to show its window. The title bar, which
    # WPS fills with its tabs, takes the focus click.
    _front('wps', (0.5, 0.012))
    # Only the Home tab: a restored document would sit where New is.
    _check_header('wps-home-only', (50, 5, 250, 35), what='tab bar')
    # The New tab button, not Ctrl+N: a shortcut reaches whichever window
    # is in front by then, and Explorer opens a window for it.
    click(0.131, 0.021)
    time.sleep(5)
    click(0.2175, 0.25)
    time.sleep(6)


def _lowriter_prep():
    # The status bar takes the click; the first-start welcome box, if up,
    # belongs to the same process and takes the Escape.
    # Windows 10's taskbar sits along the bottom, under the status bar: a
    # click at the very bottom would start the app pinned there.
    _front('soffice.bin', (0.5, 0.935 if vm.windows_build() < 22000 else 0.99))
    key('ESC')
    time.sleep(1)


REFS = Path(__file__).resolve().parent / 'refs'


def _front(proc, spot):
    """Wait for the window, maximize it and click a spot that takes no keys:
    a window that shows itself is not yet in front."""
    for _ in range(40):
        if u('(Get-Process %s -ea 0 | ?{$_.MainWindowTitle}).MainWindowTitle' % proc):
            break
        time.sleep(1)
    time.sleep(4)
    maximize(proc)
    time.sleep(1)
    click(*spot)
    time.sleep(1)
    if foreground() != proc:
        raise RuntimeError(f'{proc}: window not in front, {foreground()!r} is')


def _check_header(name, box, what='chat header'):
    """Chat apps show the other side that you are typing: type only in your
    own notes chat, whose header must match the saved picture.

    This checks what the screen shows, not which control has the keys:
    asking UI Automation would switch Chromium apps into their
    accessibility mode, which changes the text path under test."""
    from PIL import Image, ImageChops, ImageStat
    want = Image.open(REFS / f'{name}.png').convert('RGB')
    # Teams draws its page some seconds after its window comes up.
    for _ in range(15):
        with tempfile.TemporaryDirectory() as d:
            shot(f'{d}/s.ppm')
            screen = Image.open(f'{d}/s.ppm').convert('RGB')
        # A draft left in a growing message box moves the page up.
        x0, y0, x1, y1 = box
        diff, dy = min((sum(ImageStat.Stat(ImageChops.difference(
            screen.crop((x0, y0 + dy, x1, y1 + dy)), want)).mean) / 3, dy) for dy in range(-40, 41))
        # The right page measures 0.0 (the same pixels); a crop that lost one
        # glyph and moved still scored 0.8, another app's header 15.6.
        if diff <= 0.5:
            return dy
        time.sleep(1)
    raise RuntimeError(f'{name}: {what} differs ({diff:.1f}), not typing there')


def _zalo_prep():
    # My Documents (once "Cloud của tôi"): the chat with yourself.
    _front('Zalo', (0.644, 0.133))
    click(0.156, 0.069)
    time.sleep(1)
    # Its Close button shows only while the search box is open and has the
    # keys; the query must not reach a chat restored at start.
    _check_header('zalo-search-open', (392, 50, 436, 76), what='search box')
    # "cloud" finds zCloud first, which is not that chat.
    type_('my doc')
    time.sleep(3)
    click(0.156, 0.222)
    time.sleep(3)
    _check_header('zalo-self', (470, 30, 700, 70))


def _telegram_prep():
    # Saved Messages: the chat with yourself.
    _front('Telegram', (0.7, 0.667))
    # Ctrl+0 opens it directly: nothing typed, no result picked by place.
    key('CTRL', '0')
    time.sleep(2)
    _check_header('telegram-self', (655, 35, 860, 65))


def _slack_prep():
    # Slack opens where it was left: the direct messages with yourself.
    _front('slack', (0.75, 0.3))
    _check_header('slack-self', (736, 566, 884, 592))


def _teams_prep():
    # A new chat with no one in To: nothing typed there can be sent.
    _front('ms-teams', (0.65, 0.75))
    # Before any key: a restored draft addressed to someone is theirs.
    _check_header('teams-to-empty', (550, 64, 790, 94), what='empty To line')
    # The page can sit off its place for a moment while Teams lays it out.
    if _check_header('teams-new', (880, 556, 1200, 582)):
        time.sleep(3)
    if _check_header('teams-new', (880, 556, 1200, 582)):
        # A draft from an earlier run grows the box upwards, over a button
        # row where its text was: empty it from its text line, then click
        # away so the box shrinks back.
        click(0.4, 0.893)
        time.sleep(0.5)
        key('CTRL', 'a')
        time.sleep(0.2)
        key('BS')
        time.sleep(0.5)
        click(0.65, 0.75)
        time.sleep(3)
        if _check_header('teams-new', (880, 556, 1200, 582)):
            raise RuntimeError('teams: message box still grown, draft left?')


def _teams_verify():
    _check_header('teams-new', (880, 556, 1200, 582))
    # The new-chat banner stays when a recipient is picked: To must be empty.
    _check_header('teams-to-empty', (550, 64, 790, 94), what='empty To line')


def _discord_prep():
    # Add Friend: its note box sends nothing until its button is pressed.
    _front('Discord', (0.5, 0.75))
    # Discord greets a start with an offer box over the page.
    key('ESC')
    time.sleep(1)
    _check_header('discord-add-friend', (448, 98, 640, 124))


def _start_prep():
    click(0.5, 0.6)
    time.sleep(0.5)
    key('WIN')
    time.sleep(2)


def _start_read():
    """Start search shows its first suggestion as grey text after the caret,
    and Ctrl+C copies it too: the box's UI Automation value has only what
    was typed."""
    time.sleep(0.3)
    return u(r"""Add-Type -AssemblyName UIAutomationClient
$f=[Windows.Automation.AutomationElement]::FocusedElement
$f.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).Current.Value""") or 'NOCOPY'


def _vscode_prep():
    # First start shows a sign-in dialog; Escape closes it.
    key('ESC')
    time.sleep(0.5)
    key('ESC')
    time.sleep(0.5)


APPS = {a.name: a for a in [
    App('notepad', 'Notepad', 'Start-Process notepad.exe', 4),
    # Notepad++ blinks its caret on its own timer; a config with only the caret
    # entry turns that off (the rest falls back to defaults).
    App('npp', 'notepad++',
        r"New-Item -Force -ItemType Directory $env:APPDATA\Notepad++ | Out-Null; "
        r"Set-Content $env:APPDATA\Notepad++\config.xml '" + NPP_CONFIG + r"'; "
        r"Start-Process 'C:\Program Files\Notepad++\notepad++.exe' '-multiInst -nosession -notabbar'", 5),
    App('vscode', 'Code', _vscode(), 12, prep=_vscode_prep),
    # The editor's older input path: a hidden textarea instead of EditContext.
    App('vscodeta', 'Code', _vscode(',"editor.editContext":false,"editor.experimentalEditContextEnabled":false'), 12, prep=_vscode_prep),
    App('edgeweb', 'msedge', r"Start-Process msedge.exe '--no-first-run --start-maximized file:///C:/t/p.html'", 5),
    App('edgeaddr', 'msedge', r"Start-Process msedge.exe '--no-first-run --start-maximized file:///C:/t/p.html'", 5, addr=True),
    App('chrome', 'chrome', r"Start-Process 'C:\Program Files\Google\Chrome\Application\chrome.exe' "
        r"'--no-first-run --no-default-browser-check --start-maximized file:///C:/t/p.html'", 12),
    App('wpf', 'wpfprobe', r'Start-Process C:\t\wpfprobe.exe', 4),
    App('electronta', 'electron', r"Start-Process C:\t\electron\electron.exe 'C:\t\eapp'", 5,
        setup=_put_electron_app),
    App('electronce', 'electron', r"Start-Process C:\t\electron\electron.exe 'C:\t\eapp --ce'", 5,
        setup=_put_electron_app),
    # The first body line sits just under the note title.
    App('obsidian', 'Obsidian', OBSIDIAN, 8, field=(0.45, 0.19)),
    App('marktext', 'marktext', r'Start-Process $env:LOCALAPPDATA\Programs\marktext\marktext.exe', 8),
    # Windows PowerShell's PSReadLine: Ctrl+A selects the line, Ctrl+C copies it.
    App('terminal', 'WindowsTerminal', 'Start-Process wt.exe', 5),
    # The VM has no OpenGL: Mesa's opengl32.dll sits next to alacritty.exe
    # and draws in software.
    # Warp types into its own editor at the bottom; the shell gets the line
    # on Enter. Onboarding was skipped by hand once ("Skip", "Skip for now").
    App('warp', 'warp', r'Start-Process "$env:LOCALAPPDATA\Programs\Warp\warp.exe"', 10, field=(0.6, 0.93)),
    App('alacritty', 'alacritty',
        r"$env:GALLIUM_DRIVER='llvmpipe'; Start-Process C:\t\alacritty\alacritty.exe", 6),
    # IntelliJ IDEA from the Windows zip, unpacked to C:\t\idea. First start was
    # walked through by hand (agreement, no statistics, skip import).
    App('idea', 'idea64', IDEA, 25, prep=_idea_prep, field=(0.65, 0.4)),
    # Kiosk with a profile of its own: the VM's default Edge profile is signed in.
    App('gsheet', 'msedge', r"Remove-Item C:\t\gs-profile -Recurse -Force -ea 0; Start-Process msedge.exe "
        r"'--kiosk %s --edge-kiosk-type=fullscreen --no-first-run --user-data-dir=C:\t\gs-profile'" % GSHEET, 15,
        prep=_gsheet_prep, field=(96 / 1600, 176 / 900), whole_change=True),
    # Office and other editors people write Vietnamese in. First starts were
    # gone through once by hand where they asked something.
    App('word', 'WINWORD', rf"Start-Process '{OFFICE}\WINWORD.EXE' '/q /w'", 10, field=(0.5, 0.3), caps_first=True),
    App('excel', 'EXCEL', rf"Start-Process '{OFFICE}\EXCEL.EXE' '/e'", 10, prep=_excel_prep,
        field=(0.065, 0.276), read=_cell_read, clear=_cell_clear),
    App('pptx', 'POWERPNT', rf"Start-Process '{OFFICE}\POWERPNT.EXE'", 12, prep=_pptx_prep, field=(0.59, 0.52), caps_first=True),
    App('firefox', 'firefox', r"Start-Process 'C:\Program Files\Mozilla Firefox\firefox.exe' 'file:///C:/t/p.html'", 8),
    App('wps', 'wps', f'Start-Process {WPS}', 14, prep=_wps_prep, field=(0.5, 0.35)),
    App('lowriter', 'soffice.bin', r"Start-Process 'C:\Program Files\LibreOffice\program\soffice.exe' '--writer --norestore'",
        10, prep=_lowriter_prep, field=(0.5, 0.3)),
    # Chat apps, signed in: they type only in the chat with yourself, and no
    # case may press Enter there.
    App('zalo', 'Zalo', r'Start-Process $env:LOCALAPPDATA\Programs\Zalo\Zalo.exe', 1, prep=_zalo_prep,
        field=(0.375, 0.971), signed_in=True, verify=lambda: _check_header('zalo-self', (470, 30, 700, 70))),
    App('telegram', 'Telegram', r"Start-Process $env:APPDATA\'Telegram Desktop'\Telegram.exe", 1,
        prep=_telegram_prep, field=(0.6, 0.973), signed_in=True,
        verify=lambda: _check_header('telegram-self', (655, 35, 860, 65))),
    App('slack', 'slack', r'Start-Process $env:LOCALAPPDATA\slack\slack.exe', 1, prep=_slack_prep, field=(0.51, 0.845),
        signed_in=True, verify=lambda: _check_header('slack-self', (736, 566, 884, 592))),
    App('teams', 'ms-teams', 'Start-Process ms-teams:', 1, prep=_teams_prep, field=(0.4, 0.938),
        signed_in=True, verify=_teams_verify),
    App('discord', 'Discord', r"Start-Process $env:LOCALAPPDATA\Discord\Update.exe '--processStart Discord.exe'", 10,
        prep=_discord_prep, field=(0.519, 0.278), signed_in=True,
        verify=lambda: _check_header('discord-add-friend', (448, 98, 640, 124))),
    # Windows 10: WordPad's RichEdit, and a console window of its own. The
    # console runs a copy of powershell.exe under another name, so closing
    # it cannot stop the kit's agent.
    # The click lands right of the first line, at its end.
    App('wordpad', 'wordpad', 'Start-Process write.exe', 4, field=(0.9, 0.25)),
    App('conhost', 'psconsole', r"Copy-Item $env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe C:\t\psconsole.exe -Force; "
        r"Start-Process C:\t\psconsole.exe '-NoLogo -NoProfile'", 4),
    # Windows 11 opens consoles in Windows Terminal; conhost.exe forces the classic window.
    App('conhost11', 'psconsole', r"Copy-Item $env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe C:\t\psconsole.exe -Force; "
        r"Start-Process conhost.exe 'C:\t\psconsole.exe -NoLogo -NoProfile'", 4),
    App('cmdcon', 'cmdconsole', r"Copy-Item $env:SystemRoot\System32\cmd.exe C:\t\cmdconsole.exe -Force; "
        r"Start-Process C:\t\cmdconsole.exe", 4,
        # Ctrl+A selects screen text in cmd, not the line: Escape clears it.
        clear=lambda: (key('ESC'), time.sleep(0.3))),
    # Windows 10's Start search box sits at the bottom left.
    App('start10', 'SearchApp', '$null', 0, prep=_start_prep, field=(0.12, 0.96), read=_start_read,
        maximize=False, close=lambda: key('ESC')),
    App('start', 'SearchHost', '$null', 0, prep=_start_prep, field=(0.25, 0.133), read=_start_read,
        maximize=False, close=lambda: key('ESC')),
    _swing('area'),
    _swing('field'),
    _swing('pane'),
]}

vm.CHAT_PROCS.update(a.proc for a in APPS.values() if a.signed_in)

# Zalo starts with Windows and raises its window over the app under test.
ALL_PROCS = ('Notepad,wordpad,psconsole,cmdconsole,notepad++,Code,msedge,chrome,wpfprobe,electron,Obsidian,marktext,Zalo,WindowsTerminal,alacritty,warp,'
             'javaw,idea64,WINWORD,EXCEL,POWERPNT,firefox,wps,soffice,soffice.bin,Telegram,slack,ms-teams,Discord')


# WPS reopens every document of a killed session as a tab; the list is here.
WPS_TABS = r'$env:APPDATA\kingsoft\office6\synccfg\default\head\workarea.cfg'


def kill_all():
    # Apps that are still starting spawn helpers after the list is taken:
    # stop again until none is left.
    left = u(r'for($i=0; $i -lt 15; $i++){ $p=Get-Process %s -ea 0; if(!$p){break}; '
             r'$p | Stop-Process -Force -ea 0; $p | Wait-Process -Timeout 2 -ea 0 }; '
             r'"$(@(Get-Process wps -ea 0).Count) $(Remove-Item %s -ea 0; Test-Path %s)"'
             % (ALL_PROCS, WPS_TABS, WPS_TABS), timeout=90)
    # A WPS still running could write its tab list again. Another app left
    # over fails the next app's foreground check.
    if left.strip() != '0 False':
        raise RuntimeError(f'WPS not closed or its tab list left: {left!r}')
    time.sleep(1.5)


def clear(app):
    if app.verify:
        app.verify()
    if app.clear:
        app.clear()
        return
    if app.addr:
        key('CTRL', 'l')
        time.sleep(0.4)
    key('CTRL', 'a')
    time.sleep(0.15)
    key('BS')
    time.sleep(0.3)


def close(app):
    """Clear a signed-in app's draft, if its safe chat is still on screen,
    then close everything. Returns a note when the draft was left."""
    note = ''
    try:
        if app.signed_in:
            # Drafts sync to the user's other devices.
            try:
                clear(app)
                # Telegram writes a draft change a second after it.
                time.sleep(2)
            except RuntimeError as e:
                note = f'draft not cleared: {e}'
        if app.close:
            app.close()
    finally:
        kill_all()
    return note


def read(app):
    """The field's whole text."""
    return app.read() if app.read else read_all()


def ready(name):
    """Open the app maximized, click into its field and check it has the keys."""
    app = APPS[name]
    vm.NO_ENTER[0] = app.signed_in
    kill_all()
    if 'p.html' in app.launch:
        gput(PAGE, PAGE_HTML)
    if app.setup:
        app.setup()
    u(app.launch)
    time.sleep(app.wait)
    if app.maximize:
        maximize(app.proc)
    time.sleep(0.8)
    if app.prep:
        app.prep()
    click(*app.field)
    time.sleep(0.3)
    fg = foreground()
    # Windows 10 names its Notepad process in lowercase.
    if fg.lower() != app.proc.lower():
        raise RuntimeError(f'{name}: keys go to {fg!r}, not {app.proc!r}')
    clear(app)
    return app

"""Walks the settings window (crates/ngosen-settings) on a test VM and checks what it does.

Usage: walk.py <ngosen-settings.exe> <output folder> [part ...]
Parts: tree save words quick apps convert backup machine about keys type tray look (default: all but look, which changes the theme).

The user's settings are put back afterwards. No key is sent unless the window is in front: real chat
apps are signed in on these machines.
"""
import base64
import hashlib
import os
import sys
import time

from PIL import Image

import vm
from cases import ENGLISH_SENTENCES, SENTENCES

LOCAL, OUT = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
DIR = r'C:\t\walk-' + hashlib.sha1(open(LOCAL, 'rb').read()).hexdigest()[:8]
EXE = DIR + r'\NgoSen.Settings.exe'
KEPT = DIR + r'\before.reg'
FIND = f"$p=Get-Process NgoSen.Settings -ea 0 | ? Path -eq '{EXE}' | Select -First 1; "
READ = r'''Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,UIAutomationClientsideProviders
# Without these PowerShell sees a Windows text field as a nameless pane.
$null=[Windows.Automation.AutomationElement]::RootElement.Current.Name
[Windows.Automation.ClientSettings]::RegisterClientSideProviderAssembly([Reflection.Assembly]::LoadWithPartialName('UIAutomationClientsideProviders').GetName())
$AE=[Windows.Automation.AutomationElement]; $C=[Windows.Automation.ControlType]; $K='HKCU:\Software\NgoSen'
''' + FIND + r'''
$w=$AE::FromHandle($p.MainWindowHandle)
function All($n){ $w.FindAll('Descendants',(New-Object Windows.Automation.PropertyCondition($AE::NameProperty,$n))) }
function Kind($t){ $w.FindAll('Descendants',(New-Object Windows.Automation.PropertyCondition($AE::ControlTypeProperty,$t))) }
function Pat($n,$pt){ foreach($e in All $n){ $x=$null; if($e.TryGetCurrentPattern($pt,[ref]$x)){ return $x } } }
$T=[Windows.Automation.TogglePattern]::Pattern;$I=[Windows.Automation.InvokePattern]::Pattern;$S=[Windows.Automation.SelectionItemPattern]::Pattern;$E=[Windows.Automation.ExpandCollapsePattern]::Pattern;$V=[Windows.Automation.ValuePattern]::Pattern
function Foc { $f=$AE::FocusedElement.Current; "$($f.Name) [$($f.ControlType.ProgrammaticName.Substring(12))]" }
function Val($v){ $r=(Get-ItemProperty $K -ea 0).$v; if($null -eq $r){'unset'}else{"$r"} }
# Windows' own field of several lines is a document: no value, but a text.
function Text($n){ foreach($e in All $n){ $x=$null; if($e.TryGetCurrentPattern([Windows.Automation.TextPattern]::Pattern,[ref]$x)){ return $x.DocumentRange.GetText(-1) } } }
function Told($n){ [string]@(All $n).Count }
function Go($n){ (Pat $n $S).Select(); Start-Sleep -m 300 }
'''
failed = []


def u(script):
    return vm.u(READ + script).strip()


def check(name, got, want):
    ok = got == want
    if not ok:
        failed.append(name)
    print('ok  ' if ok else 'FAIL', name, '' if ok else f': got {got!r}, want {want!r}', flush=True)


def stop():
    vm.u(FIND + 'if($p){Stop-Process $p -Force}')
    time.sleep(0.4)


def start(*args):
    given = f"-ArgumentList '{' '.join(args)}'" if args else ''
    vm.u(f"$p=Start-Process '{EXE}' {given} -PassThru; $t=0; while($p.MainWindowHandle -eq 0 -and $t++ -lt 100)"
         "{Start-Sleep -m 50; $p.Refresh()}; [void](New-Object -ComObject WScript.Shell).AppActivate($p.Id)")
    time.sleep(1)


def rect():
    return list(map(int, vm.u(vm._WIN32 + FIND + '$r=New-Object VmRect; [void][VmW]::GetWindowRect($p.MainWindowHandle,'
                              '[ref]$r); "$($r.L) $($r.T) $($r.R) $($r.B)"').split()))


def screen():
    return list(map(int, vm.u('Add-Type -A System.Windows.Forms; $b=[Windows.Forms.Screen]::PrimaryScreen.Bounds; '
                              '"$($b.Width) $($b.Height)"').split()))


def shot(name):
    raw = f'{OUT}/raw.ppm'
    vm.shot(raw)
    image = Image.open(raw).convert('RGB')
    left, top, right, bottom = rect()
    image.crop((max(left, 0), max(top, 0), min(right, image.width), min(bottom, image.height))).save(f'{OUT}/{name}.png')
    os.remove(raw)


def in_front():
    got = vm.foreground()
    if got != 'NgoSen.Settings':
        raise SystemExit(f'{got} is in front: no key sent')


def front():
    """Clicks the title bar, as a person would."""
    left, top, _, _ = rect()
    width, height = screen()
    vm.click((left + 420) / width, (top + 14) / height)
    time.sleep(0.4)
    in_front()


def into(name):
    """Clicks a text field, as a person would."""
    front()
    x, y = map(float, u(f"$r=(All '{name}' | ? {{ $_.Current.ControlType -in $C::Edit,$C::Document }})[0].Current.BoundingRectangle; "
                        "\"$($r.X+$r.Width/2) $($r.Y+$r.Height/2)\"").split())
    width, height = screen()
    vm.click(x / width, y / height)
    time.sleep(0.4)


def keys(*names):
    for n in names:
        in_front()
        vm.key(*n.split('+')) if len(n) > 1 else vm.key(n)
        time.sleep(0.25)


def reset(**values):
    """Settings as after a fresh install, but for `values`."""
    rows = ''.join(f"Set-ItemProperty $K {n} {v!r} -Type {'DWord' if isinstance(v, int) else 'String'}; "
                   for n, v in values.items())
    vm.u(r"$K='HKCU:\Software\NgoSen'; foreach($n in 'InputMethod','FixTypos','FixMisspellings','LearnDiacritics','GuessDiacritics',"
         "'KeepAfter','AutoNonVnRestore','DropExtraKeys','LockWordKey','OutputCharset','ModernStyle','EnableDictionary',"
         "'DoubleHyphenToEmDash','TrayIcon','AutoCapitalizeAfterPunctuation','CapitalizeLineStart','CapitalizeStartOfText','Macros','MacrosInEnglish',"
         "'W2U','BracketTransform','ShortFinals','ShortOnsets','DoubleSpaceToPeriod','ChatShorthand','DictionaryWords','AppRules',"
         "'ConvertFrom','ConvertTo','ConvertCase','ConvertStripDiacritics','ConvertHotkey','UpdateCheck','Log'){"
         "Remove-ItemProperty $K $n -ea 0}; Remove-ItemProperty $K\\Macros Table,Templates,English,VietnameseOnly -ea 0; Set-ItemProperty $K SettingsVersion 1 -Type DWord; " + rows)


# The keys' own rules, which a .reg file does not hold.
RULES = r"foreach($k in 'HKCU:\Software\NgoSen','HKCU:\Software\NgoSen\Macros'){ if(Test-Path $k){ (Get-Acl $k).Sddl }else{ 'none' } }"


def keep():
    vm.u(rf'reg export HKCU\Software\NgoSen {KEPT} /y')
    if vm.u(f"Test-Path '{KEPT}'").strip() != 'True':
        raise SystemExit('the settings could not be kept')
    return vm.u(RULES).split('\r\n')


def put_back(rules):
    vm.u(r"$k='HKCU:\Software\NgoSen'; Remove-ItemProperty $k *; Remove-Item $k\Macros -Recurse -ea 0; " + f"reg import {KEPT} 2>&1")
    for key, sddl in zip((r'HKCU:\Software\NgoSen', r'HKCU:\Software\NgoSen\Macros'), rules):
        if sddl.strip() != 'none':
            vm.u(f"$a=Get-Acl '{key}'; $a.SetSecurityDescriptorSddlForm('{sddl.strip()}','Access'); Set-Acl '{key}' $a")
    vm.u(rf'reg export HKCU\Software\NgoSen {KEPT}.after /y')
    same = vm.u(f"(Get-FileHash '{KEPT}').Hash -eq (Get-FileHash '{KEPT}.after').Hash").strip()
    # AI only says the rules were set by hand; they are the same ones.
    plain = [r.replace('D:AI(', 'D:(') for r in vm.u(RULES).split('\r\n')]
    check('the settings are as before', (same, plain), ('True', [r.replace('D:AI(', 'D:(') for r in rules]))


def tree():
    start()
    check('pages', u("@(Kind $C::TabItem | % { $_.Current.Name }) -join ', '"),
          'Gõ chữ, Gõ nhanh, Nâng cao, Theo từng app, Chuyển mã, Sao lưu, Kiểm tra máy, Giới thiệu')
    check('learning is off with its reason', u("$e=(All 'Học từ chữ bạn gõ')[0].Current; "
                                             "\"$($e.IsEnabled) $($e.HelpText.Substring(0,12))\""), 'False Chỉ học khi')
    check('an off switch refuses', u("try{ (Pat 'Học từ chữ bạn gõ' $T).Toggle(); 'toggled' }catch{ 'refused' }; "
                                     "Val LearnDiacritics"), 'refused\r\nunset')
    shot('go-chu')
    check('sub page and back', u("(Pat 'Xem chữ đã học' $I).Invoke(); Start-Sleep -m 500; $a=Foc; "
                                 "(Pat 'Quay lại' $I).Invoke(); Start-Sleep -m 500; \"$a | $(Foc)\""),
          'Quay lại [Button] | Xem chữ đã học [Button]')
    u("Go 'Nâng cao'; (Pat 'Bảng mã và cách bỏ dấu' $E).Expand(); Start-Sleep -m 100")
    check('groups stay open', u("Go 'Gõ chữ'; Go 'Nâng cao'; (Pat 'Bảng mã và cách bỏ dấu' $E).Current.ExpandCollapseState"), 'Expanded')
    shot('nang-cao')
    names = u("$bad=@(); foreach($q in 'Gõ chữ','Nâng cao'){ Go $q; foreach($e in $w.FindAll('Descendants',"
              "(New-Object Windows.Automation.PropertyCondition($AE::IsKeyboardFocusableProperty,$true))))"
              "{ if(-not $e.Current.Name){ $bad+=$e.Current.AutomationId } } }; \"$($bad.Count) $bad\"")
    check('controls without a name', names, '0')
    u("$w.GetCurrentPattern([Windows.Automation.TransformPattern]::Pattern).Resize(640,480); Start-Sleep -m 300")
    shot('nang-cao-smallest')


def save():
    """Every setting of the two pages: written, told, undone."""
    reset(FixTypos=1)
    start()
    for page, switches in (('Gõ chữ', [('Sửa lỗi trượt phím', 'FixTypos', '1 0 1'),
                                       ('Học từ chữ bạn gõ', 'LearnDiacritics', 'unset 0 unset')]),
                           ('Nâng cao', [('Sửa lỗi hỏi, ngã', 'FixMisspellings', 'unset 0 unset'),
                                         ('Đoán dấu', 'GuessDiacritics', 'unset 1 unset'),
                                         ('Giữ nguyên từ không phải tiếng Việt', 'AutoNonVnRestore', 'unset 0 unset'),
                                         ('Tự bỏ phím thừa và thêm dấu cách', 'DropExtraKeys', 'unset 0 unset'),
                                         ('Dùng Chữ của tôi', 'EnableDictionary', 'unset 1 unset'),
                                         ('Hai gạch nối ra gạch dài', 'DoubleHyphenToEmDash', 'unset 1 unset')])):
        u(f"Go '{page}'; $x=Pat 'Bảng mã và cách bỏ dấu' $E; if($x){{$x.Expand()}}")
        for label, name, want in switches:
            check(f'switch {name}', u(f"$a=Val {name}; (Pat '{label}' $T).Toggle(); $b=Val {name}; "
                                      f"(Pat 'Hoàn tác' $I).Invoke(); Start-Sleep -m 400; \"$a $b $(Val {name})\""), want)
    for label, item, name, want in (('Giữ chữ như đã gõ khi trả về', 'Ba lần', 'KeepAfter', '3'),
                                    ('Phím chốt chữ', 'Shift', 'LockWordKey', 'shift'),
                                    ('Bảng mã', 'TCVN3 (ABC)', 'OutputCharset', 'TCVN3 (ABC)'),
                                    ('Cách bỏ dấu', 'Kiểu cũ: hòa, thúy', 'ModernStyle', '0'),
                                    ('Biểu tượng trên thanh tác vụ', 'Chữ một màu', 'TrayIcon', 'letters')):
        check(f'choice {name}', u(f"(Pat '{label}' $E).Expand(); Start-Sleep -m 300; (Pat '{item}' $S).Select(); "
                                  f"Start-Sleep -m 200; $b=Val {name}; $s=(Pat '{label}' $V).Current.Value; "
                                  f"(Pat 'Hoàn tác' $I).Invoke(); Start-Sleep -m 400; \"$b | $s | $(Val {name})\""),
              f'{want} | {item} | unset')
    check('the message goes by itself', u("(Pat 'Giữ nguyên từ không phải tiếng Việt' $T).Toggle(); $a=Told 'Hoàn tác'; "
                                          "Start-Sleep 7; \"$a $(Told 'Hoàn tác')\""), '1 0')
    check('a change made elsewhere shows on coming back', u(
        "Set-ItemProperty $K AutoNonVnRestore 1 -Type DWord; [void](New-Object -ComObject WScript.Shell).AppActivate('Program Manager'); "
        "$n=Start-Process charmap -PassThru; Start-Sleep 2; Stop-Process $n; Start-Sleep -m 300; "
        "[void](New-Object -ComObject WScript.Shell).AppActivate($p.Id); Start-Sleep 1; "
        "(Pat 'Giữ nguyên từ không phải tiếng Việt' $T).Current.ToggleState"), 'On')
    front()
    keys('CTRL+z')
    check('no undo over a newer value', u('Val AutoNonVnRestore'), '1')


CHAT = r"$F=$env:LOCALAPPDATA+'\NgoSen\kept-chat-shorthand'; "
SET = "function Put($n,$t){ (Pat $n $V).SetValue($t); Start-Sleep -m 150 } function Press($n){ (Pat $n $I).Invoke(); Start-Sleep -m 400 } "


def words():
    """The user's own words and the learned ones."""
    reset(EnableDictionary=1)
    start()
    u("Go 'Nâng cao'; (Pat 'Xem và thêm chữ' $I).Invoke()")
    box = "'Chữ cần thêm vào Chữ của tôi'"
    listed = "(Get-ItemProperty $K).DictionaryWords -join ','"
    check('a bad word is refused', u(SET + f"Put {box} 'hai chữ'; \"$((All 'Thêm')[0].Current.IsEnabled) $(Told 'Chỉ một chữ tiếng Việt, "
                                     "tối đa 10 chữ cái: không dấu cách, số hay dấu câu.')\""), 'False 1')
    check('words are added in order', u(SET + f"foreach($x in 'tbong','ROÉ','khum'){{ Put {box} $x; Press 'Thêm' }}; {listed}"), 'khum,roé,tbong')
    check('one twice', u(SET + f"Put {box} 'roé'; \"$((All 'Thêm')[0].Current.IsEnabled) $(Told '“roé” đã có trong danh sách.')\""), 'False 1')
    shot('chu-cua-toi')
    check('deleted, then undone', u(SET + f"Press 'Xoá “roé”'; $a={listed}; Press 'Hoàn tác'; \"$a $({listed})\""), 'khum,tbong khum,roé,tbong')
    into(box.strip("'"))
    u(SET + f"Put {box} ''; Set-Clipboard \"một`r`nhai\"")
    keys('CTRL+v')
    check('two pasted lines are refused', u(f"\"$((Pat {box} $V).Current.Value)$(Told 'Chỉ dán một chữ mỗi lần.')\""), '1')
    u(r'Set-Clipboard "zalo`r`n"')
    keys('CTRL+v', '\n')
    check('a word with its line break, by Enter', u(listed), 'khum,roé,tbong,zalo')
    u("Go 'Gõ chữ'; (Pat 'Xem chữ đã học' $I).Invoke(); Start-Sleep 2")
    print('    learned:', u("(Kind $C::Text | % { $_.Current.Name } | ? { $_ -match 'học|đọc' }) -join ' / '")[:200])
    shot('chu-da-hoc')
    check('forgetting all asks first', u(SET + "Press 'Quên hết…'; $a=Foc; Press 'Huỷ'; \"$a | $(Foc)\""), 'Huỷ [Button] | Quên hết… [Button]')


def quick():
    """Macros, chat abbreviations and the short typing settings."""
    kept = vm.u(CHAT + "if(Test-Path $F){ [Convert]::ToBase64String([IO.File]::ReadAllBytes($F)) }else{ 'none' }").strip()
    if kept != 'none':
        base64.b64decode(kept, validate=True)
    table = "((Get-ItemProperty $K\\Macros).Table -replace \"`t\",'=') -join '|'"
    add = SET + "function Add($k,$t,$b){ Put 'Chữ tắt' $k; Put 'Thay bằng' $t; Press $b } "
    try:
        vm.u(CHAT + 'Remove-Item $F -ea 0')
        reset()
        start()
        u("Go 'Gõ nhanh'")
        shot('go-nhanh')
        check('macros are added', u(add + f"Add 'vn' 'Việt Nam' 'Thêm'; Add 'hn' 'Hà Nội' 'Thêm'; {table}"), 'vn=Việt Nam|hn=Hà Nội')
        check('the same key replaces', u(add + f"Add 'VN' 'x' 'Thay'; $a={table}; Press 'Hoàn tác'; \"$a / $({table})\""),
              'VN=x|hn=Hà Nội / vn=Việt Nam|hn=Hà Nội')
        check('a bad key', u(SET + "Put 'Chữ tắt' 'h 2'; Put 'Thay bằng' 'x'; (All 'Thêm')[0].Current.IsEnabled; Put 'Chữ tắt' ''; Put 'Thay bằng' ''"), 'False')
        check('a line is changed', u(SET + f"Press 'Sửa gõ tắt hn'; $a=\"$(Foc) $((Pat 'Thay bằng' $V).Current.Value)\"; Put 'Chữ tắt' 'sg'; Put 'Thay bằng' 'Sài Gòn'; "
                                     f"Press 'Lưu'; \"$a | $({table}) | $(Foc)\""), 'Thay bằng [Edit] Hà Nội | vn=Việt Nam|sg=Sài Gòn | Chữ tắt [Edit]')
        check('search', u(SET + "Put 'Tìm gõ tắt' 'sài'; $a=\"$(Told 'Sửa gõ tắt sg') $(Told 'Sửa gõ tắt vn')\"; Put 'Tìm gõ tắt' ''; $a"), '1 0')
        check('deleted', u(SET + f"Press 'Xoá gõ tắt sg'; {table}"), 'vn=Việt Nam')
        check('chat opens and keeps', u(SET + CHAT + "Press 'Xem danh sách'; Press 'Để nguyên “ko”'; $a=[IO.File]::ReadAllText($F) -match \"(?m)^ko`t2\"; "
                                        "Press 'Bung lại “ko”'; \"$a $([IO.File]::ReadAllText($F) -match '(?m)^ko\\t')\""), 'True False')
        shot('go-nhanh-chat')
        for label, name in (('Âm cuối một phím', 'ShortFinals'), ('Phụ âm đầu một phím', 'ShortOnsets'), ('Hai dấu cách ra dấu chấm', 'DoubleSpaceToPeriod'),
                            ('Dùng gõ tắt', 'Macros'), ('Dùng cả khi gõ tiếng Anh', 'MacrosInEnglish'),
                            ('Bung chữ viết tắt khi chat', 'ChatShorthand')):
            check(f'switch {name}', u(SET + f"$a=Val {name}; (Pat '{label}' $T).Toggle(); $b=Val {name}; Press 'Hoàn tác'; \"$($b -ne $a) $((Val {name}) -eq $a)\""), 'True True')
        many = ''.join(f"m{chr(97 + i // 26)}{chr(97 + i % 26)}:chữ thay số {i}\r\n" for i in range(500)) + 'vn:Viet Nam\r\nbad line\r\n'
        vm.gput(DIR + r'\many.txt', many.encode())
        u("(Pat 'Nhập từ tệp…' $I).Invoke()")
        pick(DIR + r'\many.txt')
        check('a file is read', u(f"\"$(((Get-ItemProperty $K\\Macros).Table).Count) $(Told 'Tệp ghi khác ở: vn.')\""), '501 1')
        shot('go-nhanh-500')
        check("the file's text", u(SET + f"Press 'Dùng chữ của tệp'; (Get-ItemProperty $K\\Macros).Table[0] -replace \"`t\",'='"), 'vn=Viet Nam')
        print('    memory with 500 rows, MB:', u('$p.Refresh(); [math]::Round($p.PrivateMemorySize64/1MB,1)'))
    finally:
        vm.u(CHAT + ("Remove-Item $F -ea 0" if kept == 'none' else f"[IO.File]::WriteAllBytes($F,[Convert]::FromBase64String('{kept}'))"))


def scopes():
    """When each macro expands, on both pages. Needs a way to switch where Ngó Sen gets the English keys."""
    reset()
    start()
    only = SET + ("function Only($t){ (Pat 'Dùng khi' $E).Expand(); Start-Sleep -m 300; (Pat $t $S).Select(); Start-Sleep -m 300 } "
                  "function Now { (Pat 'Dùng khi' $V).Current.Value } $M=\"$K\\Macros\"; "
                  "function Held { $x=Get-ItemProperty $M; ((@($x.Table)+@($x.English)+@($x.Templates)+@('/')+@($x.VietnameseOnly) | ? { $_ }) "
                  "-replace \"`t\",'=' -replace \"`r?`n\",'~') -join '|' } "
                  "function Rows { (Kind $C::ListItem | % { $_.Current.Name }) -join ' | ' } ")
    u("Go 'Gõ nhanh'")
    check('each scope is kept', u(only + "foreach($x in @('vn','Việt Nam','Cả hai'),@('omw','On my way','Gõ tiếng Anh'),@('vs','với','Gõ tiếng Việt')){ "
                                  "Put 'Chữ tắt' $x[0]; Put 'Thay bằng' $x[1]; Only $x[2]; Press 'Thêm' }; \"$(Held) $(Now)\""),
          'vn=Việt Nam|vs=với|1=omw=On my way|/|vs Cả hai')
    check('the list tells the limited ones', u(only + 'Rows'), 'vn, Việt Nam | omw, On my way, Gõ tiếng Anh | vs, với, Gõ tiếng Việt')
    shot('pham-vi')
    check('a line opens with its scope', u(only + "Press 'Sửa gõ tắt omw'; $a=Now; Only 'Cả hai'; Press 'Lưu'; $b=Held; Press 'Hoàn tác'; \"$a / $b / $(Held)\""),
          'Gõ tiếng Anh / vn=Việt Nam|omw=On my way|vs=với|/|vs / vn=Việt Nam|vs=với|1=omw=On my way|/|vs')
    u(only + "Press 'Sửa gõ tắt omw'")
    shot('pham-vi-sua')
    u(only + "Press 'Huỷ'; (Pat 'Dùng khi' $E).Expand(); Start-Sleep -m 300")
    shot('pham-vi-chon')
    u("(Pat 'Dùng khi' $E).Collapse(); (Pat 'Soạn mẫu nhiều dòng…' $I).Invoke(); Start-Sleep -m 400")
    check('the other page saves it at once', u(only + "Press 'Mở gõ tắt vs'; $a=Now; Only 'Gõ tiếng Anh'; \"$a / $(Held)\""),
          'Gõ tiếng Việt / vn=Việt Nam|1=omw=On my way|2=vs=với|/')
    shot('pham-vi-mau')


def pick(path):
    """Gives a file dialog its path."""
    time.sleep(2)
    vm.u(f"Set-Clipboard '{path}'")
    keys('CTRL+v', '\n')
    time.sleep(1.5)


def apps():
    """Settings of one app: saved, told to the app while it is open, changed, undone and removed."""
    reset()
    # On Windows 11 Notepad opens its last window again beside this one, so no Notepad may be open before.
    if vm.u('@(Get-Process notepad -ea 0).Count').strip() != '0':
        raise SystemExit('close Notepad in the VM first')
    vm.u(f"Set-Content '{DIR}\\walk-apps.txt' ''; Start-Process notepad '{DIR}\\walk-apps.txt'; Start-Sleep 2")
    start()
    u("$x=Pat 'Gõ tiếng Việt' $T; if($x.Current.ToggleState -ne 'On'){$x.Toggle()}; Start-Sleep 2")
    # One word in Telex, one in VNI: each way of typing leaves its own text.
    given = 'vieejt vie65t '

    def typed():
        vm.u("[void](New-Object -ComObject WScript.Shell).AppActivate('walk-apps'); Start-Sleep -m 700")
        if vm.foreground().lower() != 'notepad':
            raise SystemExit(f'{vm.foreground()} is in front: no key sent')
        vm.key('CTRL', 'a')
        vm.key('BS')
        time.sleep(0.2)
        vm.type_(given)
        time.sleep(0.5)
        # Read from the file: Notepad's text box is another control on each Windows.
        vm.key('CTRL', 's')
        time.sleep(0.7)
        got = vm.u(f"'[' + [IO.File]::ReadAllText('{DIR}\\walk-apps.txt') + ']'")
        vm.u(FIND + '[void](New-Object -ComObject WScript.Shell).AppActivate($p.Id); Start-Sleep -m 500')
        front()
        return got.strip()[1:-1].strip()

    def choose(box, item):
        return f"(Pat '{box}' $E).Expand(); Start-Sleep -m 200; (Pat '{item}' $S).Select(); Start-Sleep -m 300; "
    rules = "((Get-ItemProperty $K -ea 0).AppRules -join '/').Replace([string][char]9,'|')"
    boxes = ("\"$((Pat 'Tiếng Việt' $V).Current.Value) / $((Pat 'Kiểu gõ' $V).Current.Value) / $((Pat 'Bảng mã' $V).Current.Value)\"")

    def row(name):
        """Opens or closes an app's row."""
        return f"(Pat '{name}' $E).Expand(); Start-Sleep -m 300; "
    check('typed as all apps', typed(), 'việt vie65t')
    u("Go 'Theo từng app'")
    shot('theo-ung-dung-trong')
    # Closed in the same call: an open list is what Windows then calls the program's main window.
    items = u("(Pat 'Thêm app…' $E).Expand(); Start-Sleep -m 300; (Kind $C::ListItem | % { $_.Current.Name }) -join ' / '; (Pat 'Thêm app…' $E).Collapse()")
    print('    open apps:', items)
    check('the open app is offered', 'Notepad (notepad.exe)' in items and items.endswith(' / Chọn tệp…'), True)
    check('added and open, with nothing saved', u(choose('Thêm app…', 'Notepad (notepad.exe)') + f"\"[$({rules})] $({boxes}) $(Foc)\""),
          '[] Như chung / Như chung / Như chung Tiếng Việt [ComboBox]')
    u(choose('Kiểu gõ', 'VNI') + 'Start-Sleep -m 500')
    check('saved at once', u(rules), 'notepad.exe||VNI||Notepad')
    shot('theo-ung-dung-da-them')
    check('the open app types with it', typed(), 'vieejt việt')
    u(choose('Kiểu gõ', 'Như chung') + choose('Bảng mã', 'TCVN3 (ABC)') + 'Start-Sleep -m 500')
    check('changed', u(rules), 'notepad.exe|||TCVN3 (ABC)|Notepad')
    check('the charset too', typed(), 'viÖt vie65t')
    u(choose('Tiếng Việt', 'Luôn tắt') + 'Start-Sleep -m 500')
    check('off keeps the rest', u(rules), 'notepad.exe|off||TCVN3 (ABC)|Notepad')
    check('and shows what the app gets', u(boxes), 'Luôn tắt / – / –')
    check('off locks the other two', u("\"$((All 'Kiểu gõ' | ? { $_.Current.ControlType -eq $C::ComboBox }).Current.IsEnabled) "
                                       "$((All 'Bảng mã' | ? { $_.Current.ControlType -eq $C::ComboBox }).Current.IsEnabled)\""), 'False False')
    shot('theo-ung-dung-tat')
    check('keys pass as typed', typed(), 'vieejt vie65t')
    check('on again as before', u(choose('Tiếng Việt', 'Như chung') + 'Start-Sleep -m 500; ' + boxes), 'Như chung / Như chung / TCVN3 (ABC)')
    check('nothing left is not kept', u(choose('Bảng mã', 'Như chung') + f"Start-Sleep -m 500; \"[$({rules})] $(@(All 'Notepad').Count)\""), '[] 1')
    u(choose('Kiểu gõ', 'VNI') + 'Start-Sleep -m 500')
    check('removed', u("(Pat 'Xoá cài đặt riêng' $I).Invoke(); Start-Sleep -m 500; \"[$(" + rules + ")] $(Foc)\""),
          '[] Thêm app… [Button]')
    check('back to all apps', typed(), 'việt vie65t')
    # Typing in the other app may outlast the message with its button.
    vm.u(r"Set-ItemProperty HKCU:\Software\NgoSen AppRules ([string[]]@(\"notepad.exe`toff`t`t`tNotepad\",\"winword.exe`t`tVNI`tTCVN3 (ABC)`tMicrosoft Word\",\"new.exe`t`tTelex + VNI`t`tMicrosoft Visual Studio Code\"))".replace('\\"', '"'))
    u("Go 'Gõ chữ'; Go 'Theo từng app'")
    shot('theo-ung-dung-ba-app')
    check('one row open at a time', u(row('Microsoft Visual Studio Code') + row('Microsoft Word') + "\"$((Pat 'Microsoft Visual Studio Code' $E).Current.ExpandCollapseState) "
                                      "$((Pat 'Microsoft Word' $E).Current.ExpandCollapseState) $(@(All 'Kiểu gõ' | ? { $_.Current.ControlType -eq $C::ComboBox }).Count)\""), 'Collapsed Expanded 1')
    shot('theo-ung-dung-mo-word')
    check('undo', u("(Pat 'Xoá cài đặt riêng' $I).Invoke(); Start-Sleep -m 500; $a=@((Get-ItemProperty $K).AppRules).Count; "
                    "(Pat 'Hoàn tác' $I).Invoke(); Start-Sleep -m 500; \"$a $(@((Get-ItemProperty $K).AppRules).Count)\""), '2 3')
    check('an app that is there opens', u(choose('Thêm app…', 'Notepad (notepad.exe): đã đặt riêng') + boxes), 'Luôn tắt / – / –')
    # By the keyboard alone: from the row above, open the list and leave it.
    u(row('Microsoft Word') + "$w.FindFirst('Descendants',(New-Object Windows.Automation.PropertyCondition($AE::NameProperty,'Thêm app…'))).SetFocus()")
    front()
    vm.key('TAB'); vm.key('TAB'); vm.key(' ')
    time.sleep(0.4)
    check('closed by the keyboard', u("\"$(Foc) $((Pat 'Microsoft Word' $E).Current.ExpandCollapseState)\""), 'Microsoft Word [Button] Collapsed')
    size = "$w.GetCurrentPattern([Windows.Automation.TransformPattern]::Pattern).Resize({},{}); Start-Sleep -m 300"
    u(row('Microsoft Word') + size.format(640, 480))
    shot('theo-ung-dung-nho')
    vm.u(r"Set-ItemProperty HKCU:\Software\NgoSen AppRules ([string[]](1..12 | % { \"app$_.exe`t`tVNI`t`tỨng dụng số $_ có cái tên rất là dài để xem nó bị cắt ở đâu trong một cửa sổ rộng bình thường\" }))".replace('\\"', '"'))
    u("Go 'Gõ chữ'; Go 'Theo từng app'; " + size.format(1000, 700))
    u(choose('Thêm app…', 'Notepad (notepad.exe)'))
    shot('theo-ung-dung-nhieu')
    vm.u('Get-Process notepad -ea 0 | Stop-Process -Force')


def convert():
    reset()
    start()
    u("Go 'Chuyển mã'")
    both = "\"$((Pat 'Từ bảng mã' $V).Current.Value) > $((Pat 'Sang bảng mã' $V).Current.Value)\""
    result = "(Text 'Kết quả')"
    check('the charsets', u(both), 'TCVN3 (ABC) > Unicode')
    check('nothing to copy yet', u("(All 'Chép kết quả')[0].Current.IsEnabled"), 'False')
    into('Chữ gốc')
    u("Set-Clipboard 'TiÕng ViÖt'")
    keys('CTRL+v')
    check('converted as it is written', u(f"\"$({result}) $(Told '10 ký tự.')\""), 'Tiếng Việt 1')
    check('in capitals', u("(Pat 'Chữ hoa, chữ thường' $E).Expand(); Start-Sleep -m 300; (Pat 'CHỮ HOA' $S).Select(); "
                           f"Start-Sleep -m 400; \"$(Val ConvertCase) $({result})\""), '1 TIẾNG VIỆT')
    check('without marks', u(SET + f"(Pat 'Bỏ dấu' $T).Toggle(); Start-Sleep -m 400; $a={result}; Press 'Hoàn tác'; \"$a $({result})\""),
          'TIENG VIET TIẾNG VIỆT')
    shot('chuyen-ma')
    check('copied', u(SET + "Press 'Chép kết quả'; Get-Clipboard"), 'TIẾNG VIỆT')
    check('swapped as one change', u(SET + f"Press 'Đảo chiều'; $a={both}; Press 'Hoàn tác'; \"$a / $({both})\""),
          'Unicode > TCVN3 (ABC) / TCVN3 (ABC) > Unicode')
    check('lines pasted from elsewhere', u(SET + "Set-Clipboard \"mét`nhai\"; Press 'Dán'; " + f"({result}) -replace \"[`r`n]+\",'+'"), 'MỘT+HAI')
    check('cleared', u(SET + f"Press 'Xoá'; \"[$({result})] $(Foc)\""), '[] Chữ gốc [Document]')
    into('Chữ gốc')
    u("Set-Clipboard \"mét`nhai`nba\"")
    keys('CTRL+v')
    check('and by the keyboard', u(f"({result}) -replace \"[`r`n]+\",'+'"), 'MỘT+HAI+BA')
    for item, value in (('Ctrl+Shift+F9', 'ctrl+shift+f9'), ('Không dùng', 'off')):
        check(f'key {value}', u(f"(Pat 'Phím chuyển mã' $E).Expand(); Start-Sleep -m 300; (Pat '{item}' $S).Select(); Start-Sleep -m 300; "
                                "Val ConvertHotkey"), value)


def backup():
    """A backup made, everything changed, and the backup restored; then undone."""
    reset(InputMethod='VNI', ModernStyle=0)
    vm.u(r"$k='HKCU:\Software\NgoSen'; New-Item $k\Macros -ea 0 | Out-Null; Set-ItemProperty $k\Macros Table ([string[]]@(('vn'+[char]9+'Việt Nam'),('g.h'+[char]9+'Git 😀'))) -Type MultiString; "
         "Set-ItemProperty $k DictionaryWords ([string[]]@('khum')) -Type MultiString")
    start()
    u("Go 'Sao lưu'")
    shot('sao-luu')
    def now():
        """The settings, read without the window's helpers."""
        return vm.u(r"$k=Get-ItemProperty HKCU:\Software\NgoSen; $o=foreach($n in 'InputMethod','ModernStyle','W2U'){ if($null -eq $k.$n){'unset'}else{$k.$n} }; "
                    r"$m=(Get-ItemProperty HKCU:\Software\NgoSen\Macros).Table; ($o -join ' ')+' '+$m.Count+' '+($k.DictionaryWords -join ',')").strip()

    def undone():
        vm.u(r"Set-ItemProperty HKCU:\Software\NgoSen InputMethod VIQR")
        u(SET + "Press 'Hoàn tác'")
        return now()

    change = (r"$K='HKCU:\Software\NgoSen'; Set-ItemProperty $K InputMethod Telex; Remove-ItemProperty $K ModernStyle; Set-ItemProperty $K W2U disabled; "
              "Set-ItemProperty $K\\Macros Table ([string[]]@('a'+[char]9+'b')) -Type MultiString; Remove-ItemProperty $K DictionaryWords; ")
    for name, tick in (('plain', ''), ('learned', "(Pat 'Kèm chữ đã học' $T).Toggle(); ")):
        file = DIR + rf'\{name}.json'
        u(f"Remove-Item '{file}' -ea 0; {tick}(Pat 'Sao lưu…' $I).Invoke()")
        pick(file)
        check(f'{name}: written', u(f"$j=[IO.File]::ReadAllText('{file}') | ConvertFrom-Json; $x=$j.windows; \"$($j.meta.app) $($x.settings.InputMethod) "
                                    "$($x.macros.Count) $($null -ne $x.learned) $(@(Get-ChildItem '" + DIR + "\\*.part').Count)\""),
              f'ngosen VNI 2 {bool(tick)} 0')
        vm.u(change)
        u("(Pat 'Khôi phục…' $I).Invoke()")
        pick(file)
        # The question comes only for a file that holds some.
        if tick and u(f"([IO.File]::ReadAllText('{file}') | ConvertFrom-Json).windows.learned.Length -gt 0") == 'True':
            check('the learned words are asked about', u(SET + "$a=Foc; Press 'Cả chữ đã học'; Start-Sleep 2; $a"), 'Huỷ [Button]')
        shot(f'khoi-phuc-{name}')
        check(f'{name}: restored', now(), 'VNI 0 unset 2 khum')
        time.sleep(6)
        check(f'{name}: the message stays', u("\"$(Told 'Hoàn tác') $(Told 'Đóng')\""), '1 1')
        check(f'{name}: a later change is kept by undo', undone(), 'VIQR unset disabled 1')
        vm.u(r"$K='HKCU:\Software\NgoSen'; Set-ItemProperty $K InputMethod VNI; Set-ItemProperty $K ModernStyle 0 -Type DWord; Remove-ItemProperty $K W2U; "
          "Set-ItemProperty $K\\Macros Table ([string[]]@(('a'+[char]9+'b'),('c'+[char]9+'d'))) -Type MultiString; Set-ItemProperty $K DictionaryWords ([string[]]@('khum')) -Type MultiString")
    vm.gput(DIR + r'\bad.json', b'{"windows":{"words":["a"')
    u("(Pat 'Khôi phục…' $I).Invoke()")
    pick(DIR + r'\bad.json')
    check('a damaged file changes nothing', u("Told 'Đây không phải tệp sao lưu của Ngó Sen, hoặc tệp đã hỏng. Chưa đổi gì.'") + ' ' + now(), '1 VNI 0 unset 2 khum')


INSTALLED = r"(Get-ChildItem ($env:ProgramFiles+'\NgoSen') -Recurse -Filter NgoSen.Settings.exe | Select -First 1).FullName"


def machine():
    reset()
    start()
    u("Go 'Kiểm tra máy'")
    time.sleep(1)
    shot('kiem-tra-may')
    print('    summary:', u("@($w.FindAll('Descendants',[Windows.Automation.Condition]::TrueCondition) | % { $_.Current.Name } | "
                            "? { $_ -match 'việc cần sửa|sẵn sàng|khởi động lại máy$' })[0]"))
    # Word for word what the window users have now says of the same machine.
    reports = []
    for exe, name in ((vm.u(INSTALLED).strip(), 'old'), (EXE, 'new')):
        code = vm.u(f"Remove-Item '{DIR}\\{name}.txt' -ea 0; (Start-Process '{exe}' -ArgumentList '--report','{DIR}\\{name}.txt' -PassThru -Wait).ExitCode").strip()
        text = vm.gget(DIR + f'\\{name}.txt').decode('utf-8-sig')
        open(f'{OUT}/report-{name}.txt', 'w', encoding='utf8').write(text)
        reports.append((code, text.splitlines()))
    check('the report is the same', reports[1], reports[0])
    check('and whole', (reports[0][0], len(reports[0][1]) > 30), ('0', True))
    check('copied', u(SET + "Press 'Chép thông tin máy'; (Get-Clipboard)[0] -match '^Ngó Sen for Windows [0-9.]+ \\(build'"), 'True')
    log = r"($env:LOCALAPPDATA+'\NgoSen\ime.log')"
    # Turning the log on starts all of them afresh, the Store apps' own too.
    logs = r"Get-ChildItem ($env:LOCALAPPDATA+'\NgoSen'),($env:LOCALAPPDATA+'\Packages\*\LocalCache\Local\NgoSen'),($env:LOCALAPPDATA+'\Packages\*\LocalState\NgoSen') -File -ea 0 | ? { $_.Name -in 'ime.log','ime.old.log' }"
    kept = DIR + r'\logs'
    vm.u(f"Remove-Item '{kept}' -Recurse -ea 0; [void](mkdir '{kept}'); $n=0; $l=@({logs} | % {{ Copy-Item $_.FullName '{kept}\\'$n; $_.FullName; $n++ }}); "
         f"[IO.File]::WriteAllLines('{kept}\\names',[string[]]$l)".replace("'" + kept + "\\'$n", f"('{kept}\\'+$n)"))
    try:
        check('the log switch', u(f"(Pat 'Ghi nhật ký' $T).Toggle(); Start-Sleep -m 500; $a=\"$(Val Log) $(Test-Path {log})\"; "
                                  "(Pat 'Ghi nhật ký' $T).Toggle(); Start-Sleep -m 300; \"$a $(Val Log)\""), '2 True 0')
    finally:
        vm.u(f"$n=0; foreach($f in [IO.File]::ReadAllLines('{kept}\\names')){{ Copy-Item ('{kept}\\'+$n) $f -Force; $n++ }}")


def about():
    was = vm.u(r"(Get-ItemProperty HKCU:\Software\NgoSen -ea 0).UpdateLatest").strip()
    reset()
    vm.u(r"Set-ItemProperty HKCU:\Software\NgoSen UpdateLatest 99.0.0")
    start()
    u("Go 'Giới thiệu'")
    shot('gioi-thieu')
    check('a newer release', u("\"$(Told 'Đã có Ngó Sen 99.0.0') $(Told 'Tải về')\""), '1 1')
    check('not while the check is off', u("(Pat 'Báo khi có bản mới' $T).Toggle(); Start-Sleep -m 400; \"$(Val UpdateCheck) $(Told 'Tải về')\""), '0 0')
    print('    version:', u("(Kind $C::Text | % { $_.Current.Name } | ? { $_ -match '^Phiên bản' }) -join ' / '"))
    vm.u(r"Set-ItemProperty HKCU:\Software\NgoSen UpdateLatest '" + was + "'" if was else r"Remove-ItemProperty HKCU:\Software\NgoSen UpdateLatest")


def keyboard():
    reset(FixTypos=1)
    start()
    front()
    # The window opens on the page's own item.
    seen = [u('Foc')]
    for _ in range(10):
        keys('TAB')
        seen.append(u('Foc'))
    check('tab order', ' > '.join(seen), ' > '.join([
        'Gõ chữ [TabItem]', 'Gõ tiếng Việt [Button]', 'Kiểu gõ [ComboBox]', 'Phím chuyển Anh/Việt [ComboBox]',
        'Cách chuyển Anh/Việt [ComboBox]', 'Khởi động cùng Windows [Button]',
        'Sửa lỗi trượt phím [Button]',
        'Xem chữ đã học [Button]', 'Học từ chữ bạn gõ [Button]', 'Gõ thử [Edit]', 'Gõ chữ [TabItem]']))
    shot('focus')
    keys('TAB', 'TAB', ' ')
    check('space opens a choice', u('Foc'), 'Telex [ListItem]')
    keys('DOWN', 'DOWN', 'ESC')
    check('escape keeps the old one', u('Val InputMethod'), 'unset')
    keys(' ', 'DOWN', '\n')
    check('enter picks', u("\"$(Val InputMethod) $(Foc)\""), 'VNI Kiểu gõ [ComboBox]')
    keys('CTRL+z')
    check('ctrl+z puts it back', u('Val InputMethod'), 'unset')
    # Past the two boxes that change Windows' keys and list, and the start switch.
    keys('TAB', 'TAB', 'TAB', 'TAB', ' ')
    check('space turns a switch', u('Val FixTypos'), '0')
    keys('TAB', '\n')
    check('enter opens the list', u('Foc'), 'Quay lại [Button]')
    keys('ESC')
    check('escape goes back', u('Foc'), 'Xem chữ đã học [Button]')


def typing():
    reset()
    start()
    front()

    def field():
        x, y = u("(Pat 'Gõ thử' $V).SetValue(''); $r=(All 'Gõ thử' | ? { $_.Current.ControlType -eq $C::Edit })[0]"
                 ".Current.BoundingRectangle; \"$([int]($r.X+$r.Width/2)) $([int]($r.Y+$r.Height/2))\"").split()
        width, height = screen()
        vm.click(int(x) / width, int(y) / height)
        time.sleep(0.4)
        in_front()

    def text():
        time.sleep(0.5)
        return u("(Pat 'Gõ thử' $V).Current.Value")
    check('the switch turns Vietnamese on', u("$x=Pat 'Gõ tiếng Việt' $T; if($x.Current.ToggleState -ne 'On'){$x.Toggle()}; "
                                              "Start-Sleep 2; (Pat 'Gõ tiếng Việt' $T).Current.ToggleState"), 'On')
    field()
    vm.type_('tieengs vieetj gox thuwr')
    check('typed', text(), 'tiếng việt gõ thử')
    for name, page in (('Gõ thử', 'Gõ chữ'), ('Thay bằng', 'Gõ nhanh'), ('Chữ gốc', 'Chuyển mã')):
        u(f"Go '{page}'")
        read = f"(Text '{name}')" if name == 'Chữ gốc' else f"(Pat '{name}' $V).Current.Value"
        for given, want in SENTENCES + ENGLISH_SENTENCES:
            into(name)
            in_front()
            vm.key('CTRL', 'a')
            vm.key('BS')
            time.sleep(0.2)
            vm.press(given, 0.06)
            time.sleep(0.5)
            check(f'{name}: {want}', vm.u(READ + 'Write-Output "[$(' + read + ')]"').strip()[1:-1], want)
    # Left in the middle of a word, for another app and back.
    u("Go 'Gõ chữ'")
    into('Gõ thử')
    vm.key('CTRL', 'a')
    vm.key('BS')
    vm.type_('nguwow')
    vm.u("$n=Start-Process charmap -PassThru; Start-Sleep 2; Stop-Process $n; Start-Sleep -m 500; " + FIND + "[void](New-Object -ComObject WScript.Shell).AppActivate($p.Id); Start-Sleep 1")
    check('kept when leaving mid-word', text(), 'ngươ')
    check('the focus is back in the field', u('Foc'), 'Gõ thử [Edit]')
    in_front()
    vm.type_(' nhes')
    check('and typing goes on', text(), 'ngươ nhé')
    u("(Pat 'Kiểu gõ' $E).Expand(); Start-Sleep -m 300; (Pat 'VNI' $S).Select()")
    field()
    vm.type_('vie65t')
    check('a new input method at once', text(), 'việt')
    check('off again', u("(Pat 'Gõ tiếng Việt' $T).Toggle(); Start-Sleep 2; (Pat 'Gõ tiếng Việt' $T).Current.ToggleState"), 'Off')
    field()
    vm.type_('vie65t')
    check('typed in English', text(), 'vie65t')


def tray():
    """The tray menu's commands while the window is open."""
    reset()
    start()
    run = f"$c=Start-Process '{EXE}' -ArgumentList $a -PassThru -Wait; Start-Sleep -m 700; "
    check('--menu-set', u("$a='--menu-set','InputMethod','VNI'; " + run +
                          "\"$($c.ExitCode) $(Val InputMethod) $((Pat 'Kiểu gõ' $V).Current.Value)\""), '0 VNI VNI')
    check('--menu-toggle twice', u("$a='--menu-toggle','Macros'; " + run + "$b=Val Macros; " + run + "\"$b $(Val Macros)\""), '0 1')
    check('--menu-toggle Capitals', u("$a='--menu-toggle','Capitals'; " + run + 'Val AutoCapitalizeAfterPunctuation'), '1')
    check('the old menu', u("$a='--menu-toggle','CapitalizeStartOfText'; " + run +
                            "\"$(Val CapitalizeStartOfText) $(Val AutoCapitalizeAfterPunctuation)\""), '1 1')
    check('--set refuses', u(f"$a='--set','InputMethod','Nonsense','{DIR}\\r.txt'; " + run +
                             f"\"$($c.ExitCode) $((Get-Content '{DIR}\\r.txt').Substring(0,7))\""), '1 failed:')
    def private():
        """The macro key's lines, and whether only the user, Windows and administrators may read it."""
        sddl = vm.u(r"(Get-Acl HKCU:\Software\NgoSen\Macros).Sddl").strip()
        owner = sddl[2:sddl.index('G:')]
        flags, _, aces = sddl[sddl.index('D:') + 2:].partition('(')
        who = sorted(a.rstrip(')').split(';')[5].replace(owner, 'me') for a in aces.split('('))
        return 'P' in flags, who, vm.u("(Get-ItemProperty HKCU:\\Software\\NgoSen\\Macros).Table -join '/'").strip()

    lines = f"[IO.File]::WriteAllText('{DIR}\\m.txt', \"vn`tViệt Nam`r`n->`t→\"); $a='--set-macros','{DIR}\\m.txt'; "
    want = (True, ['BA', 'SY', 'me'], 'vn\tViệt Nam/->\t→')
    vm.u("Remove-Item HKCU:\\Software\\NgoSen\\Macros -Recurse -ea 0; " + lines + run)
    check('a new macro key is private', private(), want)
    vm.u("Remove-Item HKCU:\\Software\\NgoSen\\Macros -Recurse; [void](New-Item HKCU:\\Software\\NgoSen\\Macros); " + lines + run)
    check('an open one is closed', private(), want)
    check('a second start with --check', u("$a='--check'; " + run + "$n=@(Get-Process NgoSen.Settings | ? Path -eq $p.Path).Count; "
                                           "\"$n $((Pat 'Kiểm tra máy' $S).Current.IsSelected)\""), '1 True')


def look():
    """The theme changing while the window is open."""
    key = r'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
    tell = ('Add-Type \'using System;using System.Runtime.InteropServices;public class Tell{[DllImport("user32.dll",'
            'CharSet=CharSet.Unicode)]static extern IntPtr SendMessageTimeout(IntPtr h,uint m,IntPtr w,string l,uint f,uint t,'
            'out IntPtr r);public static void All(){IntPtr r;SendMessageTimeout((IntPtr)0xffff,0x1A,IntPtr.Zero,'
            '"ImmersiveColorSet",2,2000,out r);}}\'; [Tell]::All()')
    was = vm.u(f"(Get-ItemProperty '{key}').AppsUseLightTheme").strip()
    start()
    try:
        for name, value in (('light', 1), ('dark', 0)):
            vm.u(f"Set-ItemProperty '{key}' AppsUseLightTheme {value}; {tell}")
            time.sleep(1)
            u("Go 'Gõ chữ'")
            shot(f'{name}-go-chu')
            u("Go 'Nâng cao'")
            shot(f'{name}-nang-cao')
            u("(Pat 'Biểu tượng trên thanh tác vụ' $E).Expand(); Start-Sleep -m 300")
            shot(f'{name}-choice')
            u("(Pat 'Biểu tượng trên thanh tác vụ' $E).Collapse()")
    finally:
        vm.u(f"Set-ItemProperty '{key}' AppsUseLightTheme {was}; {tell}")


PARTS = {'tree': tree, 'save': save, 'words': words, 'quick': quick, 'scopes': scopes, 'apps': apps, 'convert': convert, 'backup': backup, 'machine': machine, 'about': about,
         'keys': keyboard, 'type': typing, 'tray': tray, 'look': look}


def put():
    """Brings the program into the VM."""
    os.makedirs(OUT, exist_ok=True)
    if vm.u('1+1', 6) != '2':
        vm.start_agent()
    vm.u(f"mkdir '{DIR}' -Force | Out-Null")
    if vm.u(f"(Get-Item '{EXE}' -ea 0).Length").strip() != str(os.path.getsize(LOCAL)):
        vm.gput(EXE, open(LOCAL, 'rb').read())


def main():
    put()
    # Any other settings window would answer for this one.
    if vm.u('@(Get-Process NgoSen.Settings -ea 0).Count').strip() != '0':
        raise SystemExit('a settings window is open: close it first')
    rules = keep()
    try:
        for name in sys.argv[3:] or [p for p in PARTS if p != 'look']:
            print(f'== {name}', flush=True)
            reset()
            PARTS[name]()
            stop()
    finally:
        stop()
        put_back(rules)
    print(f'{len(failed)} failed', *failed)
    return bool(failed)


if __name__ == '__main__':
    sys.exit(main())

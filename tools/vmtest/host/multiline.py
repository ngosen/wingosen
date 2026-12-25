"""What each app does with a macro text of several lines, by the way it is
sent. Needs a build whose macro texts may hold line feeds.

  python3 tools/vmtest/host/multiline.py --apps notepad,word,zalo

Ways, each on an emptied field:
  host   control: the host types "ab", Shift+Enter twice, "cd". Shows how
         the app's copied text reports one empty line.
  paste  the text put on the clipboard, then Ctrl+V.
  shift  the text as injected Unicode keys, each line break as Shift+Enter.
  raw    the text as injected Unicode keys, line feeds included (editors only:
         a chat app may send the message).
  ime    the macro key typed with the input method on, then Space.

After each: the field's text, then Ctrl+Z up to four times with the text
after each. Signed-in chat apps are typed in only in the chat with yourself.
"""
import argparse
import base64
import json
import sys
import time

import apps
import ime
import runlog
import vm
from vm import key, type_, u

KEY = 'mtn'
TEXT = '\n\n'.join([
    'Dạ em chào anh/chị 👋 Em là Lan bên cửa hàng Ngó Sen. Cảm ơn anh/chị đã quan tâm tới sản phẩm bên em.',
    'Hiện bên em đang có chương trình ưu đãi tháng 12: giảm 10% cho đơn đầu tiên, miễn phí giao hàng nội thành, '
    'đổi trả trong 7 ngày nếu sản phẩm lỗi. 🎁',
    'Anh/chị cho em xin số điện thoại và địa chỉ nhận hàng để em lên đơn nhé. Bên em giao trong 1-2 ngày, '
    'nhận hàng kiểm tra rồi mới thanh toán, có hoá đơn đầy đủ.',
    'Cần hỗ trợ thêm anh/chị cứ nhắn em ạ, em trả lời từ 8 giờ sáng tới 9 giờ tối mỗi ngày. '
    'Chúc anh/chị một ngày tốt lành! 🌸',
])
CONTROL = 'ab\n\ncd'
LOG = r'$env:LOCALAPPDATA\NgoSen\ime.log'

_SEND = r'''if(-not('MlSend' -as [type])){Add-Type 'using System;using System.Runtime.InteropServices;
public class MlSend{
[StructLayout(LayoutKind.Sequential)]public struct KI{public ushort vk;public ushort scan;public uint flags;public uint time;public IntPtr extra;}
[StructLayout(LayoutKind.Explicit,Size=40)]public struct INPUT{[FieldOffset(0)]public uint type;[FieldOffset(8)]public KI ki;}
[DllImport("user32.dll")]public static extern uint SendInput(uint n,INPUT[] i,int size);
static INPUT K(ushort vk,ushort scan,uint flags){INPUT i=new INPUT();i.type=1;i.ki.vk=vk;i.ki.scan=scan;i.ki.flags=flags;return i;}
public static string Send(string text,bool shift){
 var l=new System.Collections.Generic.List<INPUT>();
 foreach(char c in text){
  if(c==(char)10 && shift){l.Add(K(0x10,0,0));l.Add(K(0x0D,0,0));l.Add(K(0x0D,0,2));l.Add(K(0x10,0,2));}
  else{l.Add(K(0,c,4));l.Add(K(0,c,6));}}
 var a=l.ToArray();uint n=SendInput((uint)a.Length,a,Marshal.SizeOf(typeof(INPUT)));return n+"/"+a.Length;}}'}
'''


# A stand-in for a web chat box: a contenteditable that takes Enter as "send"
# (Shift+Enter breaks the line), as Messenger and Zalo do. The window title
# counts the sends, so a way that presses Enter shows without a real chat.
CHAT_PAGE = (b'<!doctype html><meta charset="utf-8"><title>sent:0</title>'
             b'<div id="t" contenteditable style="width:90vw;height:60vh;font:20px Arial;border:1px solid;'
             b'white-space:pre-wrap;overflow:auto"></div><script>let n=0,t=document.getElementById("t");'
             b't.addEventListener("keydown",e=>{if(e.key==="Enter"&&!e.shiftKey&&!e.isComposing){e.preventDefault();n++;'
             b'document.title="sent:"+n+" len:"+t.innerText.length;t.innerHTML="";}});t.focus()</script>')
apps.APPS['webchat'] = apps.App(
    'webchat', 'chrome', r"Start-Process 'C:\Program Files\Google\Chrome\Application\chrome.exe' "
    r"'--no-first-run --no-default-browser-check --start-maximized file:///C:/t/chat.html'", 12,
    setup=lambda: vm.gput(r'C:\t\chat.html', CHAT_PAGE))


def title(app):
    return u('(Get-Process %s -ea 0 | ?{$_.MainWindowTitle} | Select -First 1).MainWindowTitle' % app.proc).strip()


def b64(text):
    return base64.b64encode(text.encode('utf-8')).decode()


def inject(text, shift):
    return u(_SEND + "[MlSend]::Send([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('%s')), $%s)"
             % (b64(text), 'true' if shift else 'false')).strip()


def set_clipboard(text):
    return u("Set-Clipboard ([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('%s'))); 'set'"
             % b64(text.replace('\n', '\r\n'))).strip()


def shift_enter():
    # Not through vm.key: its guard refuses Enter in a chat app. Shift goes
    # down well before Enter and up well after.
    vm._key_event('SHIFT', True)
    time.sleep(0.12)
    vm._key_event('\n', True)
    time.sleep(0.05)
    vm._key_event('\n', False)
    time.sleep(0.12)
    vm._key_event('SHIFT', False)
    time.sleep(0.15)


def settle(limit=40):
    """Seconds until the screen stops changing for 2 s (injected keys reach
    Notepad at about 100 characters a second): reading sooner would select
    and copy while the text is still coming."""
    import hashlib
    import tempfile
    start = time.time()
    last, since = None, time.time()
    with tempfile.TemporaryDirectory() as d:
        while time.time() - start < limit:
            vm.shot(f'{d}/s.ppm')
            now = hashlib.sha1(open(f'{d}/s.ppm', 'rb').read()).hexdigest()
            if now != last:
                last, since = now, time.time()
            elif time.time() - since >= 2:
                return round(since - start, 1)
            time.sleep(0.3)
    return None


def read(app):
    got = apps.read(app)
    return '' if got in ('NOCOPY', 'TIMEOUT') else got


def norm(text):
    return text.replace('\r\n', '\n').replace('\r', '\n').replace('\v', '\n').replace('\u2028', '\n').replace('\xa0', ' ')


def score(got, want):
    g, w = norm(got).strip(), norm(want).strip()
    first = next((i for i, (a, b) in enumerate(zip(g, w)) if a != b), min(len(g), len(w)))
    return {'same': g == w, 'same_no_case': g.lower() == w.lower(), 'chars': len(g), 'want_chars': len(w),
            'breaks': g.count('\n'), 'want_breaks': w.count('\n'),
            'same_but_breaks': ' '.join(g.split()) == ' '.join(w.split()),
            'first_diff': None if g == w else first}


def undo_steps(app):
    """The field after each Ctrl+Z, until it is empty or stops changing."""
    out = []
    last = None
    for _ in range(4):
        key('CTRL', 'z')
        time.sleep(0.6)
        now = read(app)
        out.append(now)
        if not now or now == last:
            break
        last = now
    return out


def log_size():
    try:
        return int(u(f"if(Test-Path {LOG}){{(Get-Item {LOG}).Length}}else{{0}}").strip())
    except ValueError:
        return 0


def log_since(offset):
    return u(f"if(Test-Path {LOG}){{ $f=[IO.File]::Open(\"{LOG}\",'Open','Read','ReadWrite'); [void]$f.Seek({offset},'Begin'); "
             f"$r=New-Object IO.StreamReader($f); $r.ReadToEnd(); $f.Close() }}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--apps', required=True)
    ap.add_argument('--ways', default='host,paste,shift,raw,ime')
    ap.add_argument('--label', default='')
    a = ap.parse_args()
    ways = a.ways.split(',')
    ime.settings(Log=2)
    vm.caret_blink(False)
    if not ime.set_macro_table([f'{KEY}\t{TEXT}']):
        raise SystemExit('macro table not written')
    run = runlog.new_run('multiline-macro-windows', 'measure' + (f'-{a.label}' if a.label else ''),
                         {'text_chars': len(TEXT), 'text': TEXT, 'ways': ways, 'dll': ime.installed_dll()})
    lines = []
    status = 0
    with open(run / 'results.jsonl', 'w') as out:
        for name in a.apps.split(','):
            app = None
            try:
                app = apps.ready(name)
                for way in ways:
                    if way == 'raw' and app.signed_in:
                        continue
                    state = 'wingosen' if way == 'ime' else 'plain'
                    ime.ensure(app, state)
                    apps.clear(app)
                    want = CONTROL if way == 'host' else TEXT
                    sent = ''
                    at = log_size()
                    if way == 'host':
                        type_('ab')
                        shift_enter()
                        shift_enter()
                        type_('cd')
                    elif way == 'paste':
                        sent = set_clipboard(TEXT)
                        key('CTRL', 'v')
                    elif way == 'shift':
                        sent = inject(TEXT, True)
                    elif way == 'raw':
                        sent = inject(TEXT, False)
                    elif way == 'ime':
                        type_(KEY, 0.08)
                        key(' ')
                    settled = settle()
                    shown = '' if app.signed_in else title(app)
                    got = read(app)
                    undo = undo_steps(app) if way != 'host' else []
                    row = {'app': name, 'way': way, 'sent': sent, 'settle_s': settled, 'title': shown, 'got': got, **score(got, want),
                           'undo': undo, 'undo_steps_to_empty': next((i + 1 for i, t in enumerate(undo) if not t.strip()), None)}
                    if way == 'ime':
                        (run / f'{name}-ime.log').write_text(log_since(at))
                    out.write(json.dumps(row, ensure_ascii=False) + '\n')
                    out.flush()
                    line = (f"{name:10} {way:5} same={row['same']} chars={row['chars']}/{row['want_chars']} "
                            f"breaks={row['breaks']}/{row['want_breaks']} words_same={row['same_but_breaks']} "
                            f"undo_to_empty={row['undo_steps_to_empty']} settle={settled}s sent={sent} title={shown[:24]!r}")
                    print(line, flush=True)
                    lines.append(line)
                    apps.clear(app)
            except Exception as e:  # noqa: BLE001
                line = f'{name:10} ERROR {type(e).__name__}: {e}'
                print(line, flush=True)
                lines.append(line)
                status = 2
            finally:
                if app is not None:
                    try:
                        left = apps.close(app)
                        if left:
                            lines.append(f'{name:10} {left}')
                    except Exception as e:  # noqa: BLE001
                        lines.append(f'{name} not closed: {e}')
                else:
                    try:
                        apps.kill_all()
                    except Exception as e:  # noqa: BLE001
                        lines.append(f'kill_all: {e}')
    runlog.finish(run, '\n'.join(lines) + '\n', status)
    print(run)
    return status


if __name__ == '__main__':
    sys.exit(main())

"""The macro paste prototype: text, clipboard given back, keys typed on, slow readers.

  python3 tools/vmtest/host/paste_proto.py --apps notepad,webchat

Cases: plain (text on the clipboard before), image (a picture before), fast
(the key, Space and "abc " as one burst), and for the slow apps a control that
gives the clipboard back 500 ms after Ctrl+V, which must paste the old copy.
"""
import argparse
import json
import sys
import time

import apps
import ime
import multiline as m
import runlog
import vm
from vm import key, type_, u

MARK = 'OLD-COPY-7431'
SLOW = r'''
import sys, tkinter as tk
delay = int(sys.argv[1])
root = tk.Tk(); root.title('slow'); root.state('zoomed')
t = tk.Text(root, font=('Segoe UI', 14)); t.pack(fill='both', expand=True); t.focus_force()
def paste(e):
    def later():
        try: t.insert('insert', root.clipboard_get())
        except tk.TclError as x: t.insert('insert', 'NOPASTE')
    root.after(delay, later); return 'break'
def every(e): t.tag_add('sel', '1.0', 'end-1c'); return 'break'
t.bind('<<Paste>>', paste); t.bind('<Control-a>', every)
root.mainloop()
'''
apps.ALL_PROCS += ',pythonw'
for ms in (1500, 4000):
    apps.APPS[f'slow{ms}'] = apps.App(
        f'slow{ms}', 'pythonw', r"$p=(Get-ChildItem 'C:\Program Files\Python314\pythonw.exe',"
        r'"$env:LOCALAPPDATA\Programs\Python\Python314\pythonw.exe" -ea 0 | Select -First 1).FullName; '
        rf"Start-Process $p 'C:\t\slow.py {ms}'", 4, setup=lambda: vm.gput(r'C:\t\slow.py', SLOW.encode()))
FORMS = 'Add-Type -AssemblyName System.Windows.Forms,System.Drawing; '
PICTURE = FORMS + ("$b=New-Object Drawing.Bitmap 64,48; $b.SetPixel(5,7,[Drawing.Color]::FromArgb(255,12,200,99)); "
                   "[Windows.Forms.Clipboard]::SetImage($b); 'set'")
STATE = FORMS + ("if([Windows.Forms.Clipboard]::ContainsImage()){$i=[Drawing.Bitmap][Windows.Forms.Clipboard]::GetImage(); "
                 "'image '+$i.Width+'x'+$i.Height+' '+$i.GetPixel(5,7).G}else{'text '+[Windows.Forms.Clipboard]::GetText()}")


def one(app, case):
    slow = int(app.name[4:]) if app.name.startswith('slow') else 0
    apps.clear(app)
    before = PICTURE if case == 'image' else f"Set-Clipboard '{MARK}'; 'set'"
    held = 'image 64x48 200' if case == 'image' else f'text {MARK}'
    # A copy the app still owes (undo steps) may land after the first write.
    for _ in range(3):
        u(before)
        time.sleep(1)
        if u(STATE).strip() == held:
            break
    else:
        raise RuntimeError('clipboard not set')
    at = m.log_size()
    if case == 'control':
        m.set_clipboard(m.TEXT)
        key('CTRL', 'v')
        time.sleep(0.5)
        u(f"Set-Clipboard '{MARK}'")
    elif case == 'fast':
        vm.roll(m.KEY + ' abc ', 8, 12)
    else:
        type_(m.KEY, 0.08)
        key(' ')
    time.sleep(slow / 1000 + 1.5)
    settled = m.settle(15)
    # Read before the field is: that copies.
    clip = u(STATE).strip()
    got = m.read(app)
    want = m.TEXT + ('abc ' if case == 'fast' else '')
    kept = clip == held
    undo = m.undo_steps(app) if case == 'plain' else []
    log = [line.split('] ', 1)[-1] for line in m.log_since(at).splitlines() if 'paste macro' in line]
    return {'app': app.name, 'case': case, **m.score(got, want), 'leaked': MARK in got, 'clip_back': kept, 'clip': clip[:60],
            'settle_s': settled, 'undo': [len(t) for t in undo], 'got': got, 'log': log}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--apps', required=True)
    ap.add_argument('--cases', default='plain,image,fast')
    ap.add_argument('--repeat', type=int, default=1)
    a = ap.parse_args()
    ime.settings(Log=2)
    vm.caret_blink(False)
    if not ime.set_macro_table([f'{m.KEY}\t{m.TEXT}']):
        raise SystemExit('macro table not written')
    run = runlog.new_run('paste-prototype', a.apps.replace(',', '-')[:40], {'text_chars': len(m.TEXT)})
    lines, status = [], 0
    with open(run / 'results.jsonl', 'w') as out:
        for name in a.apps.split(','):
            app = None
            try:
                app = apps.ready(name)
                ime.ensure(app, 'wingosen')
                for case in a.cases.split(',') * a.repeat:
                    r = one(app, case)
                    out.write(json.dumps(r, ensure_ascii=False) + '\n')
                    out.flush()
                    line = (f"{name:9} {case:7} same={r['same']} chars={r['chars']}/{r['want_chars']} breaks={r['breaks']}/{r['want_breaks']} "
                            f"leaked={r['leaked']} clip_back={r['clip_back']} undo={r['undo']} | {'; '.join(r['log'])}")
                    print(line, flush=True)
                    lines.append(line)
            except Exception as e:  # noqa: BLE001
                status = 2
                lines.append(f'{name:9} ERROR {type(e).__name__}: {e}')
                print(lines[-1], flush=True)
            finally:
                apps.close(app) if app else apps.kill_all()
    runlog.finish(run, '\n'.join(lines) + '\n', status)
    print(run)
    return status


if __name__ == '__main__':
    sys.exit(main())

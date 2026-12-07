"""Drive the Windows test VM: hardware-like keys through libvirt, files through
the QEMU guest agent, and PowerShell in the signed-in user's session through a
small agent started as a scheduled task.

Environment: WINGOSEN_VM (libvirt domain, default win11), WINGOSEN_VM_USER
(Windows account that is signed in, default pibi).
"""
import base64
import json
import os
import subprocess
import time

import libvirt
import libvirt_qemu

libvirt.registerErrorHandler(lambda ctx, err: None, None)

DOMAIN = os.environ.get('WINGOSEN_VM', 'win11')
VM_USER = os.environ.get('WINGOSEN_VM_USER', 'pibi')
_conn = libvirt.open('qemu:///system')
dom = _conn.lookupByName(DOMAIN)

# Linux key codes, as libvirt's sendKey takes them.
K = {' ': 57, '\n': 28, 'BS': 14, 'TAB': 15, 'ESC': 1, 'LEFT': 105, 'RIGHT': 106, 'UP': 103,
     'DOWN': 108, 'END': 107, 'HOME': 102, 'CTRL': 29, 'SHIFT': 42, 'ALT': 56, 'WIN': 125,
     'DEL': 111, '.': 52, ',': 51, '/': 53, '-': 12, '=': 13, ';': 39, "'": 40, 'GRAVE': 41}
for _row, _first in (('1234567890', 2), ('qwertyuiop', 16), ('asdfghjkl', 30), ('zxcvbnm', 44)):
    for _i, _ch in enumerate(_row):
        K[_ch] = _first + _i

# Windows virtual-key codes for the same keys, to find them in the probe's record.
VK = {' ': 0x20, 'BS': 0x08, '\n': 0x0D, 'ESC': 0x1B, '.': 0xBE, ',': 0xBC}
for _ch in 'abcdefghijklmnopqrstuvwxyz':
    VK[_ch] = ord(_ch.upper())
for _ch in '0123456789':
    VK[_ch] = ord(_ch)


def key(*names, hold=15):
    """Press keys together, as one chord, for `hold` ms."""
    dom.sendKey(libvirt.VIR_KEYCODE_SET_LINUX, hold, [K[n] for n in names], len(names), 0)


def type_(text, gap=0.06):
    for ch in text:
        if ch.isupper():
            key('SHIFT', ch.lower(), hold=40)
            time.sleep(0.06)
        elif ch == ':':
            key('SHIFT', ';')
        else:
            key(ch)
        time.sleep(gap)


def press(keys, gap=0.06):
    """Type a mix of text and named keys: ['vieetj', 'BS', 't']."""
    if isinstance(keys, str):
        keys = [keys]
    for k in keys:
        if len(k) > 1 and k in K:
            key(k)
            time.sleep(gap)
        else:
            type_(k, gap)


def roll_events(keys, flight, dwell):
    """Key events (ms, code, down) for typing that overlaps: a key goes down
    every `flight` ms and stays down `dwell` ms, so with dwell > flight the
    next key goes down before the last one comes up, as in fast typing. A key
    comes up before it goes down again; Shift is held around a capital."""
    if isinstance(keys, str):
        keys = [keys]
    names = [k for part in keys for k in ([part] if len(part) > 1 and part in K else part)]
    downs = []
    for i, name in enumerate(names):
        code = K[name.lower()] if len(name) == 1 else K[name]
        # QEMU's key numbers match Linux key codes only below the extended keys.
        if code > 83:
            raise ValueError(f'roll cannot send {name!r}')
        downs.append((i * flight, code, len(name) == 1 and name.isupper()))
    events = []
    for i, (t, code, shift) in enumerate(downs):
        up = t + dwell
        for t2, code2, _ in downs[i + 1:]:
            if code2 == code:
                up = min(up, t2 - min(3, flight / 2))
                break
        if shift:
            events += [(t - 0.5, K['SHIFT'], True), (t + 0.5, K['SHIFT'], False)]
        events += [(t, code, True), (up, code, False)]
    return sorted(events, key=lambda e: e[0])


def roll(keys, flight, dwell):
    """Type like `press`, with overlapping keys (see `roll_events`). Events go
    straight to QEMU's keyboard at their times, the path a VM window's keys
    take; a burst (flight of a few ms) is what that window sends after a
    stall."""
    start = time.perf_counter()
    for t, code, down in roll_events(keys, flight, dwell):
        wait = start + t / 1000 - time.perf_counter()
        if wait > 0:
            time.sleep(wait)
        event = {'type': 'key', 'data': {'down': down, 'key': {'type': 'number', 'data': code}}}
        libvirt_qemu.qemuMonitorCommand(
            dom, json.dumps({'execute': 'input-send-event', 'arguments': {'events': [event]}}), 0)


def sysps(script, timeout=300):
    """PowerShell as SYSTEM through the guest agent. Output goes through a
    file: the agent's captured output sometimes comes back empty (about one
    call in three on 2026-12-04)."""
    _seq[0] += 1
    out = r'C:\t\s%d-%d.txt' % (os.getpid(), _seq[0])
    wrapped = ("$ProgressPreference='SilentlyContinue'; $SysOut = & {\n" + script +
               "\n} 2>&1 | Out-String; [IO.File]::WriteAllText('" + out + "', $SysOut)")
    encoded = base64.b64encode(wrapped.encode('utf-16le')).decode()
    st = gexec('powershell.exe', ['-NoProfile', '-EncodedCommand', encoded], timeout)
    if st is None:
        return 'ERR timeout'
    try:
        text = gget(out).decode('utf-8', errors='replace')
        gexec('cmd.exe', ['/c', 'del', out], 30)
    except libvirt.libvirtError:
        text = 'ERR no output file'
    code = st.get('exitcode', 0)
    return text + (f'\nERR exit {code}' if code else '')


def gexec(path, args, timeout):
    """Run a program in the guest and wait for it. Always collect the status:
    the agent keeps every unread one, and Windows reuses process ids, so an
    unread status can later be returned for a new process with the same id."""
    pid = ga('guest-exec', path=path, arg=args)['pid']
    end = time.time() + timeout
    while True:
        st = ga('guest-exec-status', pid=pid)
        if st.get('exited'):
            return st
        if time.time() > end:
            return None
        time.sleep(0.2)


def ga(command, **args):
    reply = libvirt_qemu.qemuAgentCommand(dom, json.dumps({'execute': command, 'arguments': args}), 30, 0)
    return json.loads(reply)['return']


def gput(path, data):
    h = ga('guest-file-open', path=path, mode='wb')
    n = 0
    for k in range(0, len(data), 30000):
        n += ga('guest-file-write', handle=h, **{'buf-b64': base64.b64encode(data[k:k + 30000]).decode()})['count']
    ga('guest-file-close', handle=h)
    assert n == len(data), (n, len(data))
    return n


def gget(path):
    h = ga('guest-file-open', path=path, mode='rb')
    out = b''
    while True:
        # Reads of 1 MB stopped answering within 30 s (2026-12-05); 256 KB
        # takes a few ms.
        r = ga('guest-file-read', handle=h, count=262144)
        out += base64.b64decode(r.get('buf-b64', ''))
        if r['eof'] or not r['count']:
            break
    ga('guest-file-close', handle=h)
    return out


# The script is dot-sourced into the agent's scope, so the agent's own names
# must not collide with the script's variables.
_AGENT = r'''
[Console]::OutputEncoding=[Text.Encoding]::UTF8
while($true){ if(Test-Path C:\t\go){ $AgentOut=''; try{ $AgentOut=[IO.File]::ReadAllText('C:\t\go').Trim() }catch{}
 if($AgentOut){ Remove-Item C:\t\go
 try{ $AgentRes = (. ([scriptblock]::Create([IO.File]::ReadAllText('C:\t\in.ps1'))) 2>&1 | Out-String) }catch{ $AgentRes="EXC $_" }
 [IO.File]::WriteAllText("$AgentOut.tmp",$AgentRes); Move-Item -Force "$AgentOut.tmp" $AgentOut } }
 Start-Sleep -Milliseconds 20 }'''


def start_agent():
    """(Re)start the user-session agent; needed after every VM boot."""
    b = base64.b64encode(_AGENT.encode()).decode()
    return sysps(r'''mkdir C:\t -Force|Out-Null; icacls C:\t /grant "Users:(OI)(CI)F"|Out-Null
[IO.File]::WriteAllBytes('C:\t\agent.ps1',[Convert]::FromBase64String("''' + b + r'''"))
$a=New-ScheduledTaskAction -Execute conhost.exe -Argument '--headless powershell.exe -Sta -NoProfile -ExecutionPolicy Bypass -File C:\t\agent.ps1'
$p=New-ScheduledTaskPrincipal -UserId ''' + VM_USER + r''' -LogonType Interactive
$s=New-ScheduledTaskSettingsSet -ExecutionTimeLimit 0
Stop-ScheduledTask probe -ea 0
Register-ScheduledTask -Force -TaskName probe -Action $a -Principal $p -Settings $s|Out-Null; Start-ScheduledTask probe; (Get-ScheduledTask probe).State''')


_seq = [0]


def u(script, timeout=60):
    """Run PowerShell in the user's session. Each call has its own output
    file, so a late answer cannot be read by the next call."""
    _seq[0] += 1
    out = r'C:\t\o%d-%d.txt' % (os.getpid(), _seq[0])
    gput(r'C:\t\in.ps1', b'\xef\xbb\xbf' + script.encode())
    gput(r'C:\t\go', out.encode())
    end = time.time() + timeout
    while time.time() < end:
        time.sleep(0.06)
        try:
            return gget(out).decode(errors='replace').lstrip('\ufeff').rstrip('\r\n')
        except libvirt.libvirtError as e:
            msg = str(e)
            if 'failed to open' not in msg and 'cannot find' not in msg and 'used by another' not in msg:
                raise
    return 'TIMEOUT'


def shot(path):
    subprocess.run(['virsh', '-c', 'qemu:///system', 'screenshot', DOMAIN, path], capture_output=True)


def click(fx, fy):
    """Click at a fraction of the screen (USB tablet)."""
    def ev(events):
        libvirt_qemu.qemuMonitorCommand(dom, json.dumps({'execute': 'input-send-event', 'arguments': {'events': events}}), 0)
    ev([{'type': 'abs', 'data': {'axis': 'x', 'value': int(fx * 32767)}},
        {'type': 'abs', 'data': {'axis': 'y', 'value': int(fy * 32767)}}])
    time.sleep(0.15)
    ev([{'type': 'btn', 'data': {'down': True, 'button': 'left'}}])
    time.sleep(0.06)
    ev([{'type': 'btn', 'data': {'down': False, 'button': 'left'}}])
    time.sleep(0.3)


_WIN32 = r'''if(-not('VmW' -as [type])){Add-Type 'using System;using System.Runtime.InteropServices;
public struct VmRect{public int L,T,R,B;}
public class VmW{[DllImport("user32.dll")]public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")]public static extern int GetWindowThreadProcessId(IntPtr h,out int p);
[DllImport("user32.dll")]public static extern bool ShowWindow(IntPtr h,int c);
[DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out VmRect r);
[DllImport("user32.dll")]public static extern bool SetCaretBlinkTime(uint ms);
[DllImport("user32.dll")]public static extern IntPtr GetKeyboardLayout(int t);}'}
'''


def foreground():
    """Process name of the window that has the keyboard."""
    return u(_WIN32 + r'$p=0;[void][VmW]::GetWindowThreadProcessId([VmW]::GetForegroundWindow(),[ref]$p);(Get-Process -Id $p).Name')


def foreground_rect():
    r = u(_WIN32 + r'$r=New-Object VmRect;[void][VmW]::GetWindowRect([VmW]::GetForegroundWindow(),[ref]$r);"$($r.L) $($r.T) $($r.R) $($r.B)"')
    left, top, right, bottom = (int(v) for v in r.split())
    return left, top, right, bottom


def maximize(proc):
    return u(_WIN32 + r"Get-Process %s -ea 0 | ?{$_.MainWindowHandle -ne 0} | %%{[void][VmW]::ShowWindow($_.MainWindowHandle,3)}" % proc)


def caret_blink(on):
    """Caret blinking changes pixels by itself; measurements turn it off.
    Apps read the blink time when they start."""
    ms = 530 if on else 0xFFFFFFFF
    value = '530' if on else '-1'
    return u(_WIN32 + r"[void][VmW]::SetCaretBlinkTime([uint32]%d); Set-ItemProperty 'HKCU:\Control Panel\Desktop' CursorBlinkRate '%s'; 'ok'" % (ms, value))


def read_all():
    """Ctrl+A, Ctrl+C, then wait for the clipboard to change from a marker:
    a late copy must not be read as the next result."""
    u("Set-Clipboard 'NOCOPY'")
    key('CTRL', 'a')
    time.sleep(0.25)
    key('CTRL', 'c')
    time.sleep(0.25)
    return u("$n=0; do{ $c=Get-Clipboard -Raw; if($c -cne 'NOCOPY' -and $c){break}; sleep -m 100; $n++ }while($n -lt 30); $c")

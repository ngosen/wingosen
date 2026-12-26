# VM measurement kit

Measures wingosen in a Windows 11 libvirt VM: whether the text comes out right,
how long a key takes to reach the screen, and whether the text flickers on the
way (an underline flash, a word erased and retyped).

## Pieces

- `crates/vmtest-probe` builds `probe.exe`, which runs in the VM. It timestamps
  every key press with a low-level keyboard hook and every screen frame with
  DXGI desktop duplication, both on the same QPC clock, and keeps each distinct
  image of a watched screen band. The host talks to it through files in
  `C:\t\probe`.
- `host/` runs on the Linux host and drives the VM with libvirt (keys, guest
  agent, screenshots).

| Script | Does |
| --- | --- |
| `install.py` | install or remove a test package as the signed-in user, optional reboot |
| `controls.py` | checks that the probe sees injected keys and short-lived frames |
| `latency.py` | key-to-screen latency and flicker, one key at a time |
| `correct.py` | types whole sentences, compares the field text |
| `walk.py` | walks the settings window in Rust: saves, Undo, keys, typing, the tray menu's commands |

`vm.py` (VM access), `apps.py` (how each app is opened and focused), `ime.py`
(input method state, checked by typing "aa1"), `cases.py` (what is typed),
`probe.py` (probe client) and `runlog.py` (where results go) are shared.

## Use

```sh
tools/vmtest/build-probe.sh                 # dist/probe.exe
tools/package.sh                            # dist/wingosen-<version>-<stamp>/
export PYTHONPATH=tools/vmtest/host
python3 tools/vmtest/host/install.py install dist/wingosen-... --reboot
python3 -c 'import probe; print(probe.deploy()); print(probe.cmd("info"))'
python3 tools/vmtest/host/controls.py       # must pass before trusting numbers
python3 tools/vmtest/host/latency.py --apps notepad,npp --state plain --label floor
python3 tools/vmtest/host/latency.py --apps notepad,npp --label <variant>
python3 tools/vmtest/host/correct.py --apps notepad,npp --gap 0.03 --label <variant>
python3 tools/vmtest/host/correct.py --apps chrome --roll 3,8 --cases words --label <variant>
```

`--gap` presses one key at a time. People overlap keys, and a VM window that
stalls delivers several at once; an app that reports its text late gets words
wrong only then. `--roll FLIGHT,DWELL` sends overlapping keys straight to
QEMU's keyboard (a key down every FLIGHT ms, held DWELL ms): `3,8` is a burst,
`60,100` fast typing. `--cases words` types 24 words with two marks in the
orders people use.

`DOMAIN` and `VM_USER` select the VM (default `win11`, `pibi`). The probe stops
at reboot: deploy it again after one.

## Output

Each run writes to `$WINGOSEN_LOGS/<date>-<topic>/<time>-<kind>/` (default
`~/projects/ngosen/logs`), outside git: `meta.json` (command, commit, app and
DLL versions, wingosen settings), `results.jsonl` (one line per trial),
`summary.txt`, and for latency the event logs and band images under `frames/`.

Latency per trial:

- `latency_ms`: key press to the first frame where the band differs.
- `states`: distinct band images after the key. 1 is a clean change; more means
  something showed between the old and the final text.
- `injected`: keys the system marked as injected, i.e. sent by software.

Measure the plain keyboard (`--state plain`) in the same apps first: that is
the app's own drawing time, the floor any input method adds to.

## Traps

- Caret blinking adds states. The kit turns off the Windows caret blink, and
  Notepad++ and VS Code get their own settings; a new app may need the same.
- The band is found by typing one letter with the whole window watched; areas
  near the top (title, tabs) and the status bar are skipped. Check
  `frames/<app>/calib-*.png` when an app reports "no text line found".
- Keys from libvirt reach Windows as hardware keys; anything sent with
  SendInput inside the VM shows as injected.

"""Type whole sentences and check the text the field ends up with.

  python3 tools/vmtest/host/correct.py --apps notepad,npp --gap 0.08 --label inplace
  python3 tools/vmtest/host/correct.py --apps chrome --roll 3,8 --cases words

--roll FLIGHT,DWELL types with overlapping keys instead of one at a time: a key
goes down every FLIGHT ms and stays down DWELL ms. 3,8 is a burst, as a VM
window sends after a stall; 60,100 is fast typing.

A wrong result gets a screenshot. The probe records injected keys during each
sentence, so a variant that sends fake keys shows up here too.
"""
import argparse
import json
import re
import sys
import time

import apps
import ime
import probe
import runlog
import vm
from cases import (SYMBOL_SENTENCES, SYMBOL_TABLE, CARET_SENTENCES, DROP_SENTENCES, ENTER_SENTENCES, FIX_SENTENCES, GUESS_OFF_SENTENCES, GUESS_SENTENCES, SHORTHAND_SENTENCES, ENGLISH_SENTENCES,
                   LINE_SENTENCES, LOCK_SENTENCES, SENTENCES, SHORT_SENTENCES, SHORT_VNI_SENTENCES, VNI_SENTENCES, WORDS)
from vm import caret_blink, click, foreground, press, roll, shot


# Suites whose cases count only next to a control that restored (case 0, or
# the case before a click case).
GATED = ('caret', 'lines', 'lock', 'dropkeys', 'enter')
# Multiline editors the lines suite was checked in.
LINE_APPS = {'notepad', 'npp', 'vscode'}
# Multiline fields on the routes where Enter ends the word: in place (Notepad,
# WPF) and Chromium compositions (textareas).
# Routes that replace macro keys with symbols: in place, plain Edit controls
# and Chromium's compositions. Not editors that pair brackets (VS Code): the
# cases expect brackets typed once.
SYMBOL_APPS = {'notepad', 'edgeweb', 'chrome', 'electronta'}
ENTER_APPS = {'notepad', 'wpf', 'chrome', 'electronta', 'npp'}
# Multiline editors on the routes Đoán dấu writes on.
GUESS_APPS = ENTER_APPS | {'vscode', 'npp'}
# Multiline fields on a route Đoán dấu stays off on (IMM32 compositions): the
# guess suite expects the text as typed there.
NO_GUESS_APPS = {'swingarea'}
# The Đoán dấu switches, DWORDs, and the suites that set them:
# (GuessDiacritics, FixTypos). Every other suite runs on the defaults.
GUESS_KEYS = ('GuessDiacritics', 'FixTypos')
# The suites that turn short typing on, and its switches, DWORDs.
SHORT_SUITES = ('short', 'short-vni')
SHORT_KEYS = ('ShortFinals', 'ShortOnsets')
GUESS_SUITES = {'guess': (1, 1), 'fixtypos': (0, 1), 'guess-off': (0, 0)}

# Apps whose words are rewritten in place: a case may expect other text there
# ({'in_place': ..., 'else': ...}), or in one app ({'npp': ..., 'else': ...}).
# Windows 10's Notepad is a plain Edit control, rewritten through its window
# like Notepad++: set for Windows 10 by `read_guest`.
IN_PLACE_APPS = {'wpf', 'wordpad', 'notepad'}


def read_guest():
    """Asks the guest its Windows build: VM names need not say it."""
    if vm.windows_build() < 22000:
        IN_PLACE_APPS.discard('notepad')

# How long `vm.click` takes: a caret control pauses as long.
CLICK_SECONDS = 0.15 + 0.06 + 0.3


CAPITAL_KEYS = ('AutoCapitalizeAfterPunctuation', 'CapitalizeLineStart', 'CapitalizeStartOfText')


def capitals_on(overrides, read):
    """Whether the input method will capitalize during the run: any key at 1,
    even one another overrides (wingosen_typing::capital_options), after the run's --set values
    (`overrides`, lowercased names, as ime.parse_settings gives them) over
    what `read` gives for the VM. A read that failed counts as on."""
    for k in CAPITAL_KEYS:
        value = overrides[k.lower()] if k.lower() in overrides else read(k)
        if str(value) in ('1', 'TIMEOUT'):
            return True
    return False


def same_text(got, want):
    # Some apps end the copied text with a line break; the typed text never
    # does. Line breaks within it are copied as CRLF.
    return got.replace('\r\n', '\n').rstrip('\r\n') == want


def rescore(run):
    """Score a finished run again from results.jsonl (after a scoring fix)."""
    from pathlib import Path
    run = Path(run)
    rows = [json.loads(line) for line in (run / 'results.jsonl').read_text().splitlines()]
    caret = json.loads((run / 'meta.json').read_text()).get('cases') in GATED
    texts = {(r['app'], r['sentence']): same_text(r['got'], r['want']) for r in rows}
    totals = {}
    for r in rows:
        r['ok'] = same_text(r['got'], r['want'])
        if caret:
            # As at run time: nothing counts where the probe saw no IME, and a
            # case with a control only next to that control passing.
            control = r.get('control')
            # Runs older than the ime_on field kept the probe's text.
            ime_on = r.get('ime_on', 'â' in r.get('probe_text', 'â'))
            r['inconclusive'] = ime_on is False or (
                control is not None and not texts.get((r['app'], control), False))
            r['ok'] = r['ok'] and not r['inconclusive']
        good, n = totals.get(r['app'], (0, 0))
        totals[r['app']] = (good + r['ok'], n + 1)
    (run / 'results.jsonl').write_text(''.join(json.dumps(r, ensure_ascii=False) + '\n' for r in rows))
    gap = json.loads((run / 'meta.json').read_text()).get('gap', 0)
    summary = ''.join(f'{app:9} {g}/{n} at {int(gap * 1000)} ms/key\n' for app, (g, n) in totals.items())
    (run / 'summary.txt').write_text(summary + '(rescored)\n')
    return summary


def main():
    if len(sys.argv) > 2 and sys.argv[1] == '--rescore':
        for run in sys.argv[2:]:
            print(run)
            print(rescore(run))
        return 0
    ap = argparse.ArgumentParser()
    ap.add_argument('--apps', required=True)
    ap.add_argument('--gap', type=float, default=0.08, help='seconds between keys')
    ap.add_argument('--roll', metavar='FLIGHT,DWELL', help='overlapping keys, in ms (replaces --gap)')
    ap.add_argument('--cases', choices=['sentences', 'words', 'vni', 'english', 'caret', 'lines', 'lock', 'dropkeys', 'shorthand', 'enter',
                                        'symbols', 'guess', 'guess-off', 'fixtypos', *SHORT_SUITES],
                    default='sentences')
    ap.add_argument('--label', default='')
    ap.add_argument('--topic', default='wingosen-correct')
    ap.add_argument('--set', action='append', metavar='NAME=VALUE',
                    help='wingosen setting written before the apps open (empty value removes it)')
    a = ap.parse_args()

    if a.cases in GATED and any(apps.APPS[n].addr for n in a.apps.split(',')):
        # CLICK clicks the app's field, not an address bar.
        ap.error('--cases caret needs apps typed into their field, not an address bar')
    if a.cases in GATED and any(v.split('=')[0].lower() != 'log' for v in a.set or []):
        # Its controls expect each app's installed route to restore words;
        # any other setting (Mode, Console, per-app lists) may change it.
        ap.error('--cases caret takes no --set but Log')
    if a.cases in ('lines', 'lock', 'dropkeys', 'shorthand', 'enter', 'symbols', *GUESS_SUITES, *SHORT_SUITES) and a.roll:
        # Rolled keys cannot send the arrows lines uses, and would hold Ctrl
        # down into the next key (Ctrl+D) where lock and dropkeys tap it alone.
        # Nor chords (SHIFT+SPACE in shorthand).
        ap.error(f'--cases {a.cases} does not take --roll')
    if a.cases == 'lines' and not set(a.apps.split(',')) <= LINE_APPS:
        # Its cases cross lines with Enter: a shell would run the line, a
        # single-line field (swingfield, an address bar) would drop it.
        ap.error(f'--cases lines takes multiline editors only: {",".join(sorted(LINE_APPS))}')
    read_guest()
    if a.cases == 'enter' and not set(a.apps.split(',')) <= ENTER_APPS:
        # As for lines; and only the routes Enter ends the word on.
        ap.error(f'--cases enter takes these apps only: {",".join(sorted(ENTER_APPS))}')
    if a.cases in GUESS_SUITES and any(v.split('=')[0].lower() != 'log' for v in a.set or []):
        # Each app is scored on its installed route: Windows 10's Notepad
        # guesses on messagechars only, and per-app lists change routes too.
        ap.error(f'--cases {a.cases} takes no --set but Log')
    if a.cases in GUESS_SUITES:
        # A case presses Enter: multiline editors only. NO_GUESS_APPS show
        # the text as typed, which only guess and guess-off expect.
        allowed = GUESS_APPS - NO_GUESS_APPS if a.cases == 'fixtypos' else GUESS_APPS | NO_GUESS_APPS
        if not set(a.apps.split(',')) <= allowed:
            ap.error(f'--cases {a.cases} takes these apps only: {",".join(sorted(allowed))}')
    if a.cases in GATED and len(set(a.apps.split(','))) != len(a.apps.split(',')):
        # Rows are paired with their control by app and case.
        ap.error('--cases caret runs each app once')
    if a.cases in GATED or a.cases in GUESS_SUITES:
        # Values left by an earlier run would change the route as well.
        # The routes measured: the input method's defaults from 1.0.0, values
        # the installer wrote before (later installs keep them, an old DLL
        # reads them). Any other value, per-app lists included, is a
        # different route.
        measured = {'Console=del', 'ConsoleProcs=alacritty.exe', 'Route=emulated', 'Transitory=messagechars'}
        left = sorted(ime.route_settings().split())
        version = re.search(r'ngosen-tsf-(\d+)\.', ime.installed_dll() or '')
        old_dll = version is None or int(version.group(1)) < 1
        if (set(left) != measured) if old_dll else not set(left) <= measured:
            ap.error(f'--cases {a.cases} runs on the installed routes only; the VM has {left}')
    given = ime.parse_settings(a.set)
    # As the service reads it: a DWORD only, --set else the VM's value.
    chat = (str(given['ChatShorthand']), 'DWord' if isinstance(given['ChatShorthand'], int) else 'String') \
        if 'ChatShorthand' in given else (ime.chat_shorthand(), ime.setting_kind('ChatShorthand'))
    if a.cases in ('shorthand', 'enter') and chat != ('1', 'DWord'):
        # Their cases expand chat abbreviations: switched off (unset is off
        # since settings version 1), a working build would fail them.
        ap.error(f'--cases {a.cases} needs ChatShorthand=1 (DWORD) on the VM; it would be {chat}')
    if a.cases in ('lock', 'dropkeys', 'lines') and ime.lock_word_key().lower() not in ('', 'ctrl'):
        # Its cases tap Ctrl: another lock key (or none) fails a working build.
        ap.error(f'--cases {a.cases} needs LockWordKey unset or ctrl on the VM')
    if a.cases == 'symbols' and any(v.split('=')[0].lower() in ('doublehyphentoemdash', 'macros') for v in a.set or []):
        # The suite sets the first itself and puts it back; the second must be on.
        ap.error('--cases symbols sets DoubleHyphenToEmDash and needs Macros on: neither takes --set')
    # Either key turns on capitals at the start of a field and after a
    # sentence (one switch, as on Linux); the cases expect neither.
    overrides = {n.lower(): v for n, v in ime.parse_settings(a.set).items()}
    capitals_set = any(k.lower() in overrides for k in CAPITAL_KEYS)
    if a.cases == 'symbols' and capitals_set:
        ap.error('--cases symbols needs capitals off: it takes no --set for them')
    if a.cases == 'symbols' and not set(a.apps.split(',')) <= SYMBOL_APPS:
        # Only routes that replace them; others type the keys as they are.
        ap.error(f'--cases symbols takes these apps only: {",".join(sorted(SYMBOL_APPS))}')
    if capitals_on(overrides, ime.setting):
        ap.error(f'--cases {a.cases} needs {", ".join(CAPITAL_KEYS)} off on the VM')
    settings = ime.parse_settings(a.set)
    # The guess suites are the same keys with Đoán dấu's switches on and off:
    # guess-off is the control of guess. GATED suites rely on words shown as
    # typed while the keys go on ("issue" shows "isue"); Đoán dấu keeps a word
    # that may be English as its keys at the start of a sentence. They run
    # with both switches off.
    want_guess = GUESS_SUITES.get(a.cases) or ((0, 0) if a.cases in GATED else None)
    if want_guess:
        for name, value in zip(GUESS_KEYS, want_guess):
            if settings.get(name, value) != value:
                ap.error(f'--cases {a.cases} sets {name} itself')
            settings[name] = value
    # Off in the other suites, whose cases expect keys like "gief" as typed.
    for name in SHORT_KEYS:
        if a.cases in SHORT_SUITES and settings.get(name, 1) != 1:
            ap.error(f'--cases {a.cases} sets {name} itself')
        settings.setdefault(name, 1 if a.cases in SHORT_SUITES else 0)
    # Put back as found, absent or not: the operator may have set them.
    saved_guess = {}
    for name in (*GUESS_KEYS, *SHORT_KEYS):
        if name not in settings:
            continue
        saved = ime.setting(name)
        kind = ime.setting_kind(name)
        # Put back as a DWORD: another type (which the service ignores) or
        # value would come back changed.
        if saved not in ('', '0', '1') or kind not in ('', 'DWord') or (saved == '') != (kind == ''):
            ap.error(f'{name} on the VM reads {saved!r} ({kind or "unset"}): cannot put it back after the run')
        saved_guess[name] = saved
    # Each suite is written for one input method; a value left on the VM by an
    # earlier run would score it against the wrong keys.
    want_method = 'VNI' if a.cases in ('vni', 'short-vni') else None
    if settings.get('InputMethod', want_method) != want_method:
        ap.error(f'--cases {a.cases} needs InputMethod={want_method or "(unset)"}')
    settings['InputMethod'] = want_method
    # The switches are set where the cleanup that puts them back runs.
    guess_set = {name: settings.pop(name) for name in (*GUESS_KEYS, *SHORT_KEYS) if name in settings}
    if settings:
        ime.settings(**settings)
    if a.roll:
        flight, dwell = (float(v) for v in a.roll.split(','))
        pace = f'roll {flight:g}/{dwell:g} ms'
        type_keys = lambda keys: roll(keys, flight, dwell)  # noqa: E731
    else:
        pace = f'{int(a.gap * 1000)} ms/key'
        type_keys = lambda keys: press(keys, a.gap)  # noqa: E731
    cases = {'words': WORDS, 'vni': VNI_SENTENCES, 'short': SHORT_SENTENCES, 'short-vni': SHORT_VNI_SENTENCES, 'english': ENGLISH_SENTENCES, 'caret': CARET_SENTENCES,
             'lines': LINE_SENTENCES, 'lock': LOCK_SENTENCES, 'dropkeys': DROP_SENTENCES,
             'shorthand': SHORTHAND_SENTENCES, 'enter': ENTER_SENTENCES, 'guess': GUESS_SENTENCES,
             'guess-off': GUESS_OFF_SENTENCES, 'fixtypos': FIX_SENTENCES,
             'symbols': SYMBOL_SENTENCES}.get(a.cases, SENTENCES)
    run = runlog.new_run(a.topic, f'correct-{a.label or "run"}-{pace.replace(" ", "").replace("/", "-")}',
                         {'gap': a.gap, 'roll': a.roll, 'cases': a.cases, 'label': a.label,
                          'set': {**settings, **guess_set}})
    print(run, flush=True)
    lines = []
    out = None
    # Caret apps whose no-click control failed: their click cases prove nothing.
    inconclusive = []
    # Caret cases that failed next to a passing control: a regression.
    caret_failed = False
    # A take-back that wrote the kept file: Backspace must never keep a key.
    kept_written = False
    # Stays nonzero unless every app ran through.
    status = 1
    # The suite learns and empties the counts the VM's user shares: as found
    # afterwards, for the runs that follow.
    learns = a.cases in ('shorthand', 'enter')
    saved_counts = learns and ime.save_shorthand_counts() == 'saved'
    if learns and not saved_counts:
        raise RuntimeError('shorthand counts not saved')
    # The suite writes its own macro table: as found afterwards.
    saved_dash = None
    if a.cases == 'symbols':
        if ime.setting('Macros') not in ('', '1'):
            # Its cases expand macros: switched off, a working build fails them.
            ap.error('--cases symbols needs Macros unset or 1 on the VM')
        # Its last case needs double hyphens on; put back as found, as a DWORD.
        saved_dash = ime.setting('DoubleHyphenToEmDash')
        kind = ime.setting_kind('DoubleHyphenToEmDash')
        if saved_dash not in ('', '0', '1') or kind not in ('', 'DWord') or (saved_dash == '') != (kind == ''):
            ap.error(f'DoubleHyphenToEmDash reads {saved_dash!r} ({kind or "unset"}): cannot put it back')
        # The VM user's table, kept inside the guest.
        saved = ime.save_macro_table()
        if saved not in ('saved', 'absent'):
            raise RuntimeError(f'macro table not saved: {saved} (exists: a backup an earlier run left, restore it first)')
    # The app under test, closed in `finally` if a case fails midway.
    current = None
    try:
        # Written inside: the cleanup below puts both back whatever fails.
        if a.cases == 'symbols' and not ime.set_macro_table(SYMBOL_TABLE):
            raise RuntimeError('macro table not written')
        if a.cases == 'symbols' and not ime.restore_setting('DoubleHyphenToEmDash', '1'):
            raise RuntimeError('DoubleHyphenToEmDash not set')
        for name, want in guess_set.items():
            # Read back before any case runs: a run with the wrong value
            # would score another suite.
            if not ime.restore_setting(name, '' if want is None else str(want)):
                raise RuntimeError(f'{name} not set to {want}')
        caret_blink(False)
        out = open(run / 'results.jsonl', 'w')
        # The input method is global: set it where it is known to work.
        ime.ensure(apps.ready('notepad'), 'wingosen')
        for name in a.apps.split(','):
            # Set before launch: a launch that fails its checks still closes.
            current = apps.APPS[name]
            app = current = apps.ready(name)
            probe_text = ime.probe_text(app)
            print(name, 'probe typed', repr(probe_text), flush=True)
            # Gated suites are Telex: the probe "aa1" types "â1" through the
            # IME. Raw keys type "issue " too, so a control proves nothing
            # without it.
            # Office capitalizes it to "Â1".
            ime_on = a.cases not in GATED or 'â' in probe_text.lower()
            probe.cmd('band 0 0 1 1')
            if learns and ime.empty_shorthand_counts() != 'emptied':
                raise RuntimeError('shorthand counts not emptied')
            good = 0
            oks = []
            controls_failed = False
            for i, (keys, want) in enumerate(cases):
                if a.cases == 'guess' and name in NO_GUESS_APPS:
                    want = GUESS_OFF_SENTENCES[i][1]
                if isinstance(want, dict):
                    kind = 'in_place' if name in IN_PLACE_APPS and 'in_place' in want else 'else'
                    want = want[name] if name in want else want[kind]
                if app.caps_first:
                    want = want[:1].upper() + want[1:]
                apps.clear(app)
                probe.cmd('start')
                # 'CLICK' clicks the app's field between runs of keys; 'PAUSE'
                # waits as long without clicking.
                parts = [keys] if isinstance(keys, str) else keys
                run_keys = []
                # None marks the end: it cannot be a key name ('END' is one).
                for k in parts + [None]:
                    if k in ('CLICK', 'PAUSE', None):
                        if run_keys:
                            type_keys(run_keys)
                            run_keys = []
                        if k == 'CLICK':
                            time.sleep(0.3)
                            click(*app.field)
                        elif k == 'PAUSE':
                            time.sleep(0.3 + CLICK_SECONDS)
                    else:
                        run_keys.append(k)
                time.sleep(0.5)
                events = probe.fetch(f'{name}-s{i}', run / 'keys', images=False)
                injected = sum(1 for e in events if e[1] == 'key' and e[4] == 'inj')
                got = apps.read(app)
                ok = same_text(got, want)
                oks.append(ok)
                # A click case counts only next to its control, the case
                # before it, having restored; a case with neither (issue!)
                # needs words to restore here at all: case 0 restored.
                # Case 0, and each case before a click case, is a control.
                is_control = a.cases in GATED and (i == 0 or (i + 1 < len(cases) and 'CLICK' in cases[i + 1][0]))
                control = None
                if a.cases in GATED and 'CLICK' in parts:
                    control = i - 1
                elif a.cases in GATED and not is_control and i > 0:
                    control = 0
                unproven = not ime_on or (control is not None and not oks[control])
                if unproven:
                    ok = False
                if is_control and not ok:
                    controls_failed = True
                good += ok
                # A failed control is inconclusive (3), not a regression (4).
                caret_failed |= a.cases in GATED and not ok and not unproven and not is_control
                # A signed-in app's screen shows other people's chats, and
                # so would one that came in front of the app under test.
                if not ok and not app.signed_in and foreground().lower() == app.proc.lower():
                    shot(str(run / f'{name}-s{i}.png'))
                row = {'app': name, 'sentence': i, 'want': want, 'got': got, 'ok': ok, 'injected': injected,
                       'probe_text': probe_text, 'inconclusive': unproven, 'control': control,
                       'ime_on': ime_on}
                out.write(json.dumps(row, ensure_ascii=False) + '\n')
                out.flush()
                verdict = 'N/A' if unproven else ('OK ' if ok else 'BAD')
                print(name, i, verdict, repr(got), f'inj={injected}', flush=True)
            note = ''
            if controls_failed:
                # Without a word end that restores, a click has nothing to stop.
                note = ' (a control failed: its click case is inconclusive)'
                inconclusive.append(name)
            if a.cases == 'shorthand':
                kept = ime.shorthand_counts()
                note += f' (kept file: {kept or "empty"})'
                # An empty file proves nothing unless case 0 expanded, and a
                # failed read is no write.
                if kept == 'TIMEOUT' or not oks[0]:
                    note += ' (inconclusive)'
                    inconclusive.append(name)
                elif kept:
                    note += ' BAD: taking back wrote it'
                    kept_written = True
            lines.append(f'{name:9} {good}/{len(cases)} {a.cases} at {pace}{note}')
            left = apps.close(app)
            current = None
            if left:
                lines.append(f'{name:9} {left}')
        # Caret runs gate on their result: a failure exits 4, a failed
        # control (nothing proven) exits 3. A written kept file exits 5.
        status = 5 if kept_written else 4 if caret_failed else 3 if inconclusive else 0
    finally:
        if current is not None:
            try:
                left = apps.close(current)
                if left:
                    lines.append(f'{current.name:9} {left}')
            except Exception as e:  # noqa: BLE001
                lines.append(f'{current.name} not closed: {e}')
                status = status or 2
        if a.cases == 'symbols':
            for what, put_back in (('macro table', ime.restore_macro_table),
                                   ('DoubleHyphenToEmDash', lambda: ime.restore_setting('DoubleHyphenToEmDash', saved_dash))):
                try:
                    restored = put_back()
                except Exception as e:  # noqa: BLE001
                    restored = False
                    lines.append(f'{what}: {e}')
                if not restored:
                    lines.append(f'{what} not restored')
                    status = status or 2
        if saved_counts and ime.restore_shorthand_counts() != 'restored':
            lines.append('shorthand counts not restored')
            status = status or 2
        for name, saved in saved_guess.items():
            try:
                restored = ime.restore_setting(name, saved)
            except Exception as e:  # noqa: BLE001
                restored = False
                lines.append(f'{name} not restored: {e}')
            if not restored:
                lines.append(f'{name} not put back to {saved or "(unset)"}')
                status = status or 2
        if want_method:
            # Other tools probe with Telex keys: leave the VM on Telex. A
            # failure here must not keep the run from being recorded.
            try:
                # The agent answers TIMEOUT rather than raising: confirm it.
                if not ime.clear_input_method():
                    raise RuntimeError('InputMethod removal not confirmed')
            except Exception as e:  # noqa: BLE001
                print(f'could not put the VM back on Telex: {e}', file=sys.stderr)
                lines.append(f'VM may still be on {want_method}: {e}')
                status = status or 2
        if out:
            out.close()
        summary = '\n'.join(lines) + '\n'
        runlog.finish(run, summary, status)
        print(summary)
    return status


if __name__ == '__main__':
    sys.exit(main())

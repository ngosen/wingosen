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
import sys
import time

import apps
import ime
import probe
import runlog
from cases import SENTENCES, WORDS
from vm import caret_blink, press, read_all, roll, shot


def same_text(got, want):
    # Some apps end the copied text with a line break; the typed text never does.
    return got.rstrip('\r\n') == want


def rescore(run):
    """Score a finished run again from results.jsonl (after a scoring fix)."""
    from pathlib import Path
    run = Path(run)
    rows = [json.loads(line) for line in (run / 'results.jsonl').read_text().splitlines()]
    totals = {}
    for r in rows:
        r['ok'] = same_text(r['got'], r['want'])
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
    ap.add_argument('--cases', choices=['sentences', 'words'], default='sentences')
    ap.add_argument('--label', default='')
    ap.add_argument('--topic', default='wingosen-correct')
    ap.add_argument('--set', action='append', metavar='NAME=VALUE',
                    help='wingosen setting written before the apps open (empty value removes it)')
    a = ap.parse_args()

    settings = ime.parse_settings(a.set)
    if settings:
        ime.settings(**settings)
    if a.roll:
        flight, dwell = (float(v) for v in a.roll.split(','))
        pace = f'roll {flight:g}/{dwell:g} ms'
        type_keys = lambda keys: roll(keys, flight, dwell)  # noqa: E731
    else:
        pace = f'{int(a.gap * 1000)} ms/key'
        type_keys = lambda keys: press(keys, a.gap)  # noqa: E731
    cases = WORDS if a.cases == 'words' else SENTENCES
    run = runlog.new_run(a.topic, f'correct-{a.label or "run"}-{pace.replace(" ", "").replace("/", "-")}',
                         {'gap': a.gap, 'roll': a.roll, 'cases': a.cases, 'label': a.label, 'set': settings})
    print(run, flush=True)
    caret_blink(False)
    lines = []
    out = open(run / 'results.jsonl', 'w')
    try:
        # The input method is global: set it where it is known to work.
        ime.ensure(apps.ready('notepad'), 'wingosen')
        for name in a.apps.split(','):
            app = apps.ready(name)
            probe_text = ime.probe_text(app)
            print(name, 'probe typed', repr(probe_text), flush=True)
            probe.cmd('band 0 0 1 1')
            good = 0
            for i, (keys, want) in enumerate(cases):
                apps.clear(app)
                probe.cmd('start')
                type_keys(keys)
                time.sleep(0.5)
                events = probe.fetch(f'{name}-s{i}', run / 'keys', images=False)
                injected = sum(1 for e in events if e[1] == 'key' and e[4] == 'inj')
                got = read_all()
                ok = same_text(got, want)
                good += ok
                if not ok:
                    shot(str(run / f'{name}-s{i}.png'))
                row = {'app': name, 'sentence': i, 'want': want, 'got': got, 'ok': ok, 'injected': injected,
                       'probe_text': probe_text}
                out.write(json.dumps(row, ensure_ascii=False) + '\n')
                out.flush()
                print(name, i, 'OK ' if ok else 'BAD', repr(got), f'inj={injected}', flush=True)
            lines.append(f'{name:9} {good}/{len(cases)} {a.cases} at {pace}')
            apps.kill_all()
    finally:
        out.close()
        summary = '\n'.join(lines) + '\n'
        runlog.finish(run, summary)
        print(summary)


if __name__ == '__main__':
    sys.exit(main())

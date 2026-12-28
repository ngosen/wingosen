#!/usr/bin/env python3
"""Copy the licenses of the Rust crates built into the DLL, the tray and the settings window.

Usage: licenses.py METADATA.json OUT_DIR CARGO_HOME SRC_ROOT RUST_DOCS RUSTC_VERSION

METADATA.json is `cargo metadata --filter-platform <windows target>` run in
the build container, where the cargo home is /cargo-home and the checkout
/src; CARGO_HOME and SRC_ROOT are the same folders on this machine.

Writes OUT_DIR/THIRD-PARTY.txt (one entry per crate: version, license,
source) and OUT_DIR/licenses/<crate>-<version>/ with the crate's license
files, plus the notices of the data files a crate embeds (EMBEDDED). The
Rust standard library, linked into every binary, is not in the metadata:
its notices come from RUST_DOCS, the toolchain's share/doc/rust. Crates used only at build time (proc macros, build dependencies) do
not end up in the binaries and are left out.
"""
import json
import os
import shutil
import sys

ROOTS = ('wingosen-tsf', 'ngosen-tray', 'ngosen-update', 'ngosen-settings')
OURS = ('wingosen-tsf', 'ngosen-tray', 'ngosen-update', 'ngosen-settings', 'wingosen-typing')
LICENSE_PREFIXES = ('licen', 'copying', 'notice', 'unlicense')
# Folders, from the root of the crate's git checkout, holding data the crate
# builds into the binary; their notices are *.license and LICENSE.* files.
EMBEDDED = {'ngosen-bamboo': ('bamboo-rs/src', 'data')}
# Notices that must be among them.
REQUIRED = {'ngosen-bamboo': ('LICENSE.vietnamese.cm.dict',)}


def local(path, cargo_home, src_root):
    for inside, outside in (('/cargo-home', cargo_home), ('/src', src_root)):
        if path == inside or path.startswith(inside + '/'):
            return outside + path[len(inside):]
    return path


def license_files(manifest_dir, top):
    """License files beside the crate's Cargo.toml, else in the folders above
    it up to `top` (a crate inside a git repository keeps them at the root);
    a LICENSES folder is taken whole."""
    d = manifest_dir
    while True:
        found = []
        for name in sorted(os.listdir(d)):
            path = os.path.join(d, name)
            if name.lower().startswith(LICENSE_PREFIXES):
                if os.path.isfile(path):
                    found.append(path)
                elif os.path.isdir(path):
                    found += [os.path.join(path, f) for f in sorted(os.listdir(path))
                              if os.path.isfile(os.path.join(path, f))]
        if found or d == top or os.path.dirname(d) == d:
            return found
        d = os.path.dirname(d)


def checkout_root(manifest_dir, cargo_home):
    """<cargo home>/git/checkouts/<repo>/<rev>, the folder above the crate."""
    rel = os.path.relpath(manifest_dir, os.path.join(cargo_home, 'git', 'checkouts')).split(os.sep)
    return os.path.join(cargo_home, 'git', 'checkouts', rel[0], rel[1])


def data_notices(root, folders):
    """(path inside root, file) of every data notice under the folders."""
    found = []
    for folder in folders:
        for d, _, files in os.walk(os.path.join(root, folder)):
            for name in sorted(files):
                if name.endswith('.license') or name.startswith('LICENSE.'):
                    path = os.path.join(d, name)
                    found.append((os.path.relpath(path, root), path))
    return sorted(found)


def main():
    meta_path, out, cargo_home, src_root, rust_docs, rustc = sys.argv[1:7]
    with open(meta_path) as f:
        meta = json.load(f)
    packages = {p['id']: p for p in meta['packages']}
    nodes = {n['id']: n for n in meta['resolve']['nodes']}

    def proc_macro(p):
        return any('proc-macro' in t['kind'] for t in p['targets'])

    seen, stack = set(), [i for i, p in packages.items() if p['name'] in ROOTS]
    while stack:
        i = stack.pop()
        if i in seen:
            continue
        seen.add(i)
        for dep in nodes[i]['deps']:
            normal = any(k['kind'] is None for k in dep['dep_kinds'])
            if normal and not proc_macro(packages[dep['pkg']]):
                stack.append(dep['pkg'])

    shutil.rmtree(os.path.join(out, 'licenses'), ignore_errors=True)
    lines = ['Ngo Sen for Windows is built from these Rust crates besides its own.',
             'Their license texts are in the licenses folder.', '']
    missing = []
    for i in sorted(seen, key=lambda i: packages[i]['name']):
        p = packages[i]
        if p['name'] in OURS:
            continue
        source = p['source'] or 'local'
        if source.startswith('registry+'):
            source = f"https://crates.io/crates/{p['name']}/{p['version']}"
        elif source.startswith('git+'):
            # git+https://host/repo?rev=abc#full-commit
            url, _, commit = source[4:].partition('#')
            source = f"{url.split('?')[0]} at commit {commit}"
        manifest_dir = os.path.dirname(local(p['manifest_path'], cargo_home, src_root))
        top = local('/cargo-home', cargo_home, src_root)
        files = license_files(manifest_dir, top)
        if not files:
            missing.append(p['name'])
        folder = os.path.join(out, 'licenses', f"{p['name']}-{p['version']}")
        os.makedirs(folder, exist_ok=True)
        for f in files:
            shutil.copy(f, folder)
        if p['name'] in EMBEDDED:
            notices = data_notices(checkout_root(manifest_dir, cargo_home), EMBEDDED[p['name']])
            names = {os.path.basename(rel) for rel, _ in notices}
            for need in REQUIRED.get(p['name'], ()):
                if need not in names:
                    missing.append(f"{p['name']} ({need})")
            for rel, path in notices:
                os.makedirs(os.path.join(folder, 'data', os.path.dirname(rel)), exist_ok=True)
                shutil.copy(path, os.path.join(folder, 'data', rel))
        lines += [f"{p['name']} {p['version']}", f"  License: {p.get('license') or 'see its files'}",
                  f'  Source: {source}', '']
    folder = os.path.join(out, 'licenses', 'rust-std')
    shutil.copytree(rust_docs, folder, ignore=lambda d, names: [
        n for n in names if d == rust_docs and n not in ('COPYRIGHT-library.html', 'licenses')])
    if not os.path.isfile(os.path.join(folder, 'COPYRIGHT-library.html')):
        missing.append('the Rust standard library')
    lines += [f'Rust standard library ({rustc})', '  License: MIT OR Apache-2.0, see COPYRIGHT-library.html',
              '  Source: https://github.com/rust-lang/rust', '']
    if missing:
        sys.exit(f'no license file found for: {", ".join(missing)}')
    with open(os.path.join(out, 'THIRD-PARTY.txt'), 'w', newline='\r\n') as f:
        f.write('\n'.join(lines))


if __name__ == '__main__':
    main()

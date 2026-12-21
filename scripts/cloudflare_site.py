"""Build the public Workers Static Assets directory from the static site."""
from pathlib import Path
from shutil import copyfile
import sys

import re


def direct(path):
    return (not path.endswith('.json') or path in ('/case.json', '/features.json',
            '/archive/coverage.json', '/archive/members.json', '/data/topics/presets.json')
            or path.startswith('/archive/spectrum/')
            or re.fullmatch(r'/data/history/(house|senate)/passage/totals.json', path)
            or re.fullmatch(r'/maps/(house|senate)/passage/(10[7-9]|11[0-9])/sign.json', path))


def build(source, dest):
    dest.mkdir(parents=True)
    copyfile('worker/data.mjs', dest / 'cloudflare-data.mjs')
    count = 1
    for path in source.rglob('*'):
        if not path.is_file():
            continue
        rel = path.relative_to(source)
        if not direct('/' + rel.as_posix()):
            continue
        target = dest / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        if path.suffix in ('.html', '.mjs'):
            text = path.read_text()
            if 'fetch(' in text:
                statement = 'import {dataFetch} from "/cloudflare-data.mjs";\n'
                text = text.replace('fetch(', 'dataFetch(')
                if path.suffix == '.html':
                    marker = '<script type="module">'
                    if text.count(marker) != 1:
                        raise ValueError(path)
                    text = text.replace(marker, marker + '\n' + statement)
                    text = text.replace('<meta charset="utf-8"',
                        '<link rel="modulepreload" href="/cloudflare-data.mjs">\n'
                        '<link rel="preconnect" href="https://data.spectrums.matj.io" crossorigin>\n'
                        '<meta charset="utf-8"', 1)
                else:
                    text = statement + text
            target.write_text(text)
        else:
            copyfile(path, target)
        count += 1
    print(f'{count} assets')
    if count > 20000:
        raise ValueError('Too many assets')


if __name__ == '__main__':
    build(Path(sys.argv[1]), Path(sys.argv[2]))

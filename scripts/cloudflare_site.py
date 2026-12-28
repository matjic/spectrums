"""Build the public Workers Static Assets directory from the static site."""
from pathlib import Path
from shutil import copyfile
import json
import re
import sys


def direct(path):
    return (not path.endswith('.json') or path in ('/case.json', '/features.json',
            '/archive/coverage.json', '/archive/members.json', '/data/topics/presets.json')
            or path.startswith('/archive/spectrum/')
            or re.fullmatch(r'/data/history/(house|senate)/passage/totals\.json', path)
            or re.fullmatch(r'/maps/(house|senate)/passage/(10[7-9]|11[0-9]|120)/sign\.json', path))


def write_router(dest, overlays):
    template = (Path(__file__).resolve().parents[1] / "worker/data.mjs").read_text()
    marker = "/* release manifest */ {}"
    if template.count(marker) != 1:
        raise ValueError("Could not locate the release manifest in worker/data.mjs")
    dest.write_text(template.replace(marker, json.dumps(overlays, sort_keys=True, separators=(",", ":"))))


def refresh_direct_assets(site, data):
    for source in data.rglob("*.json"):
        relative = source.relative_to(data)
        if direct("/" + relative.as_posix()):
            destination = site / relative
            destination.parent.mkdir(parents=True, exist_ok=True)
            copyfile(source, destination)


def route_fetches(text, *, html):
    if 'fetch(' not in text:
        return text
    statement = 'import {dataFetch} from "/cloudflare-data.mjs";\n'
    text = text.replace('fetch(', 'dataFetch(')
    if not html:
        return statement + text
    marker = '<script type="module">'
    if text.count(marker) != 1:
        raise ValueError("Expected one module script")
    text = text.replace(marker, marker + '\n' + statement)
    return text.replace('<meta charset="utf-8"',
        '<link rel="modulepreload" href="/cloudflare-data.mjs">\n'
        '<link rel="preconnect" href="https://data.spectrums.matj.io" crossorigin>\n'
        '<meta charset="utf-8"', 1)


def build(source, dest):
    dest.mkdir(parents=True)
    write_router(dest / "cloudflare-data.mjs", {})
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
            target.write_text(route_fetches(path.read_text(), html=path.suffix == '.html'))
        else:
            copyfile(path, target)
        count += 1
    print(f'{count} assets')
    if count > 20000:
        raise ValueError('Too many assets')


if __name__ == '__main__':
    build(Path(sys.argv[1]), Path(sys.argv[2]))

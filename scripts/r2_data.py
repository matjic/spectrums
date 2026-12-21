"""Build an R2 release from a static export, sharing repeated roll-call metadata."""
from collections import defaultdict
from concurrent.futures import ProcessPoolExecutor
import json
import os
from pathlib import Path
import sys


def stage(source, output):
    output.mkdir(parents=True)
    for path in source.rglob('*.json'):
        relative = path.relative_to(source)
        if relative.parts[:2] == ('archive', 'historical'):
            continue
        if relative.parts[:2] == ('archive', 'records') and len(relative.parts) == 4:
            continue
        dest = output / relative
        dest.parent.mkdir(exist_ok=True, parents=True)
        os.link(path, dest)


def compact(job):
    paths, historical, dest = job
    fields = ('choice',) if historical else ('choice', 'party', 'state', 'correction_url')
    rolls, members, ids = [], {}, {}
    count = 0
    for path in sorted(paths):
        value = json.loads(path.read_bytes())
        member = path.stem if historical else path.parent.name
        header = value if historical else {}
        records = header.pop('rolls') if historical else value
        labels, positions, codes = [], [], []
        for row in records:
            label = {k:row[k] for k in fields if k in row}
            if label not in labels:
                labels.append(label)
            ident = tuple(row.get(k) for k in ('chamber','congress','session','number'))
            if ident not in ids:
                ids[ident] = len(rolls)
                rolls.append({k:v for k,v in row.items() if k not in fields})
            pos = ids[ident]
            # Prove that reconstructing from the shared record is lossless.
            if {**rolls[pos], **label} != row:
                raise ValueError(f'Roll metadata differs in {path}: {ident}')
            positions.append(pos)
            codes.append(chr(65 + labels.index(label)))
        count += len(records)
        members[member] = [header, labels, positions, ''.join(codes)]
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_text(json.dumps(dict(rolls=rolls, members=members),
                               ensure_ascii=False, separators=(',', ':')))
    return count, len(rolls)


def shared_rolls(source, output):
    years = defaultdict(list)
    for p in (source / 'archive/records').glob('*/*.json'):
        years[p.stem].append(p)
    jobs = [(paths, False, output / f'rolls/modern/{year}.json')
            for year, paths in years.items()]
    for folder in (source / 'archive/historical').glob('*/*'):
        if folder.is_dir():
            jobs.append((list(folder.glob('*.json')), True,
                         output / f'rolls/{folder.parent.name}/{folder.name}.json'))
    with ProcessPoolExecutor(max_workers=5) as pool:
        results = list(pool.map(compact, jobs))
    print(f'{sum(r[0] for r in results):,} member records verified, '
          f'{sum(r[1] for r in results):,} shared roll calls in {len(jobs)} files')


if __name__ == '__main__':
    source, output = map(Path, sys.argv[1:3])
    if '--rolls-only' not in sys.argv:
        stage(source, output)
    shared_rolls(source, output)

"""Upload public gzipped JSON through the local Wrangler development preview."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import gzip
import hashlib
import http.client
import json
from pathlib import Path
import re
import struct
import threading
import time
from urllib.parse import urlencode

PREFIX = 'v1/'
state = threading.local()


class SplitBatch(Exception):
    pass


def request(body=None, cursor=None, split=False):
    for attempt in range(8):
        try:
            if not hasattr(state, 'connection'):
                state.connection = http.client.HTTPConnection('127.0.0.1', port, timeout=120)
            path = '/?' + urlencode({'cursor':cursor}) if cursor else '/'
            headers = {'X-Upload-Key':upload_key,
                       'Content-Type':'application/octet-stream'}
            state.connection.request('POST' if body else 'GET', path, body, headers)
            response = state.connection.getresponse()
            raw = response.read()
            if response.status == 200:
                return json.loads(raw)
            if split and response.status == 503 and b'1102' in raw:
                raise SplitBatch()
            raise RuntimeError(f'Status {response.status}: {raw[:180]!r}')
        except (OSError, http.client.HTTPException, RuntimeError) as e:
            if hasattr(state, 'connection'):
                state.connection.close()
                del state.connection
            if attempt == 7:
                raise
            if attempt >= 2:
                print('Retrying', e, flush=True)
            time.sleep(min(20, 2**attempt))


def upload(batch):
    entries = []
    data = bytearray()
    for path in batch:
        name = PREFIX + path.relative_to(root).as_posix()
        raw = gzip.compress(path.read_bytes(), compresslevel=5, mtime=0)
        entry = [name, len(data), len(raw)]
        if PREFIX != 'v1/':
            entry.append(hashlib.sha256(raw).hexdigest())
        entries.append(entry)
        data.extend(raw)
    header = json.dumps(entries, separators=(',', ':')).encode()
    try:
        response = request(struct.pack('<I', len(header)) + header + data, split=len(entries) > 1)
    except SplitBatch:
        mid = len(batch) // 2
        return upload(batch[:mid]) + upload(batch[mid:])
    if response['written'] != len(batch):
        raise RuntimeError('Partial batch')
    return entries


def inventory():
    cursor = None
    items = {}
    while True:
        page = request(cursor=cursor)
        if page.get('prefix', 'v1/') != PREFIX:
            raise ValueError('Preview worker is configured for another release prefix')
        items.update(page['items'])
        cursor = page.get('cursor')
        if not cursor:
            return items


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('source', type=Path)
    parser.add_argument('--prefix', default='v1')
    parser.add_argument('--key-file', type=Path, default=Path('worker/.dev.vars'))
    parser.add_argument('--port', type=int, default=8789)
    parser.add_argument('--jobs', type=int, default=8)
    parser.add_argument('--test', action='store_true')
    parser.add_argument('--verify', action='store_true')
    args = parser.parse_args()
    port = args.port
    if not re.fullmatch(r'v1|update-[a-z0-9-]+', args.prefix):
        parser.error('Expected v1 or update-[a-z0-9-]+ for the R2 prefix')
    PREFIX = args.prefix + '/'
    settings = dict(line.split('=', 1) for line in args.key_file.read_text().splitlines()
                    if '=' in line and not line.startswith('#'))
    upload_key = settings['UPLOAD_KEY'].strip().strip('"').strip("'")
    root = args.source
    if args.test:
        print(request().keys(), flush=True)
        print(upload([root/'maps/house/passage/118/sign.json']))
        raise SystemExit
    paths = sorted(root.rglob('*.json'))
    if not paths:
        raise ValueError('No data')
    existing = inventory()
    print(len(paths), 'local files,', len(existing), 'remote files', flush=True)
    remaining = [p for p in paths if PREFIX + p.relative_to(root).as_posix() not in existing]
    if args.verify:
        if remaining or len(paths) != len(existing):
            raise RuntimeError(f'{len(remaining)} missing files')
        def check_size(path):
            name = PREFIX + path.relative_to(root).as_posix()
            raw = gzip.compress(path.read_bytes(), compresslevel=5, mtime=0)
            expected = len(raw)
            if PREFIX != 'v1/':
                expected = [len(raw), hashlib.sha256(raw).hexdigest()]
            if existing[name] != expected:
                raise ValueError(f'Unexpected compressed object metadata for {name}')
            return len(raw)
        with ThreadPoolExecutor(max_workers=args.jobs) as pool:
            total = sum(pool.map(check_size, paths))
        print(f'All object keys and sizes verified, {total:,} bytes')
        raise SystemExit
    batches, current, size = [], [], 0
    for p in remaining:
        if current and (len(current) == 20 or size + p.stat().st_size > 1800000):
            batches.append(current)
            current, size = [], 0
        current.append(p)
        size += p.stat().st_size
    if current:
        batches.append(current)
    count = 0
    start = time.monotonic()
    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        for i, entries in enumerate(pool.map(upload, batches)):
            count += len(entries)
            if i % 50 == 0:
                print(count, '/', len(remaining), 'uploaded in', round(time.monotonic()-start), 's', flush=True)
    print(count, 'uploaded')

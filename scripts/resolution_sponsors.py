"""Read one roll_bills.bill_id per line and emit a resolution sponsor index."""
import csv
import json
import sys
import zipfile
import xml.etree.ElementTree as ET
from pathlib import Path
from functools import lru_cache

root = Path(sys.argv[1])
people = {}
for roster in sys.argv[2:]:
    for person in json.loads(Path(roster).read_text()):
        for key in ('bioguide', 'thomas'):
            if key in person['id']:
                people[person['id'][key]] = person


@lru_cache(maxsize=1)
def historical(congress):
    archive = zipfile.ZipFile(root / f'spectrums-bills{congress}.zip')
    files = {'/'.join(f.split('/')[-4:]): f for f in archive.namelist()
             if f.endswith('/data.json') and 'bills/' in f and '__MACOSX' not in f}
    return archive, files


@lru_cache(maxsize=1)
def modern(congress, kind):
    return zipfile.ZipFile(root / f'BILLSTATUS-{congress}-{kind}.zip')


def sponsor(key):
    congress, kind, num = key.split('-')
    if int(congress) <= 115:
        archive, files = historical(congress)
        bill = json.loads(archive.read(files[f'bills/{kind}/{kind}{num}/data.json']))
        entry = bill.get('sponsor') or {}
        identifier = entry.get('bioguide_id') or entry.get('thomas_id')
        date = bill['introduced_at'][:10]
    else:
        archive = modern(congress, kind)
        bill = ET.fromstring(archive.read(f'BILLSTATUS-{congress}{kind}{num}.xml')).find('bill')
        identifier = bill.findtext('sponsors/item/bioguideId')
        date = bill.findtext('introducedDate')
    # The older House identifier for Toomey predates his Senate identifier.
    if key == '107-hres-438' and identifier == '01594':
        identifier = 'T000461'
    person = people[identifier]
    name = person['name']
    full = name.get('official_full') or name['first'] + ' ' + name['last']
    term = next(t for t in person['terms'] if t['start'] <= date <= t['end']
                and t['type'] == ('rep' if kind.startswith('h') else 'sen'))
    party = term['party']
    for period in term.get('party_affiliations', []):
        if period['start'] <= date <= period['end']:
            party = period['party']
    title = 'Sen.' if kind.startswith('s') else 'Rep.'
    if title == 'Rep.' and term['state'] in ('DC','AS','VI','GU','MP','PR'):
        title = 'Resident Commissioner' if term['state'] == 'PR' else 'Del.'
    return f"{title} {full} ({party[0]}-{term['state']})"


writer = csv.writer(sys.stdout, lineterminator='\n')
writer.writerow(['key', 'name'])
# These debt-limit resolutions were generated automatically under House Rule XXVIII.
automatic = {'108-hjres-51', '109-hjres-47', '110-hjres-43', '111-hjres-45'}
for key in sorted(set(line.strip() for line in sys.stdin)):
    if key in automatic:
        continue
    writer.writerow([key, sponsor(key)])

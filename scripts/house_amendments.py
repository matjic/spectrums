"""Build the House amendment index from a psql CSV export and BILLSTATUS ZIPs."""
import csv
import re
import sys
import xml.etree.ElementTree as ET
import zipfile
from collections import defaultdict
from pathlib import Path

QUERY = """SELECT k.bill_id, r.action_date, r.number, r.result
FROM rolls r JOIN roll_bills k USING(version_id)
WHERE r.chamber='house' AND r.question LIKE 'On Agreeing to the Amendment%'
ORDER BY r.action_date, r.number"""


def description(amendment):
    # The two fields sometimes trade places, and one can contain floor text.
    texts = [' '.join(amendment.findtext(field, '').split())
             for field in ('description', 'purpose')]
    for text in texts:
        short = re.sub(
            r'^(?:An amendment(?: (?:numbered|No\.) \d+ printed in (?:(?:Part \w+ of )?House Report \d+-\d+|the Congressional Record))?|Amendment sought) to ',
            '', text, flags=re.I)
        if short and short != text:
            return short[0].upper() + short[1:]
        if text.startswith('Amendment ') and not text.startswith('Amendment No.'):
            return text
    for text in texts:
        if text.startswith(('An amendment', 'Amendment')):
            return text
    return (texts[0] or texts[1]).replace(' \\ ', ' ')


def sponsor(amendment):
    name = amendment.findtext('sponsors/item/fullName') or amendment.findtext('sponsors/item/name')
    prefix, last, first, state = re.fullmatch(
        r'(Resident Commissioner|Rep\.|Del\.) (.+?), (.+?) \[(.-\w\w).*\]', name).groups()
    return f'{prefix} {first} {last} ({state})'


def references(amendment, congress):
    for vote in amendment.findall('actions//recordedVote'):
        if vote.findtext('chamber') == 'House' and vote.findtext('congress') == congress:
            year = 1786 + 2 * int(congress) + int(vote.findtext('sessionNumber'))
            yield year, int(vote.findtext('rollNumber')), None, None
    # Some older files only have a roll number in the final disposition.
    action = amendment.findtext('latestAction/text', '')
    match = re.search(r' (Failed|Agreed to) by .*\(Roll [nN]o\. (\d+)\)', action)
    if match and action.startswith('On agreeing to '):
        date = amendment.findtext('latestAction/actionDate')
        yield int(date[:4]), int(match[2]), date, match[1]


def build(rows, roots):
    bills = defaultdict(lambda: defaultdict(dict))
    for bill, date, roll, result in rows:
        congress, kind, number = bill.split('-')
        bills[congress, kind][number][int(date[:4]), int(roll)] = (date, result)
    matches = defaultdict(set)
    for (congress, kind), numbers in sorted(bills.items()):
        if int(congress) < 108:
            continue
        filename = f'BILLSTATUS-{congress}-{kind}.zip'
        path = next((root / filename for root in roots if (root / filename).exists()), None)
        if not path:
            raise FileNotFoundError(filename)
        with zipfile.ZipFile(path) as archive:
            for number, rolls in numbers.items():
                bill = f'{congress}-{kind}-{number}'
                xml = ET.fromstring(archive.read(f'BILLSTATUS-{congress}{kind}{number}.xml'))
                for a in xml.findall('bill/amendments/amendment'):
                    if a.findtext('type', '').upper() != 'HAMDT':
                        continue
                    for year, roll, date, result in references(a, congress):
                        if (year, roll) not in rolls:
                            continue
                        if date and rolls[year, roll] != (date, result):
                            continue
                        matches[year, roll].add((bill, int(a.findtext('number')), sponsor(a), description(a)))
    for key, choices in sorted(matches.items()):
        if len(choices) != 1:
            raise ValueError(f'Ambiguous match for {key}')
        row, = choices
        if row[-1]:
            yield (*key, *row)


if __name__ == '__main__':
    if sys.argv[1:] == ['--sql']:
        print(QUERY)
    else:
        writer = csv.writer(sys.stdout, lineterminator='\n')
        writer.writerow(['year', 'roll', 'bill', 'number', 'sponsor', 'description'])
        writer.writerows(build(csv.reader(sys.stdin), list(map(Path, sys.argv[1:]))))

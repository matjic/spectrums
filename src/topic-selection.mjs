const kinds = ["passage", "amendment", "resolution", "procedure", "nomination", "veto", "other"];
const fold = value => (value || "").trim().toLowerCase();
const order = (left, right) => left.id < right.id ? -1 : Number(left.id > right.id);

export function normalizeTopicSelection(chamber, types, topic) {
  if (chamber !== "house" && chamber !== "senate") throw Error("Unknown chamber");
  const selected = new Set(types.split(","));
  if ([...selected].some(type => !kinds.includes(type))) throw Error("Unknown vote type");
  const filter = JSON.parse(topic);
  if (!Array.isArray(filter.subjects) || filter.subjects.length > 32) throw Error("Invalid topic subjects");
  const area = fold(filter.area);
  const subjects = [...new Set(filter.subjects.map(fold))].sort();
  const all = subjects.length > 1 && Boolean(filter.all);
  return {chamber, types: kinds.filter(type => selected.has(type)), topic: {area, subjects, all}};
}

function matches(bill, topic) {
  if (topic.area && (bill.area || "").toLowerCase() !== topic.area) return false;
  if (!topic.subjects.length) return true;
  const tags = new Set(bill.subjects.map(tag => tag.toLowerCase()));
  return topic.all ? topic.subjects.every(tag => tags.has(tag)) : topic.subjects.some(tag => tags.has(tag));
}

function rosterParty(party) {
  switch (party) {
    case "Democrat":
    case "Democratic": return "D";
    case "Republican": return "R";
    case "Independent": return "I";
    default: return party;
  }
}

// Exported rolls use chronological positions even though the model groups bills
// by type. Read only the selected positions, preserving changes of affiliation.
function* selectedCasts(member, positions, selectedIds) {
  if (member.casts) {
    // The live parity check can also consume the Rust export before packing.
    for (const [version, index, choice] of member.casts) {
      if (!selectedIds.has(version)) continue;
      yield [version, index, choice === "Yea" || choice === "Aye" ? 1 : choice === "Nay" || choice === "No" ? -1 : 0];
    }
    return;
  }
  for (const [position, version] of positions) {
    const code = member.votes.charCodeAt(position) - 65;
    if (code < 0) continue;
    yield [version, Math.floor(code / 3), [0, 1, -1][code % 3]];
  }
}

export function prepareTopicData(source, selection) {
  const available = Object.fromEntries(kinds.map(kind => [kind, 0]));
  const selectedTypes = new Set(selection.types);
  const bills = [];
  for (const bill of source.bills) {
    if (!matches(bill, selection.topic)) continue;
    available[bill.kind]++;
    if (selectedTypes.has(bill.kind)) bills.push(bill);
  }

  const selectedIds = new Set(bills.map(bill => bill.version_id));
  const positions = [...source.bills].sort((a, b) => a.year - b.year || a.number - b.number)
    .map((bill, i) => [i, bill.version_id]).filter(([, version]) => selectedIds.has(version));
  const castMembers = [];
  for (const member of source.people) {
    let person;
    const votes = new Map();
    for (const [version, index, vote] of selectedCasts(member, positions, selectedIds)) {
      const [name, state, party] = member.metadata[index];
      person ??= {id: member.id, name, state, party};
      person.party = party;
      if (vote) votes.set(version, [vote, party === "R" ? 1 : party === "D" ? -1 : 0]);
    }
    if (person) castMembers.push({person, votes});
  }
  castMembers.sort((left, right) => order(left.person, right.person));

  const informative = bills.filter(bill => {
    let yes = 0, no = 0;
    for (const {votes} of castMembers) {
      const vote = votes.get(bill.version_id)?.[0];
      if (vote === 1) yes++;
      if (vote === -1) no++;
    }
    return yes + no > 0 && Math.min(yes, no) * 20 >= yes + no;
  });
  const fittedIds = new Set(informative.map(bill => bill.version_id));
  const fitted = castMembers.filter(({votes}) => [...votes.keys()].some(id => fittedIds.has(id)));
  const people = fitted.map(({person}) => person);
  const projectedIds = new Set(people.map(person => person.id));
  const extra = new Map(castMembers
    .filter(({person, votes}) => votes.size && !projectedIds.has(person.id))
    .map(({person}) => [person.id, person]));
  for (const member of source.roster) {
    if (!projectedIds.has(member.id) && !extra.has(member.id)) {
      extra.set(member.id, {...member, party: rosterParty(member.party)});
    }
  }

  return {
    available,
    original: [bills.length, castMembers.length],
    people,
    extra: [...extra.values()].sort(order),
    bills: informative.map(bill => ({
      ...bill,
      choices: Int8Array.from(fitted, ({votes}) => votes.get(bill.version_id)?.[0] ?? 0),
      parties: Int8Array.from(fitted, ({votes}) => votes.get(bill.version_id)?.[1] ?? 0),
    })),
    congress_rolls: source.congress_rolls,
    congress_votes: new Map(Object.entries(source.congress_votes)),
  };
}

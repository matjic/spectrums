const stateCodes = new Set(
  'ak al ar az ca co ct de fl ga hi ia id il in ks ky la ma md me mi mn mo ms mt nc nd ne nh nj nm nv ny oh ok or pa ri sc sd tn tx ut va vt wa wi wv wy as dc gu mp pr vi xx'.split(' ')
);

const delegateJurisdictions = new Map([
  ['AS', 'American Samoa'],
  ['DC', 'District of Columbia'],
  ['GU', 'Guam'],
  ['MP', 'Northern Mariana Islands'],
  ['PR', 'Puerto Rico'],
  ['VI', 'U.S. Virgin Islands'],
]);

export function jurisdictionLabel(member) {
  const code = member.jurisdiction ?? member.state;
  return delegateJurisdictions.get(code) ?? code;
}

function normalize(value) {
  return value.normalize('NFD').replace(/\p{M}/gu, '').replace(/[’‘]/g, "'").toLowerCase();
}

export function buildRoster({votes, evidence}) {
  const [amendment, passage] = votes;
  const passageChoices = new Map(passage.casts.map(cast => [cast.id, cast.choice]));
  const evidenceByMember = new Map();
  for (const item of evidence) {
    if (!evidenceByMember.has(item.member_id)) evidenceByMember.set(item.member_id, []);
    evidenceByMember.get(item.member_id).push(item);
  }

  return amendment.casts.map(cast => {
    const items = evidenceByMember.get(cast.id) ?? [];
    return {
      ...cast,
      display: cast.full_name || items[0]?.speaker || cast.name,
      passage: passageChoices.get(cast.id) ?? null,
      items,
    };
  });
}

export function matchesMember(member, query) {
  const term = normalize(query.trim());
  if (stateCodes.has(term)) {
    return [member.state, member.jurisdiction].some(code => code?.toLowerCase() === term);
  }
  return normalize(member.display).includes(term)
    || normalize(member.name).includes(term)
    || normalize(jurisdictionLabel(member)).includes(term)
    || normalize(member.id) === term;
}

export function searchEvidence(evidence, query, kind = '') {
  const terms = normalize(query.trim()).split(/\s+/u).filter(Boolean);
  return evidence.filter(item => {
    if (kind && item.kind !== kind) return false;
    const record = normalize(
      [item.speaker, item.date, item.event_id, item.member_id, item.locator, item.summary].join(' ')
    );
    return terms.every(term => record.includes(term));
  });
}

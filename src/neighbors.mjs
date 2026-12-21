const requests = new WeakMap();
const cache = new Map();
const percent = new Intl.NumberFormat("en", { style: "percent", maximumFractionDigits: 1 });
const number = new Intl.NumberFormat("en");
const parties = new Map([["D", "Democrat"], ["R", "Republican"], ["I", "Independent"]]);

function append(parent, tag, text) {
  const node = parent.ownerDocument.createElement(tag);
  if (text !== undefined) node.textContent = text;
  parent.append(node);
  return node;
}

export async function fetchNeighbors(congress, memberId, chamber = "house") {
  const period = encodeURIComponent(congress);
  const member = encodeURIComponent(memberId);
  const selectedChamber = encodeURIComponent(chamber);
  const url = globalThis.document?.documentElement.dataset.static === "1"
    ? `/panels/${selectedChamber}/neighbors/${period}/${member}.json`
    : `/archive/spectrum/${period}/neighbors/${member}?chamber=${selectedChamber}`;
  if (!cache.has(url)) {
    const pending = fetch(url).then((response) => {
      if (response.status === 404) return null;
      if (!response.ok) throw new Error("Neighbor request failed");
      return response.json();
    });
    cache.set(url, pending);
    pending.catch(() => cache.delete(url));
  }
  return cache.get(url);
}

function renderNeighbors(container, status, congress, navigate, data, chamber) {
  if (data === null) {
    status.textContent = "Cross-party comparisons are unavailable for this member.";
    return;
  }
  const { rolls, neighbors } = data;
  if (neighbors.length === 0) {
    status.textContent = "No eligible members with a different affiliation shared a yes-or-no vote.";
    return;
  }

  const chamberName = chamber === "senate" ? "Senate" : "House";
  status.textContent = `Ranked by agreement on shared yes-or-no votes among ${number.format(rolls)} eligible ${chamberName} passage bills. Coverage can vary by pair.`;
  const list = append(container, "ol");
  for (const peer of neighbors) {
    const row = append(list, "li");
    const button = append(row, "button", peer.name);
    button.type = "button";
    button.addEventListener("click", () => navigate(congress, peer.id));
    const agreement = percent.format(peer.agree / peer.shared);
    const fraction = `${number.format(peer.agree)} of ${number.format(peer.shared)} shared votes`;
    const affiliation = parties.get(peer.party) ?? (peer.party ? `Affiliation ${peer.party}` : "Unknown affiliation");
    append(row, "span", ` · ${affiliation} · ${peer.state} · ${agreement} (${fraction})`);
  }
  append(container, "p", "Affiliations use each member’s latest affiliation in the passage vote records. Agreement can include support for widely backed bills and can change with the bills selected.").className = "note";
}

export function showNeighbors(container, congress, memberId, navigate, preloaded, chamber = "house") {
  requests.delete(container);
  container.replaceChildren();
  if (!memberId) return;

  append(container, "h3", "Cross-party voting neighbors");
  const status = append(container, "p");
  status.className = "note";
  status.setAttribute("role", "status");

  if (preloaded !== undefined) {
    renderNeighbors(container, status, congress, navigate, preloaded, chamber);
    return;
  }

  status.textContent = "Loading cross-party voting agreement…";
  const request = fetchNeighbors(congress, memberId, chamber);
  requests.set(container, request);
  return request.then((data) => {
    if (requests.get(container) === request) {
      renderNeighbors(container, status, congress, navigate, data, chamber);
    }
  }).catch(() => {
    if (requests.get(container) === request) {
      status.textContent = "Cross-party comparisons could not be loaded.";
    }
  }).finally(() => {
    if (requests.get(container) === request) requests.delete(container);
  });
}

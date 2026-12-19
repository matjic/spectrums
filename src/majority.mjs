// Each entry gives the last Congress (inclusive) of a run. Use the chamber's
// published division, independent of the selected votes and participating members.
// https://history.house.gov/Institution/Party-Divisions/Party-Divisions/
// https://history.house.gov/Institution/Presidents-Coinciding/Party-Government/
// https://www.senate.gov/about/parties-leadership/party-division.shtml
const divisions = {
  house: [
    [2, "Pro-Administration Party"], [3, "Anti-Administration Party"],
    [4, "Democratic-Republican Party"], [6, "Federalist Party"],
    [17, "Democratic-Republican Party"], [18, "Adams-Clay Republican Party"],
    [19, "Adams Party"], [24, "Jackson Party"],
    [26, "D"], [27, "Whig Party"], [29, "D"], [30, "Whig Party"],
    [33, "D"], [34, "Opposition Party"], [35, "D"], [43, "R"],
    [46, "D"], [47, "R"], [50, "D"], [51, "R"], [53, "D"], [61, "R"],
    [65, "D"], [71, "R"], [79, "D"], [80, "R"], [82, "D"], [83, "R"],
    [103, "D"], [109, "R"], [111, "D"], [115, "R"], [117, "D"], [119, "R"]
  ],
  senate: [
    [3, "Pro-Administration Party"], [6, "Federalist Party"],
    [17, "Democratic-Republican Party"], [18, "Jackson & Crawford Republicans"],
    [22, "Jackson Party"], [24, "Anti-Jacksonians"],
    [26, "D"], [28, "Whig Party"], [36, "D"], [45, "R"], [46, "D"],
    [52, "R"], [53, "D"], [62, "R"], [65, "D"], [72, "R"], [79, "D"],
    [80, "R"], [82, "D"], [83, "R"], [96, "D"], [99, "R"], [103, "D"],
    [109, "R"], [113, "D"], [116, "R"], [118, "D"], [119, "R"]
  ]
};

// Keep each historical faction's swatch consistent across chambers and filters.
export const partyColors = new Map([
  ["Pro-Administration Party", "#744499"], ["Anti-Administration Party", "#11646e"],
  ["Federalist Party", "#744499"], ["Democratic-Republican Party", "#11646e"],
  ["Adams-Clay Republican Party", "#744499"], ["Jackson Republican", "#11646e"],
  ["Crawford Republican Party", "#8a630d"], ["Jackson & Crawford Republicans", "#47733b"],
  ["Adams Party", "#744499"], ["Jackson Party", "#11646e"],
  ["Anti-Jacksonians", "#744499"], ["Whig Party", "#8a630d"],
  ["Opposition Party", "#744499"]
]);

const notes = {
  house: {
    18: "House plurality", 31: "House plurality", 34: "House plurality",
    65: "House control by coalition"
  },
  senate: {
    18: "Senate majority coalition",
    24: "Opening Senate majority, later Jacksonian",
    107: "Senate majority between two Democratic periods",
    117: "Senate majority from January 20, 2021"
  }
};

export function chamberMajority(chamber, congress) {
  if (!Number.isInteger(congress) || congress < 1) return null;
  const run = divisions[chamber]?.find(([last]) => congress <= last);
  if (!run) return null;
  const party = run[1];
  const color = party === "D" ? "#2563eb" : party === "R" ? "#dc2626" : partyColors.get(party);
  const label = notes[chamber][congress] ?? (chamber === "house" ? "House majority" : "Senate majority");
  return {party, color, label};
}

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, ensure};
use chrono::{Datelike, NaiveDate};
use serde::Deserialize;
use sqlx::PgPool;

#[derive(Deserialize)]
struct Legislator {
    id: Identifier,
    name: Name,
}

#[derive(Deserialize)]
struct Identifier {
    bioguide: String,
}

#[derive(Deserialize)]
struct Name {
    first: String,
    last: String,
    middle: Option<String>,
    nickname: Option<String>,
    official_full: Option<String>,
}

pub(super) struct Roster {
    congress: i32,
    chamber: String,
    surnames: HashMap<String, Vec<Candidate>>,
}

struct Candidate {
    bioguide: String,
    state: String,
    given_names: HashSet<String>,
}

pub(super) async fn roster(pool: &PgPool, chamber: &str, date: &str) -> Result<Roster> {
    let date = NaiveDate::parse_from_str(date, "%Y-%m-%d").context("invalid directory date")?;
    let opening_year = date.year() - i32::from(date.year() % 2 == 0);
    let congress_start = format!("{opening_year:04}-01-03");
    let congress_end = format!("{:04}-01-03", opening_year + 2);
    let terms: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT DISTINCT version_id, bioguide, state
         FROM member_terms WHERE chamber = $1 AND start_date < $3::text::date AND end_date > $2::text::date",
    )
    .bind(chamber)
    .bind(congress_start)
    .bind(congress_end)
    .fetch_all(pool)
    .await?;
    ensure!(!terms.is_empty(), "no {chamber} roster available on {date}");
    let versions: Vec<i64> = terms.iter().map(|(version, _, _)| *version).collect();
    let sources: Vec<(i64, Vec<u8>)> =
        sqlx::query_as("SELECT id, payload FROM source_versions WHERE id = ANY($1)")
            .bind(versions)
            .fetch_all(pool)
            .await?;
    let mut roster = Roster {
        congress: (opening_year - 1789) / 2 + 1,
        chamber: chamber.to_owned(),
        surnames: HashMap::new(),
    };
    for (version, payload) in sources {
        let members: Vec<Legislator> =
            serde_json::from_slice(&payload).context("parse directory matching roster")?;
        let names: HashMap<_, _> = members
            .into_iter()
            .map(|member| (member.id.bioguide, member.name))
            .collect();
        for (_, bioguide, state) in terms.iter().filter(|(id, _, _)| *id == version) {
            let name = names
                .get(bioguide)
                .with_context(|| format!("missing roster name for {bioguide}"))?;
            roster.insert(bioguide, state, name);
        }
    }
    Ok(roster)
}

impl Roster {
    fn insert(&mut self, bioguide: &str, state: &str, name: &Name) {
        let surname = normalize(&name.last);
        let mut given_names = HashSet::new();
        given_names.insert(normalize(&name.first));
        if let Some(middle) = &name.middle {
            given_names.insert(normalize(middle));
            given_names.insert(normalize(&format!("{} {middle}", name.first)));
            if let Some(initial) = middle.chars().next() {
                given_names.insert(normalize(&format!("{} {initial}", name.first)));
            }
        }
        if let Some(nickname) = &name.nickname {
            given_names.insert(normalize(nickname));
            if let Some(middle) = &name.middle {
                given_names.insert(normalize(&format!("{} {middle} {nickname}", name.first)));
            }
        }
        if let Some(full) = &name.official_full {
            let full = normalize(full);
            if let Some((given, _)) = full.rsplit_once(&surname) {
                given_names.insert(given.to_owned());
            }
        }
        if bioguide == "N000180" {
            given_names.insert("eben".to_owned());
            given_names.insert("ebenjamin".to_owned());
        }
        // These members appear under earlier surnames in the directories.
        let earlier_surname = match bioguide {
            "B001228" => Some("bono"),
            "H001037" => Some("herseth"),
            "M001159" => Some("mcmorris"),
            _ => None,
        };
        for surname in std::iter::once(surname.as_str()).chain(earlier_surname) {
            self.surnames
                .entry(surname.to_owned())
                .or_default()
                .push(Candidate {
                    bioguide: bioguide.to_owned(),
                    state: state.to_owned(),
                    given_names: given_names.clone(),
                });
        }
    }

    pub(super) fn resolve(&self, label: &str) -> Option<String> {
        let (name, state) = split_state(label.trim().trim_matches(['[', ']']))?;
        let (surname, given) = name.split_once(',').unwrap_or((name, ""));
        let given = normalize(given.trim().trim_end_matches(", Jr."));
        // The committee rosters in the same directories give full names for
        // these abbreviated assignments (House or Senate Committees sections).
        let documented_id = match (self.congress, self.chamber.as_str(), name) {
            (107, "house", "Shuster") => Some("S001154"),
            (107, "house", "Wilson") => Some("W000789"),
            (110, "house", "Carson") => Some("C000191"),
            (110, "house", "Edwards") => Some("E000063"),
            (111, "house", "Graves") => Some("G000546"),
            (111, "senate", "Brown") => Some("B000944"),
            (111, "senate", "Kirk") => Some("K000374"),
            _ => None,
        };
        let mut candidates = self.surnames.get(&normalize(surname))?.iter().filter(|c| {
            documented_id.is_none_or(|id| c.bioguide == id)
                && state.is_none_or(|state| c.state == state)
                && (given.is_empty() || c.given_names.contains(&given))
        });
        let candidate = candidates.next()?;
        candidates
            .all(|other| candidate.bioguide == other.bioguide)
            .then(|| candidate.bioguide.clone())
    }
}

fn normalize(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ñ' => 'n',
            'ó' => 'o',
            'ú' => 'u',
            _ => c,
        })
        .collect()
}

fn split_state(label: &str) -> Option<(&str, Option<&'static str>)> {
    let label = label.trim_end_matches(", of").trim_end_matches(',');
    if let Some((name, state)) = label.split_once(" of ") {
        return Some((name.trim_end_matches(','), Some(state_code(state)?)));
    }
    if let Some((name, qualification)) = label.rsplit_once(',')
        && let Some(state) = state_code(qualification.trim())
    {
        return Some((name, Some(state)));
    }
    Some((label, None))
}

fn state_code(name: &str) -> Option<&'static str> {
    Some(match name {
        "Alabama" => "AL",
        "Alaska" => "AK",
        "American Samoa" => "AS",
        "Arizona" => "AZ",
        "Arkansas" => "AR",
        "California" => "CA",
        "Colorado" => "CO",
        "Connecticut" => "CT",
        "Delaware" => "DE",
        "District of Columbia" => "DC",
        "Florida" => "FL",
        "Georgia" => "GA",
        "Guam" => "GU",
        "Hawaii" => "HI",
        "Idaho" => "ID",
        "Illinois" => "IL",
        "Indiana" => "IN",
        "Iowa" => "IA",
        "Kansas" => "KS",
        "Kentucky" => "KY",
        "Louisiana" => "LA",
        "Maine" => "ME",
        "Maryland" => "MD",
        "Massachusetts" => "MA",
        "Michigan" => "MI",
        "Minnesota" => "MN",
        "Mississippi" => "MS",
        "Missouri" => "MO",
        "Montana" => "MT",
        "Nebraska" => "NE",
        "Nevada" => "NV",
        "New Hampshire" => "NH",
        "New Jersey" => "NJ",
        "New Mexico" => "NM",
        "New York" => "NY",
        "North Carolina" => "NC",
        "North Dakota" => "ND",
        "Northern Mariana Islands" => "MP",
        "Ohio" => "OH",
        "Oklahoma" => "OK",
        "Oregon" => "OR",
        "Pennsylvania" => "PA",
        "Puerto Rico" => "PR",
        "Rhode Island" => "RI",
        "South Carolina" => "SC",
        "South Dakota" => "SD",
        "Tennessee" => "TN",
        "Texas" => "TX",
        "Utah" => "UT",
        "Vermont" => "VT",
        "Virgin Islands" => "VI",
        "Virginia" => "VA",
        "Washington" => "WA",
        "West Virginia" => "WV",
        "Wisconsin" => "WI",
        "Wyoming" => "WY",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambiguous_surnames_require_supporting_evidence() {
        let mut roster = Roster {
            chamber: "house".into(),
            congress: 110,
            surnames: HashMap::new(),
        };
        for (id, state, first) in [("A", "OR", "John"), ("B", "WA", "James")] {
            roster.insert(
                id,
                state,
                &Name {
                    first: first.into(),
                    last: "Smith".into(),
                    middle: None,
                    nickname: None,
                    official_full: None,
                },
            );
        }
        assert_eq!(roster.resolve("Smith"), None);
        assert_eq!(roster.resolve("Smith, of Oregon").as_deref(), Some("A"));
        assert_eq!(
            roster
                .resolve("Smith, James, Jr., of Washington")
                .as_deref(),
            Some("B")
        );
        assert_eq!(roster.resolve("Smith, John, of Washington"), None);
    }
}

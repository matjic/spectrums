// The Clerk's amendment-num is a sequence within a measure. It can differ
// from the number printed in the Rules Committee report. Key by roll instead.
use super::VoteDetails;
use std::{collections::HashMap, sync::LazyLock};

struct Amendment {
    bill: String,
    description: String,
    sponsor: String,
    source: String,
}

static AMENDMENTS: LazyLock<HashMap<(i32, i32), Amendment>> = LazyLock::new(|| {
    let mut index = HashMap::new();
    let mut reader =
        csv::Reader::from_reader(&include_bytes!("../../data/house-amendments.csv")[..]);
    for record in reader.deserialize::<(i32, i32, String, i32, String, String)>() {
        let (year, roll, bill, number, sponsor, description) = record.expect("invalid amendment");
        let congress = bill.split_once('-').unwrap().0;
        let source = format!(
            "https://www.congress.gov/amendment/{congress}th-congress/house-amendment/{number}"
        );
        let amendment = Amendment {
            bill,
            description,
            sponsor,
            source,
        };
        assert!(index.insert((year, roll), amendment).is_none());
    }
    // The 107th Congress has Daily Digest citations instead of H.Amdt. IDs.
    let mut digest =
        csv::Reader::from_reader(&include_bytes!("../../data/house-amendments-107.csv")[..]);
    for row in digest.deserialize::<(i32, i32, String, String, String, String)>() {
        let (year, roll, bill, date, sponsor, description) =
            row.expect("invalid Daily Digest amendment");
        let source = if (year, roll) == (2001, 441) {
            "https://www.govinfo.gov/content/pkg/CREC-2001-11-15/pdf/CREC-2001-11-15-house.pdf"
                .to_owned()
        } else {
            format!(
                "https://www.govinfo.gov/content/pkg/CREC-{date}/pdf/CREC-{date}-dailydigest.pdf"
            )
        };
        let amendment = Amendment {
            bill,
            description,
            sponsor,
            source,
        };
        assert!(index.insert((year, roll), amendment).is_none());
    }
    index
});

fn lookup(year: i32, roll: i32, bill: &str) -> Option<(&'static str, &'static str, &'static str)> {
    // These floor votes appear in the bill actions, outside the amendment's
    // recordedVotes. Roll 394 was a second vote on H.Amdt. 217 (roll 357).
    match (year, roll, bill) {
        (2009, 394, "111-hr-2847") => return lookup(2009, 357, bill),
        (2009, 484, "111-hr-2965") => {
            return Some((
                "Replace the bill’s text with the committee’s version of the Enhancing Small Business Research and Innovation Act",
                "Committee of the Whole",
                "https://www.congress.gov/bill/111th-congress/house-bill/2965/all-actions",
            ));
        }
        (2015, 623, "114-hr-22") => {
            return Some((
                "Adopt the House changes to the Senate amendment to H.R. 22 in a single vote",
                "House amendments as a group",
                "https://www.congress.gov/bill/114th-congress/house-bill/22/all-actions",
            ));
        }
        _ => {}
    }
    let a = AMENDMENTS.get(&(year, roll)).filter(|a| a.bill == bill)?;
    Some(summary(year, roll).unwrap_or((&a.description, &a.sponsor, &a.source)))
}

pub(crate) fn annotate(row: &mut serde_json::Value, bill: &str) {
    if row["chamber"] != "house"
        || !row["question"]
            .as_str()
            .is_some_and(|q| q.starts_with("On Agreeing to the Amendment"))
    {
        return;
    }
    let date = row["action_date"].as_str().or_else(|| row["date"].as_str());
    if let Some(year) = date.and_then(|d| d.get(..4)).and_then(|y| y.parse().ok())
        && let Some(roll) = row["number"].as_i64().and_then(|n| i32::try_from(n).ok())
        && let Some((description, sponsor, source)) = lookup(year, roll, bill)
    {
        row["house_amendment"] =
            serde_json::json!({ "description": description, "sponsor": sponsor, "source": source });
    }
}

const DEFENSE: &str = "https://www.govinfo.gov/content/pkg/CREC-2025-07-17/pdf/CREC-2025-07-17-pt1-PgD754-2.pdf#page=2";

fn summary(year: i32, roll: i32) -> Option<(&'static str, &'static str, &'static str)> {
    let greene = "Rep. Marjorie Taylor Greene (R-GA)";
    Some(match (year, roll) {
        (2009, 406) => (
            "Apply four paired $1 million increases and decreases with no net change in funding",
            "Rep. David R. Obey (D-WI)",
            "https://www.govinfo.gov/link/crec/155/H/7017#page=38",
        ),
        (2025, 188) => (
            "Prevent intervening motions before the House vote on the Senate amendment to H.R. 1",
            "Rep. Virginia Foxx (R-NC)",
            "https://www.govinfo.gov/content/pkg/CREC-2025-07-02/pdf/CREC-2025-07-02-pt1-PgH3039-8.pdf#page=18",
        ),
        (2025, 204) => (
            "Eliminate Pentagon funding for overseas humanitarian, disaster and civic aid",
            greene,
            DEFENSE,
        ),
        (2025, 209) => (
            "Prohibit use of the bill’s funds for assistance to Ukraine",
            greene,
            DEFENSE,
        ),
        (2025, 210) => (
            "Prohibit assistance to the Lebanese Armed Forces",
            "Rep. Greg Steube (R-FL)",
            DEFENSE,
        ),
        (2025, 256) => (
            "Remove the authorization for overseas humanitarian, disaster and civic aid funding",
            greene,
            "https://rules.house.gov/sites/evo-subsites/rules.house.gov/files/documents/final-rule_hr3838hr3486_as-amended.pdf#page=6",
        ),
        _ => return None,
    })
}

// Older imports can lack the author field. Only use complete Clerk XML tags.
fn clerk_author(header: &[u8]) -> Option<String> {
    let xml = String::from_utf8_lossy(header);
    let (_, rest) = xml.split_once("<amendment-author>")?;
    let (name, _) = rest.split_once("</amendment-author>")?;
    let name = quick_xml::escape::unescape(name.trim()).ok()?;
    (!name.is_empty()).then(|| name.into_owned())
}

pub(super) fn details(row: &super::AdditionalRoll, year: i32) -> (String, VoteDetails) {
    let matched = row
        .bill_id
        .as_deref()
        .and_then(|id| lookup(year, row.number, id));
    let author = matched
        .map(|(_, author, _)| author.to_owned())
        .or_else(|| row.header.as_deref().and_then(clerk_author));
    let title = matched
        .map(|(text, _, _)| text.to_owned())
        .or_else(|| {
            row.description
                .clone()
                .filter(|s| !s.trim().is_empty() && s != &row.question)
        })
        .unwrap_or_else(|| match &author {
            Some(name) => name.clone(),
            None => row.question.clone(),
        });
    let parent = row.parent.clone().filter(|s| s != &title);
    let author = author.filter(|s| s != &title);
    (
        title,
        VoteDetails {
            bill_id: row.bill_id.clone(),
            parent,
            author,
            result: row.result.clone(),
            ayes: row.member_ayes,
            noes: row.member_noes,
            member_tie: None,
            source: matched.map(|(_, _, source)| source),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn official_descriptions_check_the_parent_and_preserve_reviewed_summaries() {
        let (title, sponsor, source) = lookup(2025, 255, "119-hr-3838").unwrap();
        assert_eq!(title, "Prohibit assistance to Ukraine.");
        assert!(sponsor.contains("Greene"));
        assert!(source.ends_with("/house-amendment/93"));
        assert!(lookup(2025, 255, "119-hr-4016").is_none());
        assert_eq!(lookup(2025, 204, "119-hr-4016"), summary(2025, 204));
        assert!(
            lookup(2017, 515, "115-hr-3354")
                .unwrap()
                .0
                .contains("Workplace Injuries")
        );
    }

    #[test]
    fn member_and_bill_views_only_enrich_house_amendments() {
        let mut row = serde_json::json!({"chamber":"house","question":"On Agreeing to the Amendment","number":394,"action_date":"2009-06-18"});
        annotate(&mut row, "111-hr-2847");
        assert!(
            row["house_amendment"]["description"]
                .as_str()
                .unwrap()
                .contains("DNA Backlog")
        );
        let mut senate = serde_json::json!({"chamber":"senate","question":"On Agreeing to the Amendment","number":394,"date":"2009-06-18"});
        annotate(&mut senate, "111-hr-2847");
        assert!(senate.get("house_amendment").is_none());
    }

    #[test]
    fn digest_uses_legislative_date_even_after_midnight() {
        let (title, name, source) = lookup(2002, 26, "107-hr-2356").unwrap();
        assert!(title.contains("Exempt"));
        assert!(name.contains("Sam Johnson"));
        assert!(source.contains("2002-02-13"));
        assert_eq!(
            AMENDMENTS
                .values()
                .filter(|a| a.bill.starts_with("107-"))
                .count(),
            220
        );
    }

    #[test]
    fn reads_author_instead_of_using_the_sequence_number() {
        assert_eq!(
            clerk_author(include_bytes!("../../data/roll114.xml")).unwrap(),
            "Biggs of Arizona Amendment No. 1"
        );
        assert!(clerk_author(b"<amendment-author>truncated").is_none());
    }
    #[test]
    fn roll_and_year_distinguish_repeated_amendment_numbers() {
        assert_ne!(summary(2025, 210), summary(2025, 256));
        assert!(summary(2026, 210).is_none());
    }
}

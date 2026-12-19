use super::{Cast, Roll, legacy};
use anyhow::{Context, Result, bail, ensure};
use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, de::DeserializeOwned};
use std::collections::{BTreeMap, HashMap, HashSet};

type RollKey = (i32, i32);

#[derive(Deserialize)]
struct Metadata {
    congress: i32,
    chamber: String,
    date: NaiveDate,
    question: String,
    result: String,
    description: Option<String>,
    legislation_type: Option<String>,
    legislation_number: Option<String>,
    yea_count: usize,
    nay_count: usize,
    present_count: usize,
    not_voting_count: usize,
    source_url: String,
}

#[derive(Deserialize)]
struct MemberVote {
    congress: i32,
    chamber: String,
    bioguide_id: String,
    member_name: String,
    party: String,
    state: String,
    vote_cast: String,
}

const METADATA_FIELDS: &[&str] = &[
    "congress",
    "chamber",
    "date",
    "question",
    "result",
    "description",
    "legislation_type",
    "legislation_number",
    "yea_count",
    "nay_count",
    "present_count",
    "not_voting_count",
    "source_url",
];
const MEMBER_FIELDS: &[&str] = &[
    "congress",
    "chamber",
    "bioguide_id",
    "member_name",
    "party",
    "state",
    "vote_cast",
];

fn read_rows<T: DeserializeOwned>(
    bytes: &[u8],
    required: &[&str],
    mut visit: impl FnMut(RollKey, Result<T>),
) -> Result<()> {
    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .flexible(true)
        .from_reader(bytes);
    let headers = csv.headers()?.clone();
    let column = |name| {
        headers
            .iter()
            .position(|header| header == name)
            .with_context(|| format!("missing CSV column {name}"))
    };
    ensure!(
        headers.iter().collect::<HashSet<_>>().len() == headers.len(),
        "duplicate CSV column"
    );
    for name in required {
        column(*name)?;
    }
    let session = column("session")?;
    let number = column("roll_call_number")?;
    for row in csv.records() {
        let row = row?;
        let key_part = |index| -> Result<i32> {
            let field = row.get(index).context("missing roll key column")?;
            field.parse().with_context(|| {
                format!(
                    "invalid roll key field {field:?} at CSV {:?}",
                    row.position()
                )
            })
        };
        let key = (key_part(session)?, key_part(number)?);
        let parsed = if row.len() == headers.len() {
            row.deserialize(Some(&headers)).map_err(Into::into)
        } else {
            Err(anyhow::anyhow!(
                "incorrect field count at CSV {:?}",
                row.position()
            ))
        };
        visit(key, parsed);
    }
    Ok(())
}

pub fn parse(congress: i32, metadata: &[u8], members: &[u8]) -> Result<Vec<Roll>> {
    parse_chamber("house", congress, metadata, members)
}

pub fn parse_senate(congress: i32, metadata: &[u8], members: &[u8]) -> Result<Vec<Roll>> {
    parse_chamber("senate", congress, metadata, members)
}

fn parse_chamber(
    chamber: &str,
    congress: i32,
    metadata: &[u8],
    members: &[u8],
) -> Result<Vec<Roll>> {
    let mut rolls = BTreeMap::new();
    read_rows(metadata, METADATA_FIELDS, |key, row: Result<Metadata>| {
        rolls
            .entry(key)
            .and_modify(|entry| {
                *entry = Err(anyhow::anyhow!("duplicate metadata row"));
            })
            .or_insert(row);
    })
    .with_context(|| format!("read {chamber} roll metadata CSV"))?;
    ensure!(!rolls.is_empty(), "empty {chamber} roll metadata CSV");
    let mut member_votes = HashMap::<_, Vec<_>>::new();
    read_rows(members, MEMBER_FIELDS, |key, row: Result<MemberVote>| {
        member_votes.entry(key).or_default().push(row);
    })
    .with_context(|| format!("read {chamber} member vote CSV"))?;
    ensure!(!member_votes.is_empty(), "empty {chamber} member vote CSV");

    let mut parsed = Vec::with_capacity(rolls.len());
    for ((session, number), row) in rolls {
        let votes = member_votes.remove(&(session, number)).unwrap_or_default();
        match row.and_then(|row| parse_roll(chamber, congress, session, number, row, votes)) {
            Ok(roll) => parsed.push(roll),
            Err(error) => {
                eprintln!("{chamber} {congress} session {session} roll {number} omitted: {error:#}")
            }
        }
    }
    for (session, number) in member_votes.keys() {
        eprintln!("{chamber} {congress} session {session} roll {number} omitted: missing metadata");
    }
    Ok(parsed)
}

fn parse_roll(
    chamber: &str,
    congress: i32,
    session: i32,
    number: i32,
    metadata: Metadata,
    votes: Vec<Result<MemberVote>>,
) -> Result<Roll> {
    ensure!(
        metadata.congress == congress && metadata.chamber == chamber,
        "unexpected metadata Congress or chamber"
    );
    ensure!(
        number > 0 && matches!(session, 1 | 2),
        "invalid session or roll number"
    );
    let first_year = 1787 + 2 * i64::from(congress);
    let year = first_year + i64::from(session) - 1;
    let date = metadata.date;
    let date_year = i64::from(date.year());
    // A second session can extend into January 3, when the next Congress takes office.
    let date_matches = match session {
        1 => date_year == year && date.ordinal() >= 3,
        _ => date_year == year || (date_year == year + 1 && date.ordinal() <= 3),
    };
    ensure!(date_matches, "action date {date} outside session");
    let expected_url = if chamber == "house" {
        format!("https://clerk.house.gov/evs/{year}/roll{number:03}.xml")
    } else {
        format!(
            "https://www.senate.gov/legislative/LIS/roll_call_votes/vote{congress}{session}/vote_{congress}_{session}_{number:05}.xml"
        )
    };
    ensure!(
        metadata.source_url == expected_url,
        "unexpected source URL {}",
        metadata.source_url
    );
    // A vacated roll can have a notice in place of a member list.
    if chamber == "house"
        && votes.is_empty()
        && metadata.question.is_empty()
        && metadata.result.is_empty()
        && metadata
            .description
            .as_deref()
            .is_some_and(|s| s.starts_with("This vote was vacated by unanimous consent on "))
        && [
            metadata.yea_count,
            metadata.nay_count,
            metadata.present_count,
            metadata.not_voting_count,
        ] == [0; 4]
    {
        return Ok(Roll {
            chamber: chamber.into(),
            congress,
            session,
            number,
            date: date.to_string(),
            question: "Vacated roll call".into(),
            result: "Vacated".into(),
            measure: None,
            amendment: None,
            description: metadata.description,
            casts: vec![],
        });
    }
    ensure!(
        !metadata.question.is_empty() && !metadata.result.is_empty(),
        "missing vote question or result"
    );
    ensure!(!votes.is_empty(), "missing member votes");

    let mut ids = HashSet::new();
    let mut casts = Vec::with_capacity(votes.len());
    for row in votes {
        let vote = row?;
        ensure!(
            vote.congress == congress && vote.chamber == chamber,
            "unexpected member vote Congress or chamber"
        );
        let source_id = if chamber == "house" && congress == 107 {
            legacy::lookup(&vote.member_name, &vote.state, date)?.to_owned()
        } else {
            vote.bioguide_id
        };
        let id_bytes = source_id.as_bytes();
        ensure!(
            id_bytes.len() == 7
                && id_bytes[0].is_ascii_uppercase()
                && id_bytes[1..].iter().all(u8::is_ascii_digit)
                && ids.insert(source_id.clone()),
            "invalid or duplicate legislator ID {source_id:?}"
        );
        ensure!(
            !vote.member_name.is_empty() && !vote.vote_cast.is_empty(),
            "missing name or vote choice for {source_id}"
        );
        // The Congressional Record lists Brown-Waite under Hastert. See data/tally-notes.md.
        let choice = if (year, number, source_id.as_str(), vote.vote_cast.as_str())
            == (2003, 2, "B001247", "Pelosi")
        {
            "Hastert".into()
        } else {
            vote.vote_cast
        };
        casts.push(Cast {
            source_id,
            name: vote.member_name,
            party: vote.party,
            state: vote.state,
            choice,
        });
    }
    let expected = [
        metadata.yea_count,
        metadata.nay_count,
        metadata.present_count,
        metadata.not_voting_count,
    ];
    validate_tally(&metadata, &casts, expected, year as i32, number)?;

    let measure = metadata
        .legislation_type
        .zip(metadata.legislation_number)
        .map(|(kind, number)| {
            let label = match kind.as_str() {
                "H.R" => "H.R.",
                "H.Con.Res" => "H.Con.Res.",
                "H.J.Res" => "H.J.Res.",
                "S" if chamber == "senate" => "S.",
                "S.Con.Res" => "S.Con.Res.",
                "S.J.Res" => "S.J.Res.",
                "S.Res" => "S.Res.",
                "PN" | "SN" if chamber == "senate" => return format!("{kind}{number}"),
                "HR" => "H R",
                "HRES" => "H RES",
                "HJRES" => "H J RES",
                "HCONRES" => "H CON RES",
                "SRES" => "S RES",
                "SJRES" => "S J RES",
                "SCONRES" => "S CON RES",
                _ => &kind,
            };
            format!("{label} {number}")
        });
    Ok(Roll {
        chamber: chamber.into(),
        congress,
        session,
        number,
        date: date.to_string(),
        question: metadata.question,
        result: metadata.result,
        measure,
        amendment: None,
        description: metadata.description,
        casts,
    })
}

fn validate_tally(
    metadata: &Metadata,
    casts: &[Cast],
    expected: [usize; 4],
    year: i32,
    number: i32,
) -> Result<()> {
    if metadata.chamber == "house"
        && expected == [0; 4]
        && metadata.question.to_ascii_lowercase().contains("speaker")
    {
        // These modern elections have a near-full House. The bulk rows omit candidate
        // tallies, so this floor catches gross truncation without assuming every seat voted.
        ensure!(
            casts.len() >= 218,
            "Speaker roll has only {} member records",
            casts.len()
        );
        let mut counts = HashMap::new();
        for cast in casts {
            match cast.choice.as_str() {
                "Present" | "Not Voting" => continue,
                "Aye" | "Yea" | "No" | "Nay" => bail!("unexpected Speaker vote {:?}", cast.choice),
                name => *counts.entry(name).or_insert(0) += 1,
            }
        }
        let winner = metadata.result.as_str();
        let count = counts
            .get(winner)
            .with_context(|| format!("no Speaker votes for reported winner {winner:?}"))?;
        ensure!(
            *count > counts.values().sum::<usize>() / 2,
            "reported Speaker winner {winner:?} lacked a majority in the recorded tally {counts:?}"
        );
        if (year, number) == (2003, 2) {
            // See the Clerk XML and Congressional Record cited in data/tally-notes.md.
            ensure!(
                counts.len() == 2
                    && counts.get("Hastert") == Some(&228)
                    && counts.get("Pelosi") == Some(&201),
                "recorded Speaker tally differs from Congressional Record: {counts:?}"
            );
        }
        return Ok(());
    }

    let mut counts = [0; 4];
    for cast in casts {
        let index = match cast.choice.as_str() {
            "Guilty" if metadata.chamber == "senate" => 0,
            "Not Guilty" if metadata.chamber == "senate" => 1,
            "Yea" => 0,
            "Nay" => 1,
            "Aye" if metadata.chamber == "house" => 0,
            "No" if metadata.chamber == "house" => 1,
            "Present" => 2,
            "Present, Giving Live Pair" if metadata.chamber == "senate" => 2,
            "Not Voting" => 3,
            _ => bail!("unexpected vote {:?} for {}", cast.choice, cast.source_id),
        };
        counts[index] += 1;
    }
    ensure!(
        counts == expected
            || (metadata.chamber == "senate"
                && super::senate::tally_matches(year, number, counts, expected)),
        "reported tally {expected:?} differs from recorded tally {counts:?}"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const METADATA_HEADER: &str = "congress,chamber,session,roll_call_number,date,question,result,description,legislation_type,legislation_number,yea_count,nay_count,present_count,not_voting_count,source_url";
    const MEMBER_HEADER: &str =
        "congress,chamber,session,roll_call_number,bioguide_id,member_name,party,state,vote_cast";
    const HOUSE_ROLL: &str = "107,house,1,1,2001-01-03,On Passage,Passed,\"A bill, as amended\",HR,1,1,0,0,0,https://clerk.house.gov/evs/2001/roll001.xml";
    const HOUSE_VOTE: &str = "107,house,1,1,, Abercrombie ,D, HI , Aye ";

    fn csv(header: &str, rows: &[&str]) -> String {
        format!("{header}\r\n{}\r\n", rows.join("\r\n"))
    }

    #[test]
    fn vacated_notice_creates_no_member_votes() {
        let notice = "107,house,1,2,2001-01-04,,,This vote was vacated by unanimous consent on 4-Jan-2001.,,,0,0,0,0,https://clerk.house.gov/evs/2001/roll002.xml";
        let metadata = csv(METADATA_HEADER, &[HOUSE_ROLL, notice]);
        let members = csv(MEMBER_HEADER, &[HOUSE_VOTE]);
        let parsed = parse(107, metadata.as_bytes(), members.as_bytes()).unwrap();
        assert_eq!(parsed[1].result, "Vacated");
        assert!(parsed[1].casts.is_empty());
        let invalid = metadata.replace("was vacated", "was taken");
        assert_eq!(
            parse(107, invalid.as_bytes(), members.as_bytes())
                .unwrap()
                .len(),
            1
        );
    }
    #[test]
    fn normalizes_csv_and_resolves_107th_bioguide() {
        let metadata = csv(METADATA_HEADER, &[HOUSE_ROLL]);
        let members = csv(MEMBER_HEADER, &[HOUSE_VOTE]);
        let rolls = parse(107, metadata.as_bytes(), members.as_bytes()).unwrap();
        let [roll] = rolls.as_slice() else {
            panic!("expected one House roll");
        };
        assert_eq!(roll.description.as_deref(), Some("A bill, as amended"));
        assert_eq!(roll.measure.as_deref(), Some("H R 1"));
        assert_eq!(roll.casts[0].source_id, "A000014");
        assert_eq!(roll.casts[0].name, "Abercrombie");
        assert_eq!(roll.casts[0].choice, "Aye");
    }

    #[test]
    fn omits_malformed_duplicate_and_inconsistent_rolls_individually() {
        let inconsistent = HOUSE_ROLL
            .replace("roll001.xml", "roll003.xml")
            .replace(",1,1,", ",1,3,");
        let duplicate = HOUSE_ROLL
            .replace("roll001.xml", "roll004.xml")
            .replace(",1,1,", ",1,4,");
        let malformed = HOUSE_ROLL
            .replace("roll001.xml", "roll002.xml")
            .replace(",1,1,", ",1,2,");
        let metadata = csv(
            METADATA_HEADER,
            &[
                HOUSE_ROLL,
                &malformed,
                &inconsistent,
                &duplicate,
                &duplicate,
            ],
        );
        let wrong_tally = HOUSE_VOTE.replace(",1,1,", ",1,3,").replace("Aye", "Nay");
        let duplicate_member = HOUSE_VOTE.replace(",1,1,", ",1,4,");
        let members = csv(
            MEMBER_HEADER,
            &[HOUSE_VOTE, "107,house,1,2", &wrong_tally, &duplicate_member],
        );
        let rolls = parse(107, metadata.as_bytes(), members.as_bytes()).unwrap();
        assert_eq!(
            rolls.iter().map(|roll| roll.number).collect::<Vec<_>>(),
            [1]
        );

        let metadata = csv(METADATA_HEADER, &[HOUSE_ROLL]);
        let members = csv(MEMBER_HEADER, &[HOUSE_VOTE, HOUSE_VOTE]);
        assert!(
            parse(107, metadata.as_bytes(), members.as_bytes())
                .unwrap()
                .is_empty()
        );
        assert!(parse(107, metadata.as_bytes(), b"<html>failure</html>").is_err());
    }

    #[test]
    fn accepts_january_roll_in_outgoing_session_with_senate_live_pair() {
        let metadata = csv(
            METADATA_HEADER,
            &[
                "112,senate,2,251,2013-01-03,On Passage,Bill Passed,,H.R,8,0,0,1,0,https://www.senate.gov/legislative/LIS/roll_call_votes/vote1122/vote_112_2_00251.xml",
            ],
        );
        let members = csv(
            MEMBER_HEADER,
            &["112,senate,2,251,A000069,Daniel Akaka,D,HI,\"Present, Giving Live Pair\""],
        );
        let rolls = parse_senate(112, metadata.as_bytes(), members.as_bytes()).unwrap();
        assert_eq!(rolls[0].date, "2013-01-03");
        assert_eq!(rolls[0].measure.as_deref(), Some("H.R. 8"));
        assert_eq!(rolls[0].casts[0].source_id, "A000069");
        assert_eq!(rolls[0].casts[0].choice, "Present, Giving Live Pair");
        let late = metadata.replace("2013-01-03", "2013-01-04");
        assert!(
            parse_senate(112, late.as_bytes(), members.as_bytes())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn validates_2003_speaker_votes_and_rejects_truncation() {
        let metadata = csv(
            METADATA_HEADER,
            &[
                "108,house,1,2,2003-01-07,Election of the Speaker,Hastert,,,,0,0,0,0,https://clerk.house.gov/evs/2003/roll002.xml",
            ],
        );
        let rows: Vec<_> = (0..428)
            .map(|index| {
                let choice = if index < 227 { "Hastert" } else { "Pelosi" };
                format!("108,house,1,2,A{index:06},Member,R,FL,{choice}")
            })
            .chain(["108,house,1,2,B001247,\"Brown-Waite, Ginny\",R,FL,Pelosi".into()])
            .collect();
        let row_refs: Vec<_> = rows.iter().map(String::as_str).collect();
        let members = csv(MEMBER_HEADER, &row_refs);
        let rolls = parse(108, metadata.as_bytes(), members.as_bytes()).unwrap();
        assert_eq!(rolls[0].casts.last().unwrap().choice, "Hastert");
        for len in [1, 428] {
            let truncated = csv(MEMBER_HEADER, &row_refs[..len]);
            assert!(
                parse(108, metadata.as_bytes(), truncated.as_bytes())
                    .unwrap()
                    .is_empty()
            );
        }
        let wrong_winner = metadata.replace(",Hastert,", ",Pelosi,");
        assert!(
            parse(108, wrong_winner.as_bytes(), members.as_bytes())
                .unwrap()
                .is_empty()
        );
    }
}

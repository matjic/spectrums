// Historical source records are isolated from the official modern archive.
use super::{
    Bill, Chamber, CustomFit, Data, FIRST, KINDS, Mode, Orientation, Person, Projection, calculate,
    filtered, historical_kinds,
    voteview::{self, Member, Period, Roll},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::Path,
};

pub(super) fn id(m: &Member) -> String {
    let b = m.bioguide.trim();
    if b.len() == 7
        && b.as_bytes()[0].is_ascii_uppercase()
        && b.as_bytes()[1..].iter().all(u8::is_ascii_digit)
    {
        b.to_owned()
    } else {
        format!("icpsr-{}", m.icpsr)
    }
}
pub(super) fn profile(m: &Member) -> String {
    format!("https://voteview.com/person/{}", m.icpsr)
}
pub(super) fn roll_url(congress: i32, chamber: Chamber, number: i32) -> String {
    let c = if chamber == Chamber::House { 'H' } else { 'S' };
    format!("https://voteview.com/rollcall/R{c}{congress:03}{number:04}")
}
pub(super) fn title(r: &Roll) -> String {
    let desc = if r.description.is_empty() {
        &r.vote_desc
    } else {
        &r.description
    };
    match (r.question.as_str(), desc.as_str()) {
        ("", "") => format!("Roll call {} · {}", r.number, r.date),
        ("", b) => b.to_owned(),
        (a, b) if b.is_empty() || a == b => a.to_owned(),
        (a, b) => format!("{a} · {b}"),
    }
}
pub(super) fn kind(r: &Roll) -> &'static str {
    historical_kinds::classify(&r.bill, &r.question, &r.description)
}

fn sample(source: &Period, types: &[&str]) -> Result<Data> {
    let mut available: BTreeMap<String, usize> = KINDS.map(|k| (k.to_owned(), 0)).into();
    let mut people = BTreeMap::new();
    let mut bills = vec![];
    let ids: Vec<_> = source.members.iter().map(id).collect();
    for (m, key) in source.members.iter().zip(&ids) {
        people.entry(key.clone()).or_insert_with(|| Person {
            name: m.name.clone(),
            party: m.party.clone(),
            state: m.state.clone(),
            choices: HashMap::new(),
        });
    }
    for roll in &source.rolls {
        let category = kind(roll);
        *available.get_mut(category).unwrap() += 1;
        if !types.contains(&category) {
            continue;
        }
        let version_id = i64::from(roll.number);
        bills.push(Bill {
            details: None,
            id: format!("roll-voteview-{}", roll.number),
            version_id,
            title: title(roll),
            area: None,
            subjects: vec![],
            measure: if roll.bill.is_empty() {
                format!("Roll {}", roll.number)
            } else {
                roll.bill.clone()
            },
            number: roll.number,
            year: roll.date.get(..4).context("missing year")?.parse()?,
        });
        for (i, &code) in roll.choices.iter().enumerate() {
            // Only votes actually cast, excluding paired/announced positions.
            if !matches!(code, 1 | 6) {
                continue;
            }
            let person = people.get_mut(&ids[i]).unwrap();
            let party = &source.members[i].party;
            person.party.clone_from(party);
            let bloc = match party.as_str() {
                "D" => Some(false),
                "R" => Some(true),
                _ => None,
            };
            ensure!(
                person
                    .choices
                    .insert(version_id, (bloc, code == 1))
                    .is_none(),
                "duplicate binary vote {} on {}",
                ids[i],
                roll.number
            );
        }
    }
    Ok(filtered(bills, people, available))
}

pub(super) async fn load(pool: &PgPool, congress: i32, chamber: Chamber) -> Result<Period> {
    let bytes: Vec<u8> = sqlx::query_scalar(
        "SELECT snapshot FROM voteview_periods WHERE congress=$1 AND chamber=$2",
    )
    .bind(congress)
    .bind(chamber.as_str())
    .fetch_one(pool)
    .await?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn participation(source: &Period) -> super::Participation {
    // Party switches can give one person multiple roster entries. Count each
    // roll once, including Present and excluding paired/announced positions.
    let mut indices = HashMap::<String, Vec<usize>>::new();
    for (index, member) in source.members.iter().enumerate() {
        indices.entry(id(member)).or_default().push(index);
    }
    let votes = indices
        .into_iter()
        .map(|(key, rows)| {
            let count = source
                .rolls
                .iter()
                .filter(|roll| rows.iter().any(|&i| matches!(roll.choices[i], 1 | 6..=8)))
                .count();
            (key, count)
        })
        .collect();
    super::Participation {
        rolls: source.rolls.len(),
        votes,
    }
}

// The modern comparison uses two party blocs. For historical votes, also
// count peers from named factions using each roll's actual roster entry.
fn add_factions(source: &Period, data: &Data, response: &mut Value) {
    let parties: Vec<_> = source
        .members
        .iter()
        .enumerate()
        .filter_map(|(i, m)| {
            let party = m.party.as_str();
            (!matches!(party, "D" | "R" | "I") && !party.starts_with("Unknown party"))
                .then(|| (i, id(m), party))
        })
        .collect();
    if parties.is_empty() {
        return;
    }
    let included: std::collections::HashSet<_> = data.bills.iter().map(|b| b.number).collect();
    let mut counts = HashMap::<&str, (usize, usize)>::new();
    for roll in source.rolls.iter().filter(|r| included.contains(&r.number)) {
        let votes: Vec<_> = parties
            .iter()
            .filter_map(|(i, key, party)| {
                let vote = match roll.choices[*i] {
                    1 => 1,
                    6 => -1,
                    _ => return None,
                };
                Some((key.as_str(), *party, vote))
            })
            .collect();
        let mut margins = HashMap::<&str, i32>::new();
        for &(_, party, vote) in &votes {
            *margins.entry(party).or_default() += vote;
        }
        for (key, party, vote) in votes {
            let others = margins[party] - vote;
            if others != 0 {
                let (shared, opposed) = counts.entry(key).or_default();
                *shared += 1;
                *opposed += usize::from(others.signum() != vote);
            }
        }
    }
    for member in response["members"].as_array_mut().unwrap() {
        if let Some(&(shared, opposed)) = counts.get(member["id"].as_str().unwrap()) {
            member["party_shared"] =
                json!(member["party_shared"].as_u64().unwrap() + shared as u64);
            member["party_opposed"] =
                json!(member["party_opposed"].as_u64().unwrap() + opposed as u64);
        }
    }
}

pub(super) async fn history(
    pool: &PgPool,
    chamber: Chamber,
    types: &[&'static str],
) -> Result<Vec<Value>> {
    let periods: Vec<i32> = sqlx::query_scalar(
        "SELECT congress FROM voteview_periods WHERE chamber=$1 AND congress < $2 ORDER BY congress"
    ).bind(chamber.as_str()).bind(FIRST).fetch_all(pool).await?;
    let mut rows = Vec::with_capacity(periods.len());
    for congress in periods {
        let source = load(pool, congress, chamber).await?;
        let types = types.to_vec();
        let row = tokio::task::spawn_blocking(move || -> Result<Value> {
            let data = sample(&source, &types)?;
            let mut row = crate::history::metrics(&data);
            add_factions(&source, &data, &mut row);
            row["congress"] = json!(congress);
            Ok(row)
        })
        .await??;
        rows.push(row);
    }
    Ok(rows)
}

pub(super) fn build(
    source: &Period,
    congress: i32,
    chamber: Chamber,
    types: &[&str],
) -> Result<CustomFit> {
    let mut fit = CustomFit::build(sample(source, types)?, congress, chamber)?;
    add_factions(source, &fit.data, &mut fit.response);
    participation(source).attach(&mut fit.response);
    let profiles: HashMap<_, _> = source.members.iter().map(|m| (id(m), profile(m))).collect();
    if let Some(members) = fit.response["members"].as_array_mut() {
        for member in members {
            let key = member["id"].as_str().unwrap();
            member["voteview_url"] = json!(profiles.get(key));
        }
    }
    if chamber == Chamber::Senate {
        let votes: Vec<_> = crate::tiebreakers::historical_votes(congress)
            .map(|v| {
                json!({
                    "date": v.date,
                    "name": v.name,
                    "choice": v.choice,
                    "number": v.number,
                    "url": v.number.map(|number| roll_url(congress, chamber, number)),
                })
            })
            .collect();
        fit.response["historical_ties"] = json!(votes);
    }
    fit.response["source"] = json!("Voteview");
    Ok(fit)
}

// Persist only member scores and orientations, so a jump to 1789 doesn't
// require a request to fit more than a hundred intervening Congresses.
#[derive(serde::Serialize, serde::Deserialize)]
struct Reference {
    raw: Projection,
    sign: Orientation,
    aligned: Orientation,
}
impl Reference {
    fn new(data: &Data, congress: i32, previous: Option<&Self>) -> Result<Self> {
        let mut raw = calculate(data)?;
        raw.columns = vec![];
        for component in &mut raw.components {
            component.weights = vec![];
        }
        let (sign, aligned) = if let Some(p) = previous {
            (
                p.sign.next(congress + 1, &p.raw, &raw),
                p.aligned.next(congress + 1, &p.raw, &raw),
            )
        } else {
            (
                Orientation::identity(Mode::Sign),
                Orientation::identity(Mode::Aligned),
            )
        };
        Ok(Self { raw, sign, aligned })
    }
}

pub(super) async fn orientation(
    pool: &PgPool,
    congress: i32,
    chamber: Chamber,
    mode: Mode,
    all: bool,
    raw: &Projection,
) -> Result<Orientation> {
    let bytes: Vec<u8> = sqlx::query_scalar(
        "SELECT alignment FROM voteview_periods WHERE congress=$1 AND chamber=$2",
    )
    .bind(congress)
    .bind(chamber.as_str())
    .fetch_one(pool)
    .await?;
    let reference: Reference = serde_json::from_slice(&bytes)?;
    let base = if mode == Mode::Sign {
        reference.sign
    } else {
        reference.aligned
    };
    Ok(if all {
        base
    } else {
        base.next(congress, &reference.raw, raw)
    })
}

/// Refresh stored axis references after a fitting-rule change, without importing new votes.
pub(crate) async fn realign(pool: &PgPool) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .execute(&mut *tx)
        .await?;
    for chamber in [Chamber::Senate, Chamber::House] {
        let mut previous = None;
        for congress in (1..FIRST).rev() {
            let bytes: Vec<u8> = sqlx::query_scalar(
                "SELECT snapshot FROM voteview_periods WHERE congress=$1 AND chamber=$2",
            )
            .bind(congress)
            .bind(chamber.as_str())
            .fetch_one(&mut *tx)
            .await?;
            let source: Period = serde_json::from_slice(&bytes)?;
            let data = sample(&source, &KINDS)?;
            let reference = Reference::new(&data, congress, previous.as_ref())
                .with_context(|| format!("fit {chamber:?} {congress}"))?;
            ensure!(
                !reference.raw.components.is_empty(),
                "missing fit {chamber:?} {congress}"
            );
            sqlx::query(
                "UPDATE voteview_periods SET alignment=$3 WHERE congress=$1 AND chamber=$2",
            )
            .bind(congress)
            .bind(chamber.as_str())
            .bind(serde_json::to_vec(&reference)?)
            .execute(&mut *tx)
            .await?;
            println!(
                "{chamber:?} {congress} {} {} {}",
                data.people.len(),
                data.bills.len(),
                reference.sign.shared
            );
            previous = Some(reference);
        }
    }
    tx.commit().await?;
    Ok(())
}

fn manifest(dir: &Path) -> Result<Value> {
    let mut sources = json!({});
    for field in ["members", "rollcalls", "votes"] {
        let name = format!("HSall_{field}.csv");
        let mut hash = Sha256::new();
        let size = io::copy(&mut std::fs::File::open(dir.join(&name))?, &mut hash)?;
        sources[field] = json!({"url":format!("https://voteview.com/static/data/out/{field}/{name}"),"bytes":size,"sha256":format!("{:x}",hash.finalize())});
    }
    Ok(sources)
}

pub(crate) async fn import(pool: &PgPool, dir: &Path) -> Result<()> {
    let sources = manifest(dir)?;
    let mut periods = voteview::read(dir)?;
    ensure!(periods.len() == 212, "missing historical periods");
    let mut tx = pool.begin().await?;
    let mut total = 0;
    for chamber in [Chamber::Senate, Chamber::House] {
        let mut previous = None;
        for congress in (1..FIRST).rev() {
            let source = periods
                .remove(&(congress, chamber.as_str().to_owned()))
                .context("missing chamber or Congress")?;
            ensure!(
                source
                    .rolls
                    .iter()
                    .all(|r| r.choices.iter().any(|&c| c != 0)),
                "missing cast data in {chamber:?} {congress}"
            );
            let data =
                sample(&source, &KINDS).with_context(|| format!("{chamber:?} {congress}"))?;
            let reference = Reference::new(&data, congress, previous.as_ref())
                .with_context(|| format!("fit {chamber:?} {congress}"))?;
            ensure!(
                !reference.raw.components.is_empty(),
                "incomplete historical fit for {chamber:?} {congress}"
            );
            println!(
                "{chamber:?} {congress}: {} rolls, {} included, {} fitted, {} shared",
                source.rolls.len(),
                data.bills.len(),
                data.people.len(),
                reference.sign.shared
            );
            total += source.rolls.len();
            sqlx::query("INSERT INTO voteview_periods (congress,chamber,sources,roll_count,member_count,snapshot,alignment)
                VALUES($1,$2,$3,$4,$5,$6,$7)
                ON CONFLICT (congress,chamber) DO UPDATE SET sources=excluded.sources,imported_at=now(),roll_count=excluded.roll_count,
                member_count=excluded.member_count,snapshot=excluded.snapshot,alignment=excluded.alignment")
                .bind(congress).bind(chamber.as_str()).bind(&sources).bind(source.rolls.len() as i32).bind(data.original.1 as i32)
                .bind(serde_json::to_vec(&source)?).bind(serde_json::to_vec(&reference)?).execute(&mut *tx).await?;
            previous = Some(reference);
        }
    }
    tx.commit().await?;
    println!("Imported {total} historical roll calls.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(icpsr: i32, party: &str) -> Member {
        Member {
            icpsr,
            bioguide: "A000001".into(),
            name: "Member".into(),
            party: party.into(),
            state: "NY".into(),
        }
    }

    #[test]
    fn history_compares_named_factions_only_on_eligible_rolls() {
        let members = ["Whig Party", "Whig Party", "Whig Party", "I", "I"]
            .into_iter()
            .enumerate()
            .map(|(i, party)| {
                let mut m = member(i as i32, party);
                m.bioguide.clear();
                m
            })
            .collect();
        let mut source = Period {
            members,
            rolls: [[1, 6, 6, 1, 6], [6, 1, 6, 6, 1], [1, 1, 1, 1, 1]]
                .into_iter()
                .enumerate()
                .map(|(i, choices)| Roll {
                    number: i as i32 + 1,
                    date: "1841-01-01".into(),
                    bill: "HR1".into(),
                    question: "On Passage".into(),
                    description: String::new(),
                    vote_desc: String::new(),
                    choices: choices.into(),
                })
                .collect(),
        };
        source.rolls[1].question = "To agree to the amendment".into();
        for kind in ["passage", "amendment"] {
            let filtered = sample(&source, &[kind]).unwrap();
            assert_eq!(crate::history::metrics(&filtered)["rolls"], 1);
        }
        let data = sample(&source, &["passage", "amendment"]).unwrap();
        let mut report = crate::history::metrics(&data);
        add_factions(&source, &data, &mut report);
        assert_eq!(report["rolls"], 2);
        let members = report["members"].as_array().unwrap();
        let first = members.iter().find(|m| m["id"] == "icpsr-0").unwrap();
        assert_eq!(first["party_shared"], 1);
        assert_eq!(first["party_opposed"], 1);
        assert!(
            members
                .iter()
                .filter(|m| m["party"] == "I")
                .all(|m| m["party_shared"] == 0)
        );
    }

    #[test]
    fn keeps_party_switches_together_and_excludes_paired_votes() {
        let source = Period {
            members: vec![member(1, "D"), member(2, "R")],
            rolls: [[1, 0], [0, 6], [0, 2], [0, 5], [0, 7], [0, 9]]
                .into_iter()
                .enumerate()
                .map(|(i, c)| Roll {
                    number: i as i32 + 1,
                    date: "1900-01-01".into(),
                    bill: String::new(),
                    question: String::new(),
                    description: String::new(),
                    vote_desc: String::new(),
                    choices: c.into(),
                })
                .collect(),
        };
        let data = sample(&source, &KINDS).unwrap();
        assert_eq!(data.original, (6, 1));
        let totals = participation(&source);
        assert_eq!(totals.rolls, 6);
        assert_eq!(totals.votes["A000001"], 3);
        let p = &data.extra["A000001"];
        assert_eq!(p.choices.len(), 2);
        assert_eq!(p.choices[&1], (Some(false), true));
        assert_eq!(p.choices[&2], (Some(true), false));
        assert_eq!(p.party, "R");
    }

    #[test]
    fn one_vote_counts_and_low_turnout_rolls_survive() {
        let members = (1..=22)
            .map(|i| {
                let mut m = member(i, "I");
                m.bioguide.clear();
                m
            })
            .collect();
        let rolls = [2, 20, 21]
            .into_iter()
            .enumerate()
            .map(|(index, turnout)| Roll {
                number: index as i32 + 1,
                date: "1900-01-01".into(),
                bill: String::new(),
                question: String::new(),
                description: String::new(),
                vote_desc: String::new(),
                // First voter votes only on the two-person roll. The last voter never votes.
                choices: (0..22)
                    .map(|i| {
                        if index == 0 {
                            match i {
                                0 => 6,
                                1 => 1,
                                _ => 9,
                            }
                        } else if i == 1 {
                            6
                        } else if i > 1 && i <= turnout {
                            1
                        } else {
                            9
                        }
                    })
                    .collect(),
            })
            .collect();
        let data = sample(&Period { members, rolls }, &KINDS).unwrap();
        assert_eq!(
            data.bills.iter().map(|b| b.number).collect::<Vec<_>>(),
            [1, 2]
        );
        assert_eq!(data.people.len(), 21);
        assert_eq!(data.people["icpsr-1"].choices.len(), 1);
        assert!(data.extra.contains_key("icpsr-22"));
    }

    #[test]
    fn only_known_senate_choices_project_onto_historical_axes() {
        let source = Period {
            members: (1..=12)
                .map(|i| {
                    let mut person = member(i, "I");
                    person.bioguide.clear();
                    person
                })
                .collect(),
            rolls: [2, 7, 26, 31, 33, 34, 35, 36]
                .into_iter()
                .enumerate()
                .map(|(j, number)| Roll {
                    number,
                    date: if number < 26 {
                        "1789-07-18"
                    } else {
                        "1790-05-21"
                    }
                    .into(),
                    bill: String::new(),
                    question: String::new(),
                    description: String::new(),
                    vote_desc: String::new(),
                    choices: (0..12)
                        .map(|i| if (i + j) % 12 < 6 { 1 } else { 6 })
                        .collect(),
                })
                .collect(),
        };
        let senate = build(&source, 1, Chamber::Senate, &KINDS).unwrap().response;
        assert_eq!(senate["historical_ties"].as_array().unwrap().len(), 16);
        let adams = &senate["vice_presidents"][0];
        assert_eq!(adams["votes"], 2);
        assert!(adams["x"].is_number() && adams["y"].is_number());
        assert_eq!(adams["rolls"][0]["choice"], "Nay");
        assert_eq!(adams["rolls"][1]["choice"], "Yea");
        let house = build(&source, 1, Chamber::House, &KINDS).unwrap().response;
        assert!(house.get("historical_ties").is_none());
        assert_eq!(house["vice_presidents"], json!([]));
        assert_eq!(house["members"], senate["members"]);
    }

    #[test]
    fn historical_ids_and_urls() {
        let mut m = member(154, "Federalist Party");
        m.bioguide.clear();
        assert_eq!(id(&m), "icpsr-154");
        assert_eq!(
            roll_url(1, Chamber::House, 1),
            "https://voteview.com/rollcall/RH0010001"
        );
        assert_eq!(
            roll_url(106, Chamber::Senate, 456),
            "https://voteview.com/rollcall/RS1060456"
        );
    }
}

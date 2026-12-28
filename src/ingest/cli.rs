use super::LAST_SESSION_YEAR;
use anyhow::{Result, bail, ensure};

pub const USAGE: &str = "Usage:
  spectrums migrate
  spectrums status
  spectrums sync-votes [house|senate [FIRST_YEAR LAST_YEAR]]
  spectrums sync-bills YEAR
  spectrums fill-gaps [LIMIT]
  spectrums auto-review
  spectrums ingest bills [DIRECTORY]
  spectrums ingest ideas|leadership|committees
  spectrums ingest members
  spectrums ingest statements
  spectrums ingest floor YYYY-MM-DD H1234
  spectrums ingest house|senate YEAR NUMBER
  spectrums backfill house|senate YEAR FIRST LAST
  spectrums import-bulk house|senate CONGRESS DIRECTORY
  spectrums import house|senate YEAR NUMBER PATH";

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Migrate,
    Status,
    Sync(Option<String>),
    SyncYears(String, i32, i32),
    SyncBills(i32),
    Bulk(String, i32, String),
    Automate,
    FillGaps(i32),
    Ideas,
    Leadership,
    Committees,
    Members,
    Bills(Option<String>),
    Statements,
    Floor {
        date: String,
        page: String,
    },
    Rolls {
        chamber: String,
        year: i32,
        first: i32,
        last: i32,
    },
    Import {
        chamber: String,
        year: i32,
        number: i32,
        path: String,
    },
}

pub fn parse(args: &[String]) -> Result<Command> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["migrate"] => Ok(Command::Migrate),
        ["status"] => Ok(Command::Status),
        ["sync-votes"] => Ok(Command::Sync(None)),
        ["sync-bills", year] => Ok(Command::SyncBills(bounded_number(
            year,
            "year",
            2019,
            LAST_SESSION_YEAR,
        )?)),
        ["sync-votes", chamber @ ("house" | "senate")] => {
            Ok(Command::Sync(Some((*chamber).into())))
        }
        ["sync-votes", name, start, end] => {
            let (chamber, first) = chamber_and_year(name, start)?;
            let (_, last) = chamber_and_year(name, end)?;
            ensure!(first <= last, "invalid year range");
            Ok(Command::SyncYears(chamber, first, last))
        }
        ["fill-gaps"] => Ok(Command::FillGaps(9999)),
        ["fill-gaps", n] => Ok(Command::FillGaps(bounded_number(n, "limit", 1, 9999)?)),
        ["auto-review"] => Ok(Command::Automate),
        ["ingest", "bills"] => Ok(Command::Bills(None)),
        ["ingest", "bills", dir] => Ok(Command::Bills(Some((*dir).into()))),
        ["ingest", "ideas"] => Ok(Command::Ideas),
        ["ingest", "leadership"] => Ok(Command::Leadership),
        ["ingest", "committees"] => Ok(Command::Committees),
        ["ingest", "members"] => Ok(Command::Members),
        ["ingest", "statements"] => Ok(Command::Statements),
        ["ingest", "floor", date, page] => {
            let parsed = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")?;
            ensure!(
                parsed.to_string() == *date && ("2023-01-03".."2029-01-03").contains(date),
                "date outside archive"
            );
            ensure!(
                (2..=6).contains(&page.len())
                    && page.starts_with('H')
                    && page[1..].bytes().all(|b| b.is_ascii_digit()),
                "expected a House page such as H2328"
            );
            Ok(Command::Floor {
                date: date.to_string(),
                page: page.to_string(),
            })
        }
        ["ingest", chamber, year, number] => rolls(chamber, year, number, number),
        ["backfill", chamber, year, first, last] => rolls(chamber, year, first, last),
        [
            "import-bulk",
            chamber @ ("house" | "senate"),
            congress,
            path,
        ] => Ok(Command::Bulk(
            (*chamber).into(),
            bounded_number(congress, "Congress", 107, 117)?,
            (*path).into(),
        )),
        ["import", chamber, year, number, path] => {
            let (chamber, year) = chamber_and_year(chamber, year)?;
            Ok(Command::Import {
                chamber,
                year,
                number: bounded_number(number, "roll call number", 1, 9999)?,
                path: (*path).to_owned(),
            })
        }
        _ => bail!("{USAGE}"),
    }
}

fn rolls(chamber: &str, year: &str, first: &str, last: &str) -> Result<Command> {
    let (chamber, year) = chamber_and_year(chamber, year)?;
    let first = bounded_number(first, "roll call number", 1, 9999)?;
    let last = bounded_number(last, "roll call number", 1, 9999)?;
    ensure!(first <= last, "FIRST must be less than or equal to LAST");
    Ok(Command::Rolls {
        chamber,
        year,
        first,
        last,
    })
}

fn chamber_and_year(chamber: &str, year: &str) -> Result<(String, i32)> {
    ensure!(
        matches!(chamber, "house" | "senate"),
        "chamber must be house or senate"
    );
    Ok((
        chamber.to_owned(),
        bounded_number(year, "year", 2001, LAST_SESSION_YEAR)?,
    ))
}

fn bounded_number(value: &str, label: &str, min: i32, max: i32) -> Result<i32> {
    match value.parse::<i32>() {
        Ok(number) if (min..=max).contains(&number) => Ok(number),
        _ => bail!("{label} must be an integer from {min} to {max}: {value}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(args: &[&str]) -> Result<Command> {
        parse(&args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn accepts_supported_commands() {
        for (args, expected) in [
            (
                &["ingest", "house", "2001", "1"][..],
                Command::Rolls {
                    chamber: "house".into(),
                    year: 2001,
                    first: 1,
                    last: 1,
                },
            ),
            (&["migrate"][..], Command::Migrate),
            (&["sync-bills", "2026"][..], Command::SyncBills(2026)),
            (&["sync-bills", "2028"][..], Command::SyncBills(2028)),
            (
                &["sync-votes", "senate", "2027", "2028"][..],
                Command::SyncYears("senate".into(), 2027, 2028),
            ),
            (
                &["ingest", "house", "2027", "1"][..],
                Command::Rolls {
                    chamber: "house".into(),
                    year: 2027,
                    first: 1,
                    last: 1,
                },
            ),
            (&["fill-gaps", "20"][..], Command::FillGaps(20)),
            (
                &["sync-votes", "house", "2001", "2002"][..],
                Command::SyncYears("house".into(), 2001, 2002),
            ),
            (&["status"][..], Command::Status),
            (&["sync-votes"][..], Command::Sync(None)),
            (
                &["sync-votes", "house"][..],
                Command::Sync(Some("house".into())),
            ),
            (&["ingest", "members"][..], Command::Members),
            (&["ingest", "statements"][..], Command::Statements),
            (
                &["ingest", "floor", "2024-04-12", "H2328"][..],
                Command::Floor {
                    date: "2024-04-12".into(),
                    page: "H2328".into(),
                },
            ),
            (
                &["ingest", "house", "2023", "1"],
                Command::Rolls {
                    chamber: "house".into(),
                    year: 2023,
                    first: 1,
                    last: 1,
                },
            ),
            (
                &["backfill", "senate", "2026", "1", "999"],
                Command::Rolls {
                    chamber: "senate".into(),
                    year: 2026,
                    first: 1,
                    last: 999,
                },
            ),
            (
                &["import", "house", "2025", "100", "a file.xml"],
                Command::Import {
                    chamber: "house".into(),
                    year: 2025,
                    number: 100,
                    path: "a file.xml".into(),
                },
            ),
        ] {
            assert_eq!(command(args).unwrap(), expected);
        }
    }

    #[test]
    fn rejects_invalid_arguments() {
        for args in [
            &[][..],
            &["status", "extra"],
            &["sync-votes", "all"],
            &["sync-votes", "senate", "2024"],
            &["ingest", "other", "2025", "1"],
            &["ingest", "senate", "2000", "1"],
            &["ingest", "senate", "2029", "1"],
            &["sync-votes", "house", "2028", "2029"],
            &["sync-bills", "2029"],
            &["ingest", "floor", "2029-01-03", "H1"],
            &["ingest", "house", "2025", "abc"],
            &["ingest", "house", "2025", "0"],
            &["ingest", "house", "2025", "10000"],
            &["backfill", "house", "2025", "2", "1"],
            &["import", "house", "2025", "1"],
        ] {
            assert!(command(args).is_err(), "accepted {args:?}");
        }
    }
}

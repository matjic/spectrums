// Historical Voteview numbers run across sessions. Modern Senate numbers reset
// each session. Keep unmatched Senate dates even when there is no roll key.
use std::{collections::HashMap, sync::LazyLock};

#[derive(serde::Deserialize)]
pub(crate) struct TieBreaker {
    congress: i32,
    session: Option<i32>,
    pub number: Option<i32>,
    pub date: String,
    pub name: String,
    pub choice: String,
}

impl TieBreaker {
    pub fn label(&self) -> String {
        if self.choice.is_empty() {
            self.name.clone()
        } else {
            format!("{} · {}", self.name, self.choice)
        }
    }
}

static VOTES: LazyLock<Vec<TieBreaker>> = LazyLock::new(|| {
    csv::Reader::from_reader(include_bytes!("../data/senate-tiebreakers.csv").as_slice())
        .deserialize::<TieBreaker>()
        .map(|row| {
            let vp = row.expect("invalid Senate tie-breaker");
            assert_eq!(vp.session.is_some(), vp.congress >= 107);
            assert!(matches!(vp.choice.as_str(), "Yea" | "Nay" | ""));
            assert!(vp.session.is_none() || (vp.number.is_some() && !vp.choice.is_empty()));
            vp
        })
        .collect()
});

type Roll = (i32, Option<i32>, i32);
static BY_ROLL: LazyLock<HashMap<Roll, &'static TieBreaker>> = LazyLock::new(|| {
    let mut index = HashMap::new();
    for vp in VOTES.iter() {
        if let Some(number) = vp.number {
            assert!(
                index
                    .insert((vp.congress, vp.session, number), vp)
                    .is_none()
            );
        }
    }
    index
});

pub fn lookup(congress: i32, session: i32, number: i32) -> Option<&'static TieBreaker> {
    BY_ROLL.get(&(congress, Some(session), number)).copied()
}

pub fn historical(congress: i32, number: i32) -> Option<&'static TieBreaker> {
    BY_ROLL.get(&(congress, None, number)).copied()
}

pub fn historical_votes(congress: i32) -> impl Iterator<Item = &'static TieBreaker> {
    VOTES
        .iter()
        .filter(move |v| v.congress == congress && v.session.is_none())
}

#[test]
fn matches_only_the_recorded_session() {
    assert_eq!(lookup(119, 1, 372).unwrap().label(), "JD Vance · Yea");
    assert!(lookup(119, 2, 372).is_none());
    assert_eq!(lookup(118, 1, 328).unwrap().name, "Kamala Harris");
    assert!(historical(119, 372).is_none());
    assert!(VOTES.len() >= 309);
}

#[test]
fn historical_rolls_and_unlinked_dates() {
    assert_eq!((1..107).flat_map(historical_votes).count(), 247);
    assert_eq!(historical(1, 2).unwrap().label(), "John Adams · Nay");
    assert_eq!(historical(7, 15).unwrap().label(), "Aaron Burr · Yea");
    assert_eq!(
        historical(42, 159).unwrap().label(),
        "Schuyler Colfax · Yea"
    );
    assert!(lookup(1, 1, 2).is_none());
    assert_eq!(historical_votes(39).count(), 0);
    assert_eq!(
        historical_votes(26)
            .filter(|v| v.date == "1840-03-25" && v.number.is_none())
            .count(),
        3
    );
}

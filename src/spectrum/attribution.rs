use std::{collections::HashMap, sync::LazyLock};

type Names = HashMap<String, String>;
fn names(data: &[u8]) -> Names {
    let mut names = Names::new();
    for entry in csv::Reader::from_reader(data).deserialize::<(String, String)>() {
        let (key, name) = entry.expect("invalid vote attribution");
        assert!(names.insert(key, name).is_none());
    }
    names
}

static SPONSORS: LazyLock<Names> =
    LazyLock::new(|| names(include_bytes!("../../data/sponsors.csv")));
static RESOLUTIONS: LazyLock<Names> =
    LazyLock::new(|| names(include_bytes!("../../data/resolution-sponsors.csv")));
static FLOOR: LazyLock<Names> =
    LazyLock::new(|| names(include_bytes!("../../data/floor-attributions.csv")));
static MOVERS: LazyLock<Names> = LazyLock::new(|| names(include_bytes!("../../data/movers.csv")));

pub(super) fn sponsor(bill: &str) -> Option<String> {
    SPONSORS
        .get(bill)
        .map(|name| format!("Bill sponsor · {name}"))
}

pub(super) fn resolution(id: &str) -> Option<String> {
    match id {
        "108-hjres-51" | "109-hjres-47" | "110-hjres-43" | "111-hjres-45" => {
            Some("Automatic debt-limit resolution under the Gephardt rule".into())
        }
        _ => RESOLUTIONS
            .get(id)
            .map(|name| format!("Resolution sponsor · {name}")),
    }
}

#[test]
fn resolution_sponsors_are_specific_to_the_measure() {
    assert_eq!(
        resolution("118-hres-918").as_deref(),
        Some("Resolution sponsor · Rep. Kelly Armstrong (R-ND)")
    );
    assert!(
        resolution("111-hjres-45")
            .unwrap()
            .contains("Gephardt rule")
    );
    assert!(resolution("118-hr-918").is_none());
}

// A roll may concern a motion on someone else's measure. Only use
// attributions verified for this chamber and roll, never the parent sponsor.
pub(super) fn floor(chamber: super::Chamber, year: i32, number: i32) -> Option<String> {
    if chamber == super::Chamber::House
        && let Some(name) = mover(year, number)
    {
        return Some(name);
    }
    FLOOR
        .get(&format!("{}-{year}-{number}", chamber.as_str()))
        .cloned()
}

#[test]
fn procedural_votes_are_attributed_by_chamber_and_roll() {
    use super::Chamber::{House, Senate};
    for (year, roll, name) in [
        (2014, 508, "Bustos"),
        (2013, 132, "Foxx"),
        (2014, 31, "Lucas"),
        (2014, 563, "Harold Rogers"),
        (2014, 558, "Mike Rogers"),
    ] {
        assert!(floor(House, year, roll).unwrap().contains(name));
    }
    assert!(floor(Senate, 2014, 508).is_none());
    assert!(floor(Senate, 2013, 49).unwrap().contains("Grassley"));
    assert!(
        floor(Senate, 2013, 285)
            .unwrap()
            .contains("First cloture signer")
    );
}

fn mover(year: i32, number: i32) -> Option<String> {
    MOVERS
        .get(&format!("{year}-{number}"))
        .map(|name| format!("Motion by {name}"))
}

#[test]
fn separate_the_mover_from_the_bill_sponsor() {
    assert_eq!(
        mover(2026, 68).as_deref(),
        Some("Motion by Rep. Joseph Morelle (D-NY)")
    );
    assert_eq!(
        sponsor("119-s-1383").as_deref(),
        Some("Bill sponsor · Sen. Rick Scott (R-FL)")
    );
    assert!(mover(2026, 69).is_none());
}

#[test]
fn postponed_motions_use_the_roll_on_the_voting_day() {
    assert_eq!(
        mover(2026, 115).as_deref(),
        Some("Motion by Rep. Dave Min (D-CA)")
    );
    assert_eq!(
        mover(2026, 117).as_deref(),
        Some("Motion by Rep. Adelita S. Grijalva (D-AZ)")
    );
    assert_eq!(
        mover(2021, 74).as_deref(),
        Some("Motion by Rep. Jim Jordan (R-OH)")
    );
}

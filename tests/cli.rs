use std::collections::HashMap;
use std::process::{Command, Output};

use serde::Deserialize;

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_spectrums"))
        .args(args)
        .output()
        .expect("run spectrums")
}

fn export(table: &str) -> Vec<u8> {
    let output = run(&["export", table]);
    assert!(
        output.status.success(),
        "export {table} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[derive(Deserialize)]
struct VoteRow {
    roll: u16,
    member_id: String,
    choice: String,
}

#[derive(Deserialize)]
struct EvidenceRow {
    member_id: String,
}

#[test]
fn exports_join_on_member_id_and_preserve_recorded_not_voting() {
    let vote_csv = export("votes");
    let mut vote_reader = csv::Reader::from_reader(vote_csv.as_slice());
    let mut choices_by_roll = HashMap::<u16, HashMap<String, String>>::new();
    for row in vote_reader.deserialize::<VoteRow>() {
        let row = row.expect("parse vote row");
        let previous = choices_by_roll
            .entry(row.roll)
            .or_default()
            .insert(row.member_id, row.choice);
        assert!(previous.is_none(), "duplicate member on roll {}", row.roll);
    }

    assert_eq!(choices_by_roll.len(), 2);
    let amendment = &choices_by_roll[&114];
    let passage = &choices_by_roll[&119];
    assert_eq!(amendment.len(), 437);
    assert_eq!(passage.len(), 431);
    assert_eq!(amendment["G000582"], "Not Voting");
    assert!(!passage.contains_key("G000582"));

    let evidence_csv = export("evidence");
    let mut evidence_reader = csv::Reader::from_reader(evidence_csv.as_slice());
    let mut evidence_count = 0;
    for row in evidence_reader.deserialize::<EvidenceRow>() {
        let row = row.expect("parse evidence row");
        assert!(
            amendment.contains_key(&row.member_id) && passage.contains_key(&row.member_id),
            "evidence member {} is missing a roll-call record",
            row.member_id
        );
        evidence_count += 1;
    }
    assert!(evidence_count > 0);
}

#[test]
fn rejects_invalid_arguments() {
    for args in [
        &["unknown"][..],
        &["export"][..],
        &["export", "unknown"][..],
        &["export", "votes", "extra"][..],
    ] {
        assert!(!run(args).status.success(), "accepted {args:?}");
    }
}

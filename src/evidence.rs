use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::votes::Vote;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub event_id: String,
    pub date: String,
    pub kind: String,
    pub member_id: String,
    pub speaker: String,
    pub summary: String,
    pub locator: String,
    pub url: String,
}

const SOURCES: [(&str, &str, &str); 2] = [
    (
        "office.csv",
        "Office release",
        include_str!("../data/office.csv"),
    ),
    (
        "floor.csv",
        "Floor remarks",
        include_str!("../data/floor.csv"),
    ),
];

pub fn load(votes: &[Vote]) -> Result<Vec<Evidence>, String> {
    let mut surnames = HashMap::<String, HashSet<&str>>::new();
    for cast in votes.iter().flat_map(|vote| &vote.casts) {
        surnames
            .entry(cast.name.to_lowercase())
            .or_default()
            .insert(&cast.id);
    }

    let mut events = Vec::new();
    let mut ids = HashSet::new();
    for (filename, kind, contents) in SOURCES {
        let mut reader = csv::Reader::from_reader(contents.as_bytes());
        for record in reader.deserialize::<Evidence>() {
            let event = record.map_err(|error| format!("{filename}: {error}"))?;
            let at = format!("{filename}, event {:?}", event.event_id);
            if [&event.event_id, &event.date, &event.summary, &event.locator]
                .into_iter()
                .any(|value| value.trim().is_empty())
                || event.kind != kind
                || !event.url.starts_with("https://")
                || event.url.len() <= "https://".len()
                || event.url.chars().any(char::is_whitespace)
            {
                return Err(format!(
                    "{at}: missing fields, invalid source URL, or wrong kind"
                ));
            }
            if !ids.insert(event.event_id.clone()) {
                return Err(format!("{at}: duplicate event ID"));
            }

            validate_speaker(&event, &surnames).map_err(|error| format!("{at}: {error}"))?;
            events.push(event);
        }
    }

    Ok(events)
}

fn validate_speaker(
    event: &Evidence,
    surnames: &HashMap<String, HashSet<&str>>,
) -> Result<(), String> {
    let Some((given, surname)) = event.speaker.trim().rsplit_once(' ') else {
        return Err(format!("speaker {:?} needs a full name", event.speaker));
    };
    if given.trim().is_empty() {
        return Err(format!("speaker {:?} needs a full name", event.speaker));
    }
    // The Clerk qualifies these surnames by state, as does the floor transcript.
    let clerk_surname = match event.speaker.as_str() {
        "Dan Bishop" => "Bishop (NC)",
        "Dan Goldman" => "Goldman (NY)",
        _ => surname,
    };
    let Some(ids) = surnames.get(&clerk_surname.to_lowercase()) else {
        return Err(format!("unrecognized speaker {:?}", event.speaker));
    };
    if ids.len() > 1 {
        return Err(format!("ambiguous speaker {:?}", event.speaker));
    }
    if !ids.contains(event.member_id.as_str()) {
        return Err(format!(
            "speaker {:?} does not match member {}",
            event.speaker, event.member_id
        ));
    }

    // The Clerk's cast records provide surnames. These full-name
    // attributions come from review of the curated statement sources.
    let reviewed_name = match event.member_id.as_str() {
        "B001302" => "Andy Biggs",
        "H001047" => "Jim Himes",
        "J000298" => "Pramila Jayapal",
        "N000002" => "Jerrold Nadler",
        "T000463" => "Michael Turner",
        "P000197" => "Nancy Pelosi",
        "C001121" => "Jason Crow",
        "H001085" => "Chrissy Houlahan",
        "S001224" => "Keith Self",
        "F000471" => "Scott Fitzgerald",
        "J000289" => "Jim Jordan",
        "L000585" => "Darin LaHood",
        "C001120" => "Dan Crenshaw",
        "G000599" => "Dan Goldman",
        "B001311" => "Dan Bishop",
        _ => {
            return Err(format!(
                "member {} has no reviewed speaker name",
                event.member_id
            ));
        }
    };
    if event.speaker != reviewed_name {
        return Err(format!(
            "speaker {:?} does not match reviewed name {reviewed_name:?}",
            event.speaker
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::votes::{self, Cast};

    #[test]
    fn rejects_ambiguous_speaker_even_when_member_id_exists() {
        let mut votes = votes::load().unwrap();
        votes[0].casts.push(Cast {
            id: "B999999".to_owned(),
            name: "Biggs".to_owned(),
            full_name: "Test Biggs".to_owned(),
            party: "I".to_owned(),
            state: "TX".to_owned(),
            jurisdiction: "TX".to_owned(),
            choice: "Aye".to_owned(),
        });

        let error = load(&votes).unwrap_err();
        assert!(error.contains("ambiguous speaker"), "{error}");
    }
}

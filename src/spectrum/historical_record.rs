use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{App, Chamber, historical};

#[derive(Deserialize)]
pub(super) struct Selection {
    chamber: Chamber,
    congress: i32,
    member: String,
}

pub(super) async fn record(
    State((pool, _)): State<App>,
    Query(selection): Query<Selection>,
) -> Result<Json<Value>, (StatusCode, &'static str)> {
    let Selection {
        chamber,
        congress,
        member,
    } = selection;
    let missing = (StatusCode::NOT_FOUND, "Historical member record not found");
    if !(1..=106).contains(&congress) {
        return Err(missing);
    }
    let period = historical::load(&pool, congress, chamber)
        .await
        .map_err(|error| {
            if matches!(
                error.downcast_ref::<sqlx::Error>(),
                Some(sqlx::Error::RowNotFound)
            ) {
                return missing;
            }
            eprintln!("Historical vote record failed: {error:#}");
            (StatusCode::INTERNAL_SERVER_ERROR, "Historical query failed")
        })?;

    let members: Vec<_> = period
        .members
        .iter()
        .enumerate()
        .filter(|(_, candidate)| historical::id(candidate) == member)
        .collect();
    let (_, person) = members.first().copied().ok_or(missing)?;
    let mut affiliations = Vec::new();
    for (_, candidate) in &members {
        if !affiliations.contains(&candidate.party.as_str()) {
            affiliations.push(candidate.party.as_str());
        }
    }
    let mut rolls = Vec::new();
    for roll in period.rolls.iter().rev() {
        let mut choices = Vec::new();
        for (index, _) in &members {
            if let Some(label) = roll.choices.get(*index).copied().and_then(choice_label)
                && !choices.contains(&label)
            {
                choices.push(label);
            }
        }
        if choices.is_empty() {
            continue;
        }
        let vp = match chamber {
            Chamber::Senate => {
                crate::tiebreakers::historical(congress, roll.number).map(|v| v.label())
            }
            Chamber::House => None,
        };
        rolls.push(json!({
            "vp": vp,
            "number": roll.number,
            "date": roll.date,
            "measure": roll.bill,
            "title": historical::title(roll),
            "kind": historical::kind(roll),
            "choice": choices.join(" / "),
            "url": historical::roll_url(congress, chamber, roll.number),
        }));
    }
    Ok(Json(json!({
        "name": person.name,
        "party": affiliations.join(" / "),
        "state": person.state,
        "chamber": chamber,
        "congress": congress,
        "voteview_url": historical::profile(person),
        "rolls": rolls,
    })))
}

// https://voteview.com/articles/data_help_votes
fn choice_label(code: u8) -> Option<&'static str> {
    match code {
        1 => Some("Yea"),
        2 => Some("Paired Yea"),
        3 => Some("Announced Yea"),
        4 => Some("Announced Nay"),
        5 => Some("Paired Nay"),
        6 => Some("Nay"),
        7 | 8 => Some("Present"),
        9 => Some("Not Voting"),
        _ => None,
    }
}

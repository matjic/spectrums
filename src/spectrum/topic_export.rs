// Export the roll and cast records needed to compute custom topics without a server.
use super::{
    App, Chamber, FIRST, KINDS, LAST, Participation, failure, load_bills, load_casts, load_roster,
};
use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(serde::Deserialize)]
pub(super) struct Selection {
    #[serde(default)]
    chamber: Chamber,
    congress: i32,
}

#[derive(Default)]
struct PersonCasts {
    metadata: Vec<(String, String, String)>,
    casts: Vec<(i64, usize, String)>,
}

impl PersonCasts {
    fn push(
        &mut self,
        version_id: i64,
        name: String,
        state: String,
        party: String,
        choice: String,
    ) {
        let metadata = (name, state, party);
        let index = self
            .metadata
            .iter()
            .position(|entry| *entry == metadata)
            .unwrap_or_else(|| {
                self.metadata.push(metadata);
                self.metadata.len() - 1
            });
        self.casts.push((version_id, index, choice));
    }
}

pub(super) async fn export(
    State((pool, _)): State<App>,
    Query(Selection { chamber, congress }): Query<Selection>,
) -> Result<Json<Value>, StatusCode> {
    if !(FIRST..=LAST).contains(&congress) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let (bills, _) = load_bills(&pool, congress, chamber, &KINDS, &Default::default(), true)
        .await
        .map_err(failure)?;
    let ids = bills.iter().map(|(bill, _)| bill.version_id).collect();
    let (casts, roster, participation) = tokio::try_join!(
        load_casts(&pool, ids, chamber),
        load_roster(&pool, congress, chamber),
        Participation::modern(&pool, congress, chamber),
    )
    .map_err(failure)?;
    let bills: Vec<_> = bills
        .into_iter()
        .map(|(bill, kind)| {
            let vp = bill.tie_breaker(congress, chamber);
            json!({
                "id": bill.id, "version_id": bill.version_id, "kind": kind,
                "title": bill.title, "area": bill.area, "subjects": bill.subjects,
                "measure": bill.measure, "number": bill.number, "year": bill.year,
                "url": bill.roll_url(congress, chamber), "details": bill.details,
                "bill_id": bill.details.as_ref().and_then(|detail| detail.bill_id.as_deref()),
                "vp": vp.map(|vp| vp.label()), "vp_choice": vp.map(|vp| vp.choice.as_str()),
            })
        })
        .collect();
    let mut people = BTreeMap::<_, PersonCasts>::new();
    for (version_id, id, name, state, party, choice) in casts {
        people
            .entry(id)
            .or_default()
            .push(version_id, name, state, party, choice);
    }
    let people: Vec<_> = people
        .into_iter()
        .map(|(id, person)| json!({"id": id, "metadata": person.metadata, "casts": person.casts}))
        .collect();
    let roster: Vec<_> = roster
        .into_iter()
        .map(|(id, name, state, party)| json!({"id": id, "name": name, "state": state, "party": party}))
        .collect();
    Ok(Json(json!({
        "bills": bills, "people": people, "roster": roster,
        "congress_rolls": participation.rolls, "congress_votes": participation.votes,
    })))
}

#[cfg(test)]
mod tests {
    use super::PersonCasts;

    #[test]
    fn cast_metadata_tracks_party_changes_in_vote_order() {
        let mut person = PersonCasts::default();
        for (version, party, choice) in
            [(105, "D", "Yea"), (4, "I", "Nay"), (21, "D", "Not Voting")]
        {
            person.push(
                version,
                "Member".into(),
                "VT".into(),
                party.into(),
                choice.into(),
            );
        }
        assert_eq!(person.metadata.len(), 2);
        assert_eq!(person.metadata[0].2, "D");
        assert_eq!(person.metadata[1].2, "I");
        assert_eq!(
            person.casts,
            vec![
                (105, 0, "Yea".into()),
                (4, 1, "Nay".into()),
                (21, 0, "Not Voting".into())
            ]
        );
    }
}

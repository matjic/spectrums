use crate::{evidence::Evidence, votes::Vote};

pub fn votes(rows: &[Vote]) -> Result<Vec<u8>, csv::Error> {
    let mut writer = csv::Writer::from_writer(Vec::new());
    writer.write_record([
        "member_id",
        "roll_id",
        "roll",
        "date",
        "bill",
        "question",
        "amendment",
        "result",
        "name",
        "party",
        "state",
        "choice",
        "source_url",
        "clerk_name",
        "jurisdiction",
    ])?;

    for vote in rows {
        let roll = vote.roll.to_string();
        let roll_id = format!("house-118-2-{roll}");
        let source_url = format!("https://clerk.house.gov/Votes/2024{:03}", vote.roll);
        let amendment = match vote.roll {
            114 => "Biggs of Arizona Amendment No. 1",
            _ => "",
        };
        for cast in &vote.casts {
            writer.write_record([
                cast.id.as_str(),
                &roll_id,
                &roll,
                "2024-04-12",
                "H.R. 7888",
                &vote.question,
                amendment,
                &vote.result,
                &cast.full_name,
                &cast.party,
                &cast.state,
                &cast.choice,
                &source_url,
                &cast.name,
                &cast.jurisdiction,
            ])?;
        }
    }

    Ok(writer.into_inner().map_err(|error| error.into_error())?)
}

pub fn evidence(rows: &[Evidence]) -> Result<Vec<u8>, csv::Error> {
    let mut writer = csv::WriterBuilder::new()
        .has_headers(false)
        .from_writer(Vec::new());
    writer.write_record([
        "event_id",
        "date",
        "kind",
        "member_id",
        "speaker",
        "summary",
        "locator",
        "url",
    ])?;
    for row in rows {
        writer.serialize(row)?;
    }
    Ok(writer.into_inner().map_err(|error| error.into_error())?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_each_recorded_cast_with_its_official_roll_call() {
        let rows = crate::votes::load().unwrap();
        let bytes = votes(&rows).unwrap();
        let mut reader = csv::Reader::from_reader(bytes.as_slice());
        assert_eq!(reader.headers().unwrap().get(0), Some("member_id"));
        assert_eq!(reader.headers().unwrap().get(12), Some("source_url"));
        let records: Vec<_> = reader.records().collect::<Result<_, _>>().unwrap();
        assert_eq!(records.len(), 868);
        assert_eq!(
            records
                .iter()
                .filter(|record| record.get(2) == Some("114"))
                .count(),
            437
        );
        assert_eq!(
            records
                .iter()
                .filter(|record| record.get(2) == Some("119"))
                .count(),
            431
        );
        for record in records {
            let (roll_id, question, amendment, source_url) = match record.get(2) {
                Some("114") => (
                    "house-118-2-114",
                    "On Agreeing to the Amendment",
                    "Biggs of Arizona Amendment No. 1",
                    "https://clerk.house.gov/Votes/2024114",
                ),
                Some("119") => (
                    "house-118-2-119",
                    "On Passage",
                    "",
                    "https://clerk.house.gov/Votes/2024119",
                ),
                roll => panic!("Unexpected exported roll {roll:?}"),
            };
            assert_eq!(record.get(1), Some(roll_id));
            assert_eq!(record.get(5), Some(question));
            assert_eq!(record.get(6), Some(amendment));
            assert_eq!(record.get(12), Some(source_url));
            assert!(record.get(8).unwrap().split_whitespace().count() >= 2);
            assert!(!record.get(13).unwrap().is_empty());
            assert_ne!(record.get(14), Some("XX"));
            if record.get(0) == Some("N000147") {
                assert_eq!(record.get(8), Some("Eleanor Holmes Norton"));
                assert_eq!(record.get(10), Some("XX"));
                assert_eq!(record.get(11), Some("Aye"));
                assert_eq!(record.get(13), Some("Norton"));
                assert_eq!(record.get(14), Some("DC"));
            }
        }
    }

    #[test]
    fn preserves_evidence_attribution_and_source_links() {
        let votes = crate::votes::load().unwrap();
        let rows = crate::evidence::load(&votes).unwrap();
        let bytes = evidence(&rows).unwrap();
        let mut reader = csv::Reader::from_reader(bytes.as_slice());
        let records = reader
            .deserialize::<Evidence>()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(records.len(), rows.len());
        for (record, source) in records.iter().zip(&rows) {
            assert_eq!(record.event_id, source.event_id);
            assert_eq!(record.member_id, source.member_id);
            assert_eq!(record.locator, source.locator);
            assert_eq!(record.url, source.url);
        }
    }
}

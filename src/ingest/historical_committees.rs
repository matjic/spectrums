use std::collections::BTreeMap;

use anyhow::{Context, Result};
use serde_json::json;

use super::{
    committees::Assignment,
    current_committees::{self, Committee, Member},
    fetch,
};

const RAW_REPOSITORY: &str = "https://raw.githubusercontent.com/unitedstates/congress-legislators";

struct Snapshot {
    membership_commit: &'static str,
    membership_timestamp: &'static str,
    committees_commit: &'static str,
    committees_timestamp: &'static str,
}

fn snapshot(congress: i32) -> Option<Snapshot> {
    Some(match congress {
        112 => Snapshot {
            membership_commit: "efa2b58a7541bccdb978d18d24616ee9c5ed9815",
            membership_timestamp: "2012-11-29T16:01:47Z",
            committees_commit: "a4f81ce10075a0ebc4e35d4b599a5b7e35a63b03",
            committees_timestamp: "2012-11-29T16:01:12Z",
        },
        113 => Snapshot {
            membership_commit: "b095f5fdd35963965926714fdb5c8c77b9a20312",
            membership_timestamp: "2014-11-13T14:46:32Z",
            committees_commit: "b095f5fdd35963965926714fdb5c8c77b9a20312",
            committees_timestamp: "2014-11-13T14:46:32Z",
        },
        114 => Snapshot {
            membership_commit: "13f965402b317a33b63d84d1b47dfeeac7a16915",
            membership_timestamp: "2016-12-17T22:48:40Z",
            committees_commit: "13f965402b317a33b63d84d1b47dfeeac7a16915",
            committees_timestamp: "2016-12-17T22:48:40Z",
        },
        115 => Snapshot {
            membership_commit: "fc5647af4535a397710afa98dd97eef2516253ac",
            membership_timestamp: "2019-01-02T22:23:27Z",
            committees_commit: "a92517933a5ee1ce13cefe287f1769ae12eb9927",
            committees_timestamp: "2018-09-19T20:46:34Z",
        },
        116 => Snapshot {
            membership_commit: "47223a5a7b96976f2eadfdbbb9646ca0da2b5927",
            membership_timestamp: "2020-12-07T17:27:00Z",
            committees_commit: "0811ea07b0e5d35d9b2622d67f70e5572d8e5eba",
            committees_timestamp: "2019-09-12T11:59:26Z",
        },
        117 => Snapshot {
            membership_commit: "5e4d9a0656458646e96c2b378fba640c0e22f8b1",
            membership_timestamp: "2022-11-29T12:07:37Z",
            committees_commit: "4744bf0a2522f8ffc0da29b2d422a4b979219469",
            committees_timestamp: "2022-06-22T21:54:50Z",
        },
        118 => Snapshot {
            membership_commit: "c3843a3e83e5b00e33f4140a977af546514396e2",
            membership_timestamp: "2024-12-17T20:46:43Z",
            committees_commit: "c3843a3e83e5b00e33f4140a977af546514396e2",
            committees_timestamp: "2024-12-17T20:46:43Z",
        },
        _ => return None,
    })
}

pub(super) async fn fetch(
    client: &reqwest::Client,
    congress: i32,
) -> Result<(Vec<Assignment>, String, String, Vec<u8>)> {
    let snapshot = snapshot(congress)
        .with_context(|| format!("no pinned committee snapshot for Congress {congress}"))?;
    let membership_url = format!(
        "{RAW_REPOSITORY}/{}/committee-membership-current.yaml",
        snapshot.membership_commit
    );
    let committees_url = format!(
        "{RAW_REPOSITORY}/{}/committees-current.yaml",
        snapshot.committees_commit
    );

    let (committees, membership) = tokio::try_join!(
        fetch::get(client, &committees_url),
        fetch::get(client, &membership_url)
    )?;
    let assignments = parse(congress, &committees, &membership)
        .with_context(|| format!("parse historical committee snapshot for Congress {congress}"))?;
    let raw = serde_json::to_vec(&json!({
        "committees": {
            "source_url": committees_url,
            "committed_at": snapshot.committees_timestamp,
            "yaml": std::str::from_utf8(&committees)?,
        },
        "membership": {
            "source_url": membership_url,
            "committed_at": snapshot.membership_timestamp,
            "yaml": std::str::from_utf8(&membership)?,
        },
    }))?;
    let date = snapshot.membership_timestamp[..10].to_owned();
    Ok((assignments, date, membership_url, raw))
}

fn parse(congress: i32, committees: &[u8], membership: &[u8]) -> Result<Vec<Assignment>> {
    let committees: Vec<Committee> =
        serde_yaml::from_slice(committees).context("parse historical committee definitions")?;
    let mut membership: BTreeMap<String, Vec<Member>> =
        serde_yaml::from_slice(membership).context("parse historical committee membership")?;

    if congress == 116 {
        // The roster for the retired HSBA20 code is a subset of its replacement, HSBA01.
        membership.remove("HSBA20");
        if let Some(members) = membership.get_mut("HSED") {
            // The pinned roster lists K000395 twice with the same role.
            let mut kept = false;
            members.retain(|member| {
                member.bioguide != "K000395" || !std::mem::replace(&mut kept, true)
            });
        }
    }

    current_committees::assignments(congress, committees, membership)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_historical_roster_and_filters_known_duplicates() {
        let committees = br#"
- type: house
  name: House Committee on Education and Labor
  thomas_id: HSED
"#;
        let membership = br#"
HSBA20:
- bioguide: C001061
HSED:
- bioguide: K000395
- bioguide: K000395
"#;
        let assignments = parse(116, committees, membership).unwrap();
        assert_eq!(assignments.len(), 1);
        assert_eq!(assignments[0].congress, 116);
        assert_eq!(assignments[0].code, "HSED");
        assert_eq!(assignments[0].bioguide, "K000395");
    }
}

use std::collections::{BTreeMap, HashMap};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

use super::committees::Assignment;

#[derive(Deserialize)]
pub(super) struct Committee {
    #[serde(rename = "type")]
    chamber: String,
    thomas_id: String,
    name: String,
    #[serde(default)]
    subcommittees: Vec<Subcommittee>,
}

#[derive(Deserialize)]
struct Subcommittee {
    thomas_id: String,
    name: String,
}

#[derive(Deserialize)]
pub(super) struct Member {
    pub(super) bioguide: String,
    title: Option<String>,
}

pub(super) fn parse(committees: &[u8], membership: &[u8]) -> Result<Vec<Assignment>> {
    let committees: Vec<Committee> =
        serde_json::from_slice(committees).context("parse current committee definitions")?;
    let membership: BTreeMap<String, Vec<Member>> =
        serde_json::from_slice(membership).context("parse current committee membership")?;
    assignments(119, committees, membership)
}

pub(super) fn assignments(
    congress: i32,
    committees: Vec<Committee>,
    membership: BTreeMap<String, Vec<Member>>,
) -> Result<Vec<Assignment>> {
    let mut definitions = HashMap::new();
    for committee in committees {
        let Committee {
            chamber,
            thomas_id,
            name,
            subcommittees,
        } = committee;
        ensure!(
            matches!(chamber.as_str(), "house" | "senate" | "joint"),
            "unknown chamber {chamber} for committee {thomas_id} in Congress {congress}"
        );

        for subcommittee in subcommittees {
            let code = format!("{thomas_id}{}", subcommittee.thomas_id);
            let full_name = format!("{name}: {}", subcommittee.name);
            definitions.insert(code, (chamber.clone(), full_name));
        }
        definitions.insert(thomas_id, (chamber, name));
    }

    let mut assignments = Vec::new();
    for (code, members) in membership {
        let (chamber, name) = definitions.get(&code).with_context(|| {
            format!("missing definition for committee {code} in Congress {congress}")
        })?;
        assignments.extend(members.into_iter().map(|member| Assignment {
            bioguide: member.bioguide,
            chamber: chamber.clone(),
            congress,
            name: name.clone(),
            role: member.title.unwrap_or_else(|| "Member".to_owned()),
            code: code.clone(),
        }));
    }
    Ok(assignments)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_parents_subcommittees_and_joint_assignments() {
        let definitions = br#"[
            {
                "type":"house","thomas_id":"HSAG","name":"House Committee on Agriculture",
                "subcommittees":[{"thomas_id":"01","name":"Conservation"}]
            },
            {"type":"joint","thomas_id":"JSEC","name":"Joint Economic Committee"}
        ]"#;
        let membership = br#"{
            "HSAG":[{"bioguide":"T000467","title":"Chair"}],
            "HSAG01":[{"bioguide":"T000467"}],
            "JSEC":[{"bioguide":"S000001","chamber":"senate"}]
        }"#;
        let assignments = parse(definitions, membership).unwrap();

        assert_eq!(assignments.len(), 3);
        assert_eq!(assignments[0].bioguide, "T000467");
        assert_eq!(assignments[0].code, "HSAG");
        assert_eq!(assignments[0].role, "Chair");
        assert_eq!(assignments[0].congress, 119);
        assert_eq!(assignments[1].code, "HSAG01");
        assert_eq!(
            assignments[1].name,
            "House Committee on Agriculture: Conservation"
        );
        assert_eq!(assignments[1].chamber, "house");
        assert_eq!(assignments[1].role, "Member");
        assert_eq!(assignments[2].chamber, "joint");
    }

    #[test]
    fn rejects_membership_without_a_matching_definition() {
        let error = parse(br#"[]"#, br#"{"HSAG":[{"bioguide":"T000467"}]}"#)
            .expect_err("undefined committee should fail");
        assert!(error.to_string().contains("HSAG"));
    }
}

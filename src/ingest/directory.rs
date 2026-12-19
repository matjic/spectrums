use anyhow::{Context, Result, ensure};

/// Reads the fixed-width assignment table from a GovInfo Congressional Directory granule.
pub(super) fn parse(bytes: &[u8], chamber: &str) -> Result<Vec<(String, String, String)>> {
    let heading = match chamber {
        "house" => "ASSIGNMENTS OF REPRESENTATIVES",
        "senate" => "ASSIGNMENTS OF SENATORS TO COMMITTEES",
        _ => anyhow::bail!("unsupported Congressional Directory chamber {chamber}"),
    };
    let text = std::str::from_utf8(bytes).context("Congressional Directory is not UTF-8")?;
    let (_, text) = text
        .split_once(heading)
        .context("missing assignment heading")?;
    let mut sections =
        text.split("------------------------------------------------------------------------");
    let table = sections.nth(2).context("missing assignment table")?;
    ensure!(sections.next().is_some(), "unterminated assignment table");

    let first = table
        .lines()
        .find(|line| !line.trim().is_empty())
        .context("empty assignment table")?;
    let (label, committee) = first
        .split_once("  ")
        .context("missing assignment columns")?;
    ensure!(
        label.contains("....") && !committee.trim().is_empty(),
        "invalid assignment columns"
    );
    let column = first.len() - committee.trim_start().len();
    let column = first[..column].chars().count();

    let mut result = Vec::new();
    let mut member = String::new();
    let mut committees = Vec::<String>::new();
    for line in table.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("[[Page ") {
            continue;
        }

        // Use character positions because member names can contain non-ASCII characters.
        let split = line
            .char_indices()
            .nth(column)
            .map_or(line.len(), |(index, _)| index);
        let (left, right) = line.split_at(split);
        let label = left.trim().trim_end_matches('.');
        if !label.is_empty() && !left.starts_with(' ') {
            finish_member(&mut result, &member, &mut committees);
            member = label.to_owned();
        } else if !label.is_empty() {
            member.push(' ');
            member.push_str(label);
        }

        let assignment = right.trim();
        if assignment.trim_matches('.').is_empty() {
            continue;
        }
        if right.starts_with(' ') {
            if let Some(previous) = committees.last_mut() {
                if !previous.ends_with('-') {
                    previous.push(' ');
                }
                previous.push_str(assignment);
            }
        } else {
            committees.push(assignment.to_owned());
        }
    }
    finish_member(&mut result, &member, &mut committees);
    ensure!(!result.is_empty(), "no committee assignments found");
    Ok(result)
}

fn finish_member(
    result: &mut Vec<(String, String, String)>,
    member: &str,
    committees: &mut Vec<String>,
) {
    for assignment in committees.drain(..) {
        let assignment = assignment.trim_end_matches(['.', ',']);
        if assignment.starts_with('[')
            || matches!(assignment, "The Speaker" | "Speaker of the House")
            || assignment.ends_with(" Leader")
            || assignment.ends_with(" Whip")
        {
            continue;
        }
        let (committee, role) = match assignment.rsplit_once(", ") {
            Some((name, "chair" | "chairman" | "chaiman")) => (name, "Chair"),
            Some((name, "vice chair" | "vice-chair" | "vice chairman" | "vice-chairman")) => {
                (name, "Vice Chair")
            }
            Some((name, "ranking member" | "ranking minority member")) => (name, "Ranking Member"),
            _ => match assignment.strip_suffix(" chair") {
                Some(name) => (name, "Chair"),
                None => (assignment, "Member"),
            },
        };
        result.push((member.to_owned(), committee.to_owned(), role.to_owned()));
    }
}

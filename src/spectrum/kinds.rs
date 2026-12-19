fn measure_type(measure: &str) -> Option<String> {
    let compact: String = measure
        .chars()
        .filter(|character| !character.is_whitespace() && *character != '.')
        .collect();
    let (kind, number) = compact.split_at(compact.find(|c: char| c.is_ascii_digit())?);
    number
        .bytes()
        .all(|digit| digit.is_ascii_digit())
        .then(|| kind.to_ascii_lowercase())
}

pub(super) fn classify(
    question: &str,
    measure: Option<&str>,
    amendment: Option<&str>,
) -> &'static str {
    let question = question.to_ascii_lowercase();
    let question = question.trim();
    let measure = measure.and_then(measure_type);
    let starts_with =
        |prefixes: &[&str]| prefixes.iter().any(|prefix| question.starts_with(prefix));
    let contains = |phrases: &[&str]| phrases.iter().any(|phrase| question.contains(phrase));
    let resolution = matches!(
        measure.as_deref(),
        Some("hres" | "hjres" | "hconres" | "sres" | "sjres" | "sconres")
    );
    let house_passage = matches!(
        question,
        "on passage"
            | "on motion to suspend the rules and pass"
            | "on motion to suspend the rules and pass, as amended"
            | "suspend rules and pass, as amended"
            | "on motion to suspend the rules and pass, amended"
            | "on motion to supend the rules and pass, as amended"
    );
    let senate_passage = question
        .strip_prefix("on passage of the bill ")
        .and_then(measure_type);

    if question.starts_with("on overriding the veto")
        || (starts_with(&["passage", "on passage"])
            && question.contains("objections of the president"))
    {
        return "veto";
    }

    if starts_with(&["on the nomination", "on confirmation of"]) {
        return "nomination";
    }

    if (house_passage && matches!(measure.as_deref(), Some("hr" | "s")))
        || matches!(senate_passage.as_deref(), Some("hr" | "s"))
    {
        return "passage";
    }

    let direct_amendment = starts_with(&[
        "on the amendment",
        "amendment to",
        "motion to amend",
        "on motion to amend",
    ]) || (starts_with(&[
        "on agreeing to",
        "on concurring",
        "agree to",
        "concur",
        "on motion to concur",
        "on motion to agree",
        "on motion to disagree",
        "on motion to recede and concur",
        "on receding",
        "on motion to suspend the rules and agree",
        "on motion to suspend the rules and concur",
        "on the motion to suspend the rules and concur",
        "suspend the rules and agree",
        "suspend rules and agree",
        "suspend the rules and concur",
        "on the motion (motion to concur",
        "on the motion (motion to insist",
        "on motion that the house concur",
    ]) && contains(&["amendment", " amdt", " adt"]))
        || question.ends_with(" substitute amendment")
        || (question.contains("divided question")
            && contains(&[
                "amendment",
                "proposing to strike",
                "proposing to add",
                "proposing to amend",
            ]));

    if direct_amendment {
        return "amendment";
    }

    if starts_with(&[
        "on agreeing to the resolution",
        "on agreeing to the concurrent resolution",
        "on the resolution ",
        "on the joint resolution ",
        "on the concurrent resolution ",
        "on resolution of ratification",
        "on the resolution of ratification",
        "on motion to suspend the rules and agree to the resolution",
    ]) || ((starts_with(&[
        "on agreeing to article ",
        "on agreeing to title ",
        "on adoption of title ",
    ])) && question.ends_with("of the resolution"))
        || (resolution
            && (house_passage
                || senate_passage.is_some()
                || starts_with(&[
                    "on motion to suspend the rules and agree",
                    "on motion to suspend and agree",
                    "suspend rules and agree",
                ])))
    {
        return "resolution";
    }

    if question.contains(" motion to ")
        || starts_with(&[
            "on motion",
            "on the motion",
            "motion to",
            "on cloture",
            "on the cloture",
            "on the point of order",
            "on the decision of the chair",
            "on ordering",
            "ordering",
            "on approving the journal",
            "on agreeing to the objection",
            "on the objection",
            "on postponing",
            "on consideration",
            "on question of consideration",
            "on the question of consideration",
            "will the house now consider",
            "on sustaining the ruling",
            "sustaining the ruling",
            "sustain the ruling",
            "sustain ruling",
            "table ",
            "recommit ",
            "call ",
            "adjourn ",
            "on engrossment",
            "on closing portions of the conference",
            "authorizing conferees",
            "on holding a secret session",
            "on hour of meeting",
            "on the conference report",
            "on agreeing to the conference report",
            "suspend the rules",
            "whether the amendment is germane",
        ])
    {
        return "procedure";
    }

    if amendment.is_some_and(|value| !value.trim().is_empty()) {
        "amendment"
    } else {
        "other"
    }
}

#[cfg(test)]
mod tests {
    use super::classify;

    #[test]
    fn recognizes_passage_of_a_single_bill() {
        assert_eq!(classify(" On Passage ", Some("H R 12"), None), "passage");
        assert_eq!(
            classify("On Passage of the Bill S. 19", Some("S. 19"), None),
            "passage"
        );
        assert_eq!(
            classify(
                "On Motion to Supend the Rules and Pass, As Amended",
                Some("H.R. 12"),
                None
            ),
            "passage"
        );
        assert_eq!(
            classify("On Passage", Some("H J RES 12"), None),
            "resolution"
        );
        assert_eq!(
            classify(
                "On Motion to Suspend the Rules and Pass Certain Bills",
                Some("H R 12"),
                None
            ),
            "procedure"
        );
    }

    #[test]
    fn classifies_procedural_steps_by_the_question() {
        assert_eq!(
            classify("On the Cloture Motion PN397", Some("PN397"), None),
            "procedure"
        );
        assert_eq!(
            classify("On Motion to Table the Resolution", Some("H RES 1"), None),
            "procedure"
        );
        assert_eq!(
            classify(
                "On the Motion to Table S.Amdt. 55 to S. 17",
                Some("S. 17"),
                Some("55")
            ),
            "procedure"
        );
        assert_eq!(
            classify(
                "On Motion to Concur in the Senate Amendment",
                Some("H R 2"),
                None
            ),
            "amendment"
        );
        assert_eq!(
            classify("On Agreeing to the Amendment", Some("H RES 2"), Some("5")),
            "amendment"
        );
    }

    #[test]
    fn recognizes_vetoes_nominations_resolutions_and_other_votes() {
        assert_eq!(
            classify(
                "Passage, Objections of the President Not Withstanding",
                Some("H R 1"),
                None
            ),
            "veto"
        );
        assert_eq!(
            classify(
                "On Overriding the Veto S.J.Res. 5",
                Some("S.J.Res. 5"),
                None
            ),
            "veto"
        );
        assert_eq!(
            classify(
                "On Motion to Postpone Consideration of the Veto Message",
                Some("H R 1"),
                None
            ),
            "procedure"
        );
        assert_eq!(
            classify("On the Nomination PN4-2", Some("PN4-2"), None),
            "nomination"
        );
        assert_eq!(
            classify(
                "On Motion to Suspend the Rules and Agree, as Amended",
                Some("H RES 20"),
                None
            ),
            "resolution"
        );
        assert_eq!(
            classify(
                "On the Resolution of Ratification Treaty Doc. 112-1",
                None,
                None
            ),
            "resolution"
        );
        assert_eq!(classify("Election of the Speaker", None, None), "other");
    }
}

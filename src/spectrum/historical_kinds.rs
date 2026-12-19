use std::sync::LazyLock;

use regex::Regex;

use super::kinds;

pub(super) fn classify(bill: &str, question: &str, description: &str) -> &'static str {
    let bill = normalized_measure(bill);
    let question = normalized(question);
    let description = normalized(description);

    if !question.is_empty() {
        // The structured question can identify the actual vote while the longer
        // description discusses the underlying measure or amendment.
        let kind = classify_action(&question, bill.as_deref());
        if kind != "other" {
            return kind;
        }
    }

    classify_action(&description, bill.as_deref())
}

fn normalized(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(|c: char| c.is_ascii_punctuation())
        .to_ascii_lowercase()
}

fn normalized_measure(bill: &str) -> Option<String> {
    let compact: String = bill
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '.')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let (kind, number) = compact.split_at(compact.find(|c: char| c.is_ascii_digit())?);
    if !number.bytes().all(|digit| digit.is_ascii_digit()) {
        return None;
    }
    let kind = match kind {
        "hr" | "s" => kind,
        "hres" | "hre" => "hres",
        "sres" | "sre" | "sr" => "sres",
        "hjres" | "hjr" | "hjre" => "hjres",
        "sjres" | "sjr" | "sjre" => "sjres",
        "hconres" | "hcr" | "hcre" | "hcres" | "hconr" | "hcon" => "hconres",
        "sconres" | "scr" | "scre" | "scres" | "sconr" => "sconres",
        _ => return None,
    };
    Some(format!("{kind}{number}"))
}

fn classify_action(text: &str, bill: Option<&str>) -> &'static str {
    static OVERRIDE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\bover (?:the )?(?:president(?:'s|s|ial|al) )?veto\b|\bveto notwithstanding\b|\bobjections of the president\b").unwrap()
    });
    static MEASURE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^(?:[hs][. ]*(?:(?:con[. ]*|j[. ]*)?r(?:es?)?[. ]*)?|[hs][. ]*(?:c|j)[. ]*r[. ]*)[0-9]+\b",
        )
        .unwrap()
    });
    static AMENDMENT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b(?:amendments?|amdts?)\b").unwrap());

    let starts = |prefixes: &[&str]| prefixes.iter().any(|prefix| text.starts_with(prefix));
    if starts(&["to override the veto", "to override a veto"])
        || ((starts(&["to pass ", "to pass,", "on passage", "passage"])) && OVERRIDE.is_match(text))
    {
        return "veto";
    }

    let resolution = bill.is_some_and(|bill| bill.contains("res"));
    // Voteview sometimes places a bill title before the measure number,
    // or leaves out "of" entirely (e.g. 61st House rolls 24 and 107).
    static PASSAGE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(?:on passage(?: of)?|to suspend (?:the )?rules(?: of the house)?,? and pass) ",
            r"(?:the |a )?(?:(?:[a-z-]+ )*(?:bill|joint resolution)\b|[hs][. ]*(?:r[. ]*)?[0-9]+\b)"
        ))
        .unwrap()
    });
    if text == "on passage of the bill"
        || (bill.is_some()
            && PASSAGE
                .find(text)
                .is_some_and(|m| !AMENDMENT.is_match(m.as_str())))
    {
        return if resolution { "resolution" } else { "passage" };
    }
    if matches!(
        text,
        "on the resolution" | "on the joint resolution" | "on the concurrent resolution"
    ) {
        return "resolution";
    }

    let kind = kinds::classify(text, bill, None);
    if !matches!(kind, "procedure" | "other") {
        return kind;
    }

    if starts(&[
        "to confirm the nomination",
        "to consent to the nomination",
        "to consent to the appointment",
        "to advise and consent to the nomination",
        "to advise and consent to nomination",
        "to advise and consent to the appointment",
    ]) {
        return "nomination";
    }

    if starts(&[
        "to advise and consent to the ratification",
        "to ratify the treaty",
    ]) {
        return "resolution";
    }

    if starts(&[
        "to amend ",
        "to agree to the amendment",
        "to agree to an amendment",
        "to agree to a substitute amendment",
        "to adopt the amendment",
        "to adopt an amendment",
    ]) || (starts(&[
        "to concur in ",
        "to recede and concur in ",
        "to substitute ",
    ]) && AMENDMENT.is_match(text.split(',').next().unwrap_or(text)))
    {
        return "amendment";
    }

    // Early Senate records often identify the bill by title alone, sometimes
    // after a Statutes at Large citation. Only examine the direct object.
    static BILL_TITLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^to pass,? (?:as amended,? )?(?:\([^)]*stat[^)]*\),? )?",
            r"(?:[a-z.'-]+,? ){0,10}?(?:bill|act)\b"
        ))
        .unwrap()
    });
    static INDIRECT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\b(?:amendments?|amdts?|resolution|motion|report|substitute|order|treaty)\b")
            .unwrap()
    });
    if let Some(title) = BILL_TITLE.find(text)
        && !INDIRECT.is_match(title.as_str())
    {
        return if resolution { "resolution" } else { "passage" };
    }

    if let Some(target) = [
        "to pass ",
        "to adopt ",
        "to agree to ",
        "to suspend the rules and pass ",
        "to suspend rules and pass ",
        "suspend the rules and pass",
    ]
    .iter()
    .find_map(|prefix| {
        text.strip_prefix(prefix)
            .map(|target| target.trim_start_matches([',', ' ']))
    }) {
        if target.starts_with("the conference report") || target.starts_with("conference report") {
            return "procedure";
        }
        if [
            "the resolution",
            "a resolution",
            "the joint resolution",
            "a joint resolution",
            "the concurrent resolution",
            "a concurrent resolution",
        ]
        .iter()
        .any(|prefix| target.starts_with(prefix))
        {
            return "resolution";
        }
        let measure = target
            .strip_prefix("the bill ")
            .or_else(|| target.strip_prefix("the act "))
            .unwrap_or(target);
        let target_kind = MEASURE
            .find(measure)
            .and_then(|m| normalized_measure(m.as_str()));
        if let Some(target_kind) = target_kind {
            if target_kind.contains("res") {
                return "resolution";
            }
            if text.starts_with("to pass ") || text.contains("rules and pass") {
                return "passage";
            }
        }
        if (text.starts_with("to pass ") || text.contains("rules and pass"))
            && (["the bill", "a bill", "the act", "an act"]
                .iter()
                .any(|prefix| target.starts_with(prefix))
                || (bill.is_some() && matches!(target, "" | "as amended" | "amended")))
        {
            return if resolution { "resolution" } else { "passage" };
        }
    }

    if kind == "procedure"
        || matches!(text, "to adjourn" | "to recess")
        || starts(&[
            "to adjourn ",
            "to recess ",
            "to order ",
            "to table ",
            "to lay on the table",
            "to recommit ",
            "to commit ",
            "to refer ",
            "to postpone ",
            "to reconsider ",
            "to suspend the rules",
            "to suspend rules",
            "to proceed to ",
            "to close further debate",
            "to go into executive session",
            "to resolve into the committee",
            "to resolve the house into",
            "to sustain the decision",
            "to approve the house journal",
            "to approve the journal",
            "to dispense with further proceedings",
            "to instruct the sergeant",
        ])
    {
        return "procedure";
    }

    // Mid-century records often end with the action, followed by notes
    // about the vote or the president's position. A successful motion or
    // amendment can also end in "passed", so check the subject first.
    static FINAL_ACTION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"[.,:;] (?:on )?(?:passage|passed|pass)(?:[.,;:]|$| (?:of|as amended|under|over|the bill|bill|the objections|required)\b)").unwrap()
    });
    static OTHER_ACTION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\b(?:motion to (?:table|recommit|reconsider|concur|agree|refer)|conference (?:report|stage)|agree with senate changes|previous question|cloture)\b").unwrap()
    });
    if let Some(id) = bill
        && MEASURE
            .find(text)
            .and_then(|m| normalized_measure(m.as_str()))
            .as_deref()
            == Some(id)
        && let Some(action) = FINAL_ACTION.find(text)
    {
        let subject = &text[..action.start()];
        if OTHER_ACTION.is_match(subject) {
            return "procedure";
        }
        if OVERRIDE.is_match(text)
            || text.contains(" veto")
            || text.contains("objections of the pres")
        {
            return "veto";
        }
        if resolution {
            return "resolution";
        }
        if !AMENDMENT.is_match(subject) {
            return "passage";
        }
    }

    "other"
}

#[cfg(test)]
mod tests {
    use super::classify;

    #[test]
    fn recognizes_named_senate_bills_without_counting_intermediate_votes() {
        for (bill, description) in [
            (
                "",
                "TO PASS THE BILL (1 STAT 73, APP. 9-24-1789), TO ESTABLISH THE JUDICIAL COURTS.",
            ),
            ("", "TO PASS THE GOVERNMENT SEAT BILL."),
            ("", "TO PASS THE H. R. BILL LAYING AN EMBARGO."),
            ("", "TO PASS, AS AMENDED, THE BILL."),
            ("", "TO PASS THE SENATE BILL GRANTING RELIEF."),
            (
                "HR13",
                "TO PASS (10-STAT. 745, JAN. 25, 1853), A BILL FOR THE PAYMENT OF CLAIMS.",
            ),
            ("S529", "TO PASS BILL S. 529. (P. 2551)"),
        ] {
            assert_eq!(classify(bill, "", description), "passage", "{description}");
        }
        for text in [
            "TO PASS THE MOTION TO POSTPONE THE BILL.",
            "TO PASS AN AMENDMENT TO THE HOUSE BILL.",
            "TO PASS A RESOLUTION CONCERNING THE BILL.",
            "TO ORDER ENGROSSMENT AND THIRD READING OF THE SENATE BILL.",
        ] {
            assert_ne!(classify("", "", text), "passage", "{text}");
        }
    }

    #[test]
    fn recognizes_measure_first_voteview_descriptions() {
        for (bill, text, expected) in [
            (
                "HR1752",
                "HR 1752. A BILL TO AMEND THE SELECTIVE TRAINING AND SERVICE ACT OF 1940, ON PASSAGE.",
                "passage",
            ),
            ("S375", "S 375. PASSAGE.", "passage"),
            (
                "HR2260",
                "HR 2260. EXTEND MILITARY DRAFT FOR FOUR YEARS. PASSED. YEA SUPPORTS PRESIDENT'S POSITION.",
                "passage",
            ),
            (
                "S57",
                "S. 57. PASSAGE OF AMENDED BILL AUTHORIZING $2.7 BILLION FOR HOUSING.",
                "passage",
            ),
            (
                "HJRE284",
                "H.J. RES. 284. MAKE SUPPLEMENTAL APPROPRIATION. PASSAGE.",
                "resolution",
            ),
            (
                "HR2256",
                "HR 2256. PASSAGE OVER PRES.' VETO. FAILED.",
                "veto",
            ),
            (
                "HR6127",
                "HR. 6127. MOTION TO TABLE A MOTION TO RECONSIDER CQ 57. PASSED.",
                "procedure",
            ),
            ("HR2010", "HR 2010. CONFERENCE REPORT. PASSED.", "procedure"),
            (
                "HR8302",
                "H.R. 8302. YATES AMENDMENT TO ELIMINATE FUNDS. PASSED.",
                "other",
            ),
            ("HR1", "HR 2. PASSAGE.", "other"),
            (
                "HR1",
                "HR 1. RECONSIDER THE BILL PASSED BY THE SENATE.",
                "other",
            ),
        ] {
            assert_eq!(classify(bill, "", text), expected, "{text}");
        }
    }

    #[test]
    fn recognizes_61st_house_passage_descriptions() {
        for (bill, description) in [
            (
                "HR10933",
                "ON PASSAGE OF THE CENSUS APPROPRIATION BILL, H.R. 10933.",
            ),
            ("HR22642", "ON PASSAGE H.R. 22642 (36 STAT 602, 6/23/1910)."),
            (
                "S6995",
                "TO SUSPEND THE RULES OF THE HOUSE AND PASS THE INDIANS BILL S. 6995.",
            ),
            ("HR32080", "TO SUSPEND RULES AND PASS BILL, H.R. 32080."),
        ] {
            assert_eq!(classify(bill, "", description), "passage");
        }
        assert_ne!(
            classify("HR123", "", "ON PASSAGE OF THE AMENDMENT TO THE BILL"),
            "passage"
        );
        assert_eq!(
            classify(
                "HJR88",
                "",
                "TO SUSPEND THE RULES OF THE HOUSE, AND PASS THE JOINT RESOLUTION H.J. RES. 88"
            ),
            "resolution"
        );
        assert_ne!(
            classify(
                "HR17869",
                "",
                "ON PASSAGE OF THE RESOLUTION INSTRUCTING THE HOUSE COMMITTEE"
            ),
            "passage"
        );
        assert_eq!(
            classify(
                "HR123",
                "",
                "ON PASSAGE OF THE BILL OVER THE PRESIDENT'S VETO"
            ),
            "veto"
        );
    }

    #[test]
    fn recognizes_historical_vote_actions() {
        for (bill, question, description, expected) in [
            (
                "HJR168",
                "",
                "TO ORDER THE PREVIOUS QUESTION ON H. J. RES. 168.",
                "procedure",
            ),
            ("HJR129", "On the Joint Resolution", "", "resolution"),
            (
                "HR2201",
                "",
                "TO SUSPEND RULES AND PASS H.R. 2201.",
                "passage",
            ),
            (
                "",
                "",
                "TO PASS S. 27, A BILL TO PROVIDE FOR A SUBSCRIPTION, OVER THE PRESIDENT'S VETO.",
                "veto",
            ),
            (
                "",
                "",
                "TO AMEND AN AMENDMENT TO THE GOVERNMENT SEAT BILL.",
                "amendment",
            ),
            (
                "",
                "",
                "TO ADVISE AND CONSENT TO THE APPOINTMENT OF AUGUSTUS W. BRADFORD.",
                "nomination",
            ),
            (
                "",
                "",
                "TO ADVISE AND CONSENT TO THE RATIFICATION OF THE TREATY WITH THE CREEK INDIANS.",
                "resolution",
            ),
            (
                "",
                "",
                "TO PASS A RESOLUTION PROVIDING THAT BOTH HOUSES ADJOURN.",
                "resolution",
            ),
            ("S20", "On Passage of the Bill", "", "passage"),
            ("HR13179", "", "", "other"),
            ("PN17", "", "", "other"),
        ] {
            assert_eq!(
                classify(bill, question, description),
                expected,
                "{question}: {description}"
            );
        }
    }

    #[test]
    fn identifies_the_action_from_the_structured_question_first() {
        assert_eq!(
            classify("SRES66", "On the Motion to Table", "TO AMEND S RES 66."),
            "procedure"
        );
        assert_eq!(
            classify(
                "HRES309",
                "On Agreeing to the Resolution",
                "TO APPROVE HR 2190."
            ),
            "resolution"
        );
        assert_eq!(
            classify(
                "HR7",
                "",
                "TO RECONSIDER THE VOTE TO PASS HR 7 OVER THE PRESIDENT'S VETO."
            ),
            "procedure"
        );
    }
}

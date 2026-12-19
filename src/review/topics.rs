use regex::RegexSet;
use std::sync::LazyLock;

// These labels describe what a turn mentions. A match does not establish the
// speaker's position or which amendment is before the House.
const RULES: &[(&str, &str)] = &[
    (
        r"\bsection\s+702\b|\b702\s+(?:program|authority|surveillance)\b",
        "Section 702",
    ),
    (
        r"\bwarrant\s+(?:requirements?|amendment)\b|\brequir(?:e[sd]?|ing)\s+(?:a\s+)?warrant\b|\bwarrant\s+(?:is|be|would be)\s+required\b",
        "Warrant requirement",
    ),
    (
        r"\b(?:immigration|visa|refugee)\s+vetting\b|\bvetting\s+(?:of\s+)?(?:all\s+)?(?:foreigners|immigrants|refugees|visa applicants)\b",
        "Immigration vetting",
    ),
    (
        r"\bcounter[-\s]?narcotics\b|\b(?:drug|fentanyl|narcotics)\s+traffick(?:ing|ers?)\b|\binternational\s+drug\s+crimes?\b",
        "Counternarcotics",
    ),
    (
        r"\belectronic\s+communications?\s+service\s+providers?\b|\bdefinition\s+of\s+(?:an?\s+)?[`'“”\x22]*service\s+providers?\b",
        "Electronic communication service providers",
    ),
    (
        r"\breporting\s+requirements?\b|\breport(?:ing)?\s+to\s+congress\b",
        "Reporting requirements",
    ),
    (
        r#"\babouts?[`'‘’“”"]+\s+(?:collections?|surveillance)\b|\babouts\s+(?:collections?|surveillance)\b"#,
        "Abouts collection",
    ),
];

static PATTERNS: LazyLock<RegexSet> = LazyLock::new(|| {
    regex::RegexSetBuilder::new(RULES.iter().map(|(pattern, _)| pattern))
        .case_insensitive(true)
        .build()
        .expect("valid subject patterns")
});

pub fn detect(body: &str) -> Vec<&'static str> {
    PATTERNS
        .matches(body)
        .into_iter()
        .map(|index| RULES[index].1)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::detect;

    #[test]
    fn detects_multiple_subjects_once_each() {
        assert_eq!(
            detect(
                "Under SECTION 702, a warrant would be required. The warrant requirement is debated."
            ),
            ["Section 702", "Warrant requirement"]
        );
    }

    #[test]
    fn detects_specific_substantive_language() {
        for (body, label) in [
            (
                "This enables vetting of all foreigners.",
                "Immigration vetting",
            ),
            (
                "We should address international drug crimes.",
                "Counternarcotics",
            ),
            (
                "The definition of ``electronic communication service provider'' would expand.",
                "Electronic communication service providers",
            ),
            (
                "This amendment is about reporting requirements.",
                "Reporting requirements",
            ),
            ("This prohibits ``abouts'' collection.", "Abouts collection"),
            ("This prohibits “about” collection.", "Abouts collection"),
        ] {
            assert_eq!(detect(body), [label]);
        }
    }

    #[test]
    fn abstains_on_generic_debate_and_near_matches() {
        assert!(
            detect(
                "I rise in support of this amendment. This bill is about collection,                  a warrant, national security, definitions and reporting. See section 7021."
            )
            .is_empty()
        );
    }
}

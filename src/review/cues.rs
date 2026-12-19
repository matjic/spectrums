use regex::RegexSet;
use std::sync::LazyLock;

// Private review hints. Matching a phrase is never a stance or a publication decision.
const RULES: &[(&str, &str)] = &[
    (
        r#"(?s)``.{1,180}\s.{1,180}''|“[^”]+”|"[^"]+"|\b(?:quote from|let me quote|in the words of|he said|she said|they said|said that|board says|who opposes|who supports|just said|said earlier)\b"#,
        "Quoted or reported speech may describe someone else’s position",
    ),
    (
        r"\b(?:would|could|might) (?:have )?vote(?:d)?\b|\bhad i been present\b",
        "A hypothetical vote may differ from the recorded choice",
    ),
    (
        r"\b(?:change(?:d)?|correct(?:ed)?) (?:my |the |his |her )?vote\b|\b(?:inadvertently|mistakenly|erroneously) (?:voted|recorded)\b",
        "A vote correction needs checking against the official roll",
    ),
    (
        r"\b(?:support|vote for|vote against|oppose)\b.{0,100}\b(?:only if|unless|provided that|so long as|on condition that)\b|\b(?:only if|unless|provided that|so long as)\b.{0,100}\b(?:support|vote for|vote against|oppose)\b",
        "The stated position depends on a condition",
    ),
    (
        r"\b(?:i am|i'm|we are) (?:strongly |firmly )?opposed\b(?:[.!?]|$)|\bi (?:rise in (?:strong )?(?:opposition to|support of) (?:this|the) amendment|object|claim (?:the )?time in opposition(?: to the amendment)?)\.$",
        "The object of the statement is unclear",
    ),
    (
        r"\b(?:support|favor|vote for)\b.{0,250}\b(?:oppose|opposed|opposition|vote against)\b|\b(?:oppose|opposed|opposition|vote against)\b.{0,250}\b(?:support|favor|vote for)\b|\b(?:this|the other) amendment\b.*\b(?:[a-z]+-[a-z]+|biggs|warrant) amendment\b|\b(?:[a-z]+-[a-z]+|biggs|warrant) amendment\b.*\bthis amendment\b",
        "Different positions may refer to different measures",
    ),
];

static PATTERNS: LazyLock<RegexSet> =
    LazyLock::new(|| RegexSet::new(RULES.iter().map(|r| r.0)).unwrap());

pub fn concerns(body: &str) -> Vec<&'static str> {
    let text = body.to_lowercase();
    let text = ["aye", "yes", "nay", "no"]
        .into_iter()
        .fold(text, |s, word| s.replace(&format!("``{word}''"), word));
    PATTERNS
        .matches(&text)
        .into_iter()
        .map(|i| RULES[i].1)
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_concrete_ambiguities() {
        assert!(
            !concerns("I urge a vote on this amendment and against the Jones-Smith amendment.")
                .is_empty()
        );
        assert!(!concerns("I rise in opposition to the amendment.").is_empty());
        assert!(!concerns("Here is a quote from a member:").is_empty());
        assert!(
            concerns("She said, ``I oppose this bill.''")
                .iter()
                .any(|x| x.contains("speech"))
        );
        assert!(
            concerns("I would have voted yes.")
                .iter()
                .any(|x| x.contains("hypothetical"))
        );
        assert!(
            concerns("I changed my vote.")
                .iter()
                .any(|x| x.contains("correction"))
        );
        assert!(
            concerns("I support the bill only if amended.")
                .iter()
                .any(|x| x.contains("condition"))
        );
        assert!(
            concerns("I am opposed.")
                .iter()
                .any(|x| x.contains("unclear"))
        );
        assert!(
            concerns("I support the bill and oppose the amendment.")
                .iter()
                .any(|x| x.contains("measures"))
        );
    }
    #[test]
    fn ignores_common_non_cues() {
        assert!(
            concerns(
                "I urge a ``yes'' vote. If this passes, we may benefit, but more work remains."
            )
            .is_empty()
        );
    }
}

use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

const BIGGS: &str = r"(?:the\s+)?(?:Biggs\s+(?:warrant\s+)?amendment|(?:this|the)\s+(?:warrant\s+)?amendment\s+(?:by|offered\s+by)\s+(?:Mr\.\s+)?Biggs)";
const BILL: &str = r"(?:passage\s+of\s+)?H\.\s*R\.\s*7888\b";

const SUPPORT: &str = r"\b(?:I\s+(?:rise\s+(?:today\s+)?in\s+(?:strong\s+)?support\s+of|(?:strongly\s+)?support|will\s+vote\s+for|(?:therefore\s*,?\s+)?urge\s+my\s+colleagues\s+to\s+(?:support|vote\s+for))|please\s+vote\s+for)\s+";
const OPPOSE: &str = r"\b(?:I\s+(?:rise\s+(?:today\s+)?in\s+(?:strong\s+)?opposition\s+to|(?:strongly\s+)?oppose|am\s+(?:strongly\s+)?opposed\s+to|will\s+vote\s+against)|I(?:,\s*therefore\s*,\s*|\s+)urge\s+my\s+colleagues\s+to\s+(?:oppose|reject|vote\s+against)|please\s+vote\s+against)\s+";

static RULES: LazyLock<Vec<(&str, &str, Regex)>> = LazyLock::new(|| {
    [
        ("Biggs warrant amendment", BIGGS),
        ("H.R. 7888 passage", BILL),
    ]
    .into_iter()
    .flat_map(|(target, name)| {
        [("Support", SUPPORT), ("Oppose", OPPOSE)].map(|(direction, advocacy)| {
            (
                target,
                direction,
                Regex::new(&format!(r"(?i){advocacy}{name}\b")).unwrap(),
            )
        })
    })
    .collect()
});

static QUOTES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s)``.*?''|“[^”]*”|"[^"]*""#).unwrap());
static END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[.!?](?:\s+|$)|[\r\n]{2,}").unwrap());
static UNCERTAIN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i)\b(?:if|unless|assuming|provided\s+that|so\s+long\s+as|on\s+condition|depending\s+on|had\s+I\s+been|would|could|might|maybe|pretend|imagine|suppose|said|says|saying|stated|wrote|written|quoted?|told|according\s+to)\b",
).unwrap()
});

fn sentence_breaks(text: &str) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
    END.find_iter(text).filter_map(|m| {
        let word = text[..m.start()]
            .rsplit(|c: char| !c.is_alphabetic())
            .next()
            .unwrap_or_default();
        let abbreviation = text.as_bytes()[m.start()] == b'.'
            && (word.len() == 1
                || ["mr", "ms", "mrs", "dr"]
                    .iter()
                    .any(|a| word.eq_ignore_ascii_case(a)));
        (!abbreviation).then(|| m.range())
    })
}

pub fn suggest(body: &str) -> Vec<Value> {
    // Replacing quoted bytes with spaces preserves the original excerpt offsets.
    let mut unquoted = body.as_bytes().to_vec();
    for quote in QUOTES.find_iter(body) {
        unquoted[quote.range()].fill(b' ');
        if quote
            .as_str()
            .trim_end_matches(['\'', '”', '"'])
            .ends_with(['.', '!', '?'])
        {
            unquoted[quote.end() - 1] = b'.';
        }
    }
    let unquoted = std::str::from_utf8(&unquoted).expect("masking quotes preserves UTF-8");
    let mut results = Vec::new();
    let mut start = 0;
    let sentences: Vec<_> = sentence_breaks(unquoted)
        .chain(std::iter::once(body.len()..body.len()))
        .map(|end| {
            let sentence = &unquoted[start..end.start];
            let offset = start;
            start = end.end;
            (
                offset,
                sentence,
                unquoted.as_bytes().get(end.start) == Some(&b'?'),
            )
        })
        .collect();

    for rules in RULES.as_chunks::<2>().0 {
        let mut matches = [None, None];
        let mut ambiguous = false;
        for &(offset, sentence, question) in &sentences {
            for (index, (_, _, pattern)) in rules.iter().enumerate() {
                for matched in pattern.find_iter(sentence) {
                    let range = offset + matched.start()..offset + matched.end();
                    let is_verbatim = &body[range.clone()] == matched.as_str();
                    if question || UNCERTAIN.is_match(sentence) || !is_verbatim {
                        ambiguous = true;
                    } else {
                        matches[index].get_or_insert(&body[range]);
                    }
                }
            }
        }
        if !ambiguous && let [Some(excerpt), None] | [None, Some(excerpt)] = matches {
            let (target, direction, _) = &rules[usize::from(matches[1].is_some())];
            results.push(json!({"target": target, "direction": direction, "excerpt": excerpt}));
        }
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_direct_positions_on_named_measures() {
        assert_eq!(
            suggest("Mr. Chair, I rise in opposition to this amendment by Mr. Biggs.")[0],
            json!({"target": "Biggs warrant amendment", "direction": "Oppose", "excerpt": "I rise in opposition to this amendment by Mr. Biggs"})
        );
        assert_eq!(
            suggest("I rise today in strong support of H.R. 7888.")[0]["direction"],
            "Support"
        );
        assert_eq!(
            suggest("I, therefore, urge my colleagues to oppose the Biggs amendment.")[0]["direction"],
            "Oppose"
        );
    }

    #[test]
    fn abstains_when_advocacy_is_unclear() {
        for body in [
            "I support this amendment.",
            "I support the Cline amendment to H.R. 7888.",
            "She said, ``I support the Biggs amendment.''",
            "He says I support the Biggs amendment.",
            "If the bill changes, I support H.R. 7888.",
            "I support H.R. 7888 only if the amendment passes.",
            "Had I been present, I would have voted for H.R. 7888.",
            "I support H.R. 7888. I oppose H.R. 7888.",
            "Maybe you know better on the Biggs amendment. We will find out. Pass the Biggs amendment.",
        ] {
            assert!(suggest(body).is_empty(), "{body}");
        }
    }
}

use regex::Regex;
use std::sync::LazyLock;

static SPEAKER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:Mr|Mrs|Ms|Miss|Dr)\. [A-Z][A-Za-z'’-]*(?: [A-Z][A-Za-z'’-]*)*(?: of [A-Z][a-z]+(?: [A-Z][a-z]+)*)?\. ").unwrap()
});

static ADDRESS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:Mr\.|Madam) (?:Acting )?(?:Speaker|Chair|Chairman|Chairwoman), ").unwrap()
});

static TIMING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\A(?:may i inquire (?:as to )?how much time (?:i have|is) remaining|how much time (?:do i have|is) remaining(?: on (?:dr|mr|ms|mrs)\. [a-z-]+'s [0-9]+ minutes?)?|i have the time|i (?:am prepared to close, and i )?reserve the balance of my time|i yield back (?:the balance of )?my time|i yield myself such time as i may consume|for (?:1|one) minute)[.?]\z").unwrap()
});

static YIELD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\A(?i:I yield|I have yielded) ",
        r"(?:(?:an additional )?(?:[0-9]+(?:\\[0-9]+/[0-9]+\\)? (?:minutes?|seconds?)|a minute)|the balance of my time|such time as (?:he|she) may consume) ",
        r"to the (?:distinguished )?gentle(?:man|woman)",
        r"(?: from (?:the great State of )?[A-Z][a-z]+(?: [A-Z][a-z]+)*)?",
        r"(?: \((?:Mr|Mrs|Ms|Miss|Dr)\. [A-Z][A-Za-z'’-]*(?: [A-Z][A-Za-z'’-]*)*\))?",
        r"(?:, (?:my friend(?: and colleague| and a member of the [A-Z][a-z]+ Committee)?|",
        r"(?:the )?(?:chairman|chairwoman|ranking member) of the [A-Z][a-z]+ Committee|",
        r"a [A-Z][a-z]+ Committee member and friend|the cosponsor of this amendment))?\.\z",
    )).unwrap()
});

static VOTE_REQUEST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\Ai (?:demand|request|ask for) (?:a recorded vote|the yeas and nays)\.\z")
        .unwrap()
});

static AT_DESK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\Ai have (?:an amendment|a motion) at the desk\.\z").unwrap()
});

static GENERAL_LEAVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)\Ai ask unanimous consent that all members have (?:[0-9]+|five) legislative days ",
        r"to revise and extend their remarks(?: and include extraneous material)?",
        r"(?: on (?:h\.r\.|h\. res\.|h\.j\. res\.|s\.) [0-9]+)?\.\z",
    ))
    .unwrap()
});

pub fn routine(body: &str) -> Option<&'static str> {
    let body = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let body = SPEAKER.replace(&body, "");
    let body = ADDRESS.replace(&body, "");
    let body = body.as_ref();

    if TIMING.is_match(body) {
        Some("Manages debate time")
    } else if YIELD.is_match(body) || body.eq_ignore_ascii_case("I yield to the gentleman.") {
        Some("Yields speaking time")
    } else if VOTE_REQUEST.is_match(body) {
        Some("Requests a recorded vote")
    } else if AT_DESK.is_match(body) {
        Some("Announces a filing at the desk")
    } else if GENERAL_LEAVE.is_match(body) {
        Some("Requests general leave to revise remarks")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::routine;

    #[test]
    fn identifies_standalone_procedure() {
        for body in [
            "Mr. JONES. Mr. Chair, I yield 1 minute to the gentleman from Ohio (Mr. Smith), the chairman of the Judiciary Committee.",
            "Mr. BIGGS. Mr. Chair, may I inquire how much time I have remaining.",
            "Mr. JORDAN. Mr. Chair, I am prepared to close, and I reserve the balance of my time.",
            r"Mr. HIMES. Mr. Chair, I yield 1\1/2\ minutes to the gentleman from New York (Mr. Goldman).",
            "Ms. LEE of Florida. Mr. Speaker, I have a motion at the desk.",
            "Mrs. LUNA. Mr. Speaker, I demand a recorded vote.",
            "Mr. Speaker, I ask unanimous consent that all Members have 5 legislative days to revise and extend their remarks and include extraneous material on H.R. 7888.",
        ] {
            assert!(routine(body).is_some(), "{body}");
        }
    }

    #[test]
    fn retains_stances_and_mixed_turns() {
        for body in [
            "Mr. Chair, I claim the time in opposition to the amendment.",
            "Mr. Chair, I rise in support of the amendment.",
            "Mrs. LUNA. Mr. Speaker, I object.",
            "I demand a recorded vote. The bill is flawed.",
            "The bill is flawed. I demand a recorded vote.",
            "I yield 1 minute to the gentleman from Florida (Mr. Rutherford), who opposes the bill.",
            "I yield 1 minute to the gentleman from New York (Mr. Goldman). He opposes the bill.",
            "I would have voted ``aye'' on rollcall No. 117.",
            "He said, \"I demand a recorded vote.\"",
            "I have an amendment at the desk to end this program.",
        ] {
            assert_eq!(routine(body), None, "{body}");
        }
    }
}

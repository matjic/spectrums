/// Identify a single bill or resolution from a House or Senate measure label.
pub(super) fn identify(congress: i32, measure: &str) -> Option<String> {
    let measure = measure.trim();
    let (kind, number) = measure.split_at(measure.find(|c: char| c.is_ascii_digit())?);
    let kind: String = kind
        .chars()
        .filter(|c| *c != '.' && !c.is_whitespace())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if !matches!(
        kind.as_str(),
        "hr" | "hres" | "hjres" | "hconres" | "s" | "sres" | "sjres" | "sconres"
    ) || !number.bytes().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let number = number.parse::<u32>().ok().filter(|&n| n > 0)?;
    (congress > 0).then(|| format!("{congress}-{kind}-{number}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_house_and_senate_measure_spellings() {
        for (measure, id) in [
            ("H R 7888", "118-hr-7888"),
            ("H.R. 7888", "118-hr-7888"),
            ("H RES 0024", "118-hres-24"),
            ("H.J.Res. 100", "118-hjres-100"),
            ("H CON RES 119", "118-hconres-119"),
            (" S. 5355 ", "118-s-5355"),
            ("S.Res. 47", "118-sres-47"),
            ("s j res 60", "118-sjres-60"),
            ("S.Con.Res.43", "118-sconres-43"),
        ] {
            assert_eq!(identify(118, measure).as_deref(), Some(id));
        }
        assert_ne!(identify(118, "H R 7888"), identify(119, "H R 7888"));
    }

    #[test]
    fn rejects_labels_without_one_supported_numbered_measure() {
        for measure in [
            "",
            "QUORUM",
            "PN1690",
            "SN 5",
            "Treaty Doc 117-1",
            "H.Amdt. 20",
            "S.Amdt. 21",
            "H.R. 0",
            "H.R. +5",
            "H.R. 1, S. 2",
            "H.R. 12 34",
            "Motion on H.R. 1",
        ] {
            assert_eq!(identify(118, measure), None, "{measure}");
        }
        assert_eq!(identify(0, "H.R. 1"), None);
    }
}

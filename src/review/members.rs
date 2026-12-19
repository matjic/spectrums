use anyhow::{Context, Result, ensure};
use chrono::NaiveDate;
use serde::Serialize;
use sqlx::{FromRow, PgPool};

#[derive(Debug, Serialize, FromRow)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub state: String,
    pub district: Option<i32>,
    pub party: String,
}

pub async fn eligible(pool: &PgPool, date: &str, speaker: &str, body: &str) -> Result<Vec<Member>> {
    let mut members = roster(pool, date).await?;
    members.retain(matcher(speaker, body));
    Ok(members)
}

pub fn matcher(speaker: &str, body: &str) -> impl Fn(&Member) -> bool + use<> {
    let speaker = normalize(speaker);
    let state = opening_state(&speaker, body);
    move |member| {
        state.is_none_or(|state| state == member.state) && matches_speaker(&member.name, &speaker)
    }
}

pub async fn roster(pool: &PgPool, date: &str) -> Result<Vec<Member>> {
    let parsed = NaiveDate::parse_from_str(date, "%Y-%m-%d").context("invalid floor turn date")?;
    ensure!(
        date.len() == 10 && parsed.to_string() == date,
        "invalid floor turn date"
    );
    let mut members = sqlx::query_as::<_, Member>(
        "SELECT DISTINCT ON (m.bioguide) m.bioguide AS id, m.name, t.state, t.district, t.party
         FROM member_terms t JOIN members m USING (version_id, bioguide)
         WHERE t.chamber = 'house' AND t.start_date <= $1::text::date AND $1::text::date < t.end_date
         ORDER BY m.bioguide, t.start_date DESC, t.version_id DESC",
    )
    .bind(date)
    .fetch_all(pool)
    .await?;
    members.sort_by(|a, b| (&a.name, &a.state, &a.id).cmp(&(&b.name, &b.state, &b.id)));
    Ok(members)
}

fn normalize(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_uppercase()
        .chars()
        .map(|character| match character {
            'Á' | 'À' | 'Â' | 'Ä' | 'Ã' => 'A',
            'É' | 'È' | 'Ê' | 'Ë' => 'E',
            'Í' | 'Ì' | 'Î' | 'Ï' => 'I',
            'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' => 'O',
            'Ú' | 'Ù' | 'Û' | 'Ü' => 'U',
            'Ñ' => 'N',
            'Ç' => 'C',
            '’' => '\'',
            _ => character,
        })
        .collect()
}

fn matches_speaker(name: &str, speaker: &str) -> bool {
    if speaker.is_empty() {
        return false;
    }
    let name = normalize(name);
    let name = match name.rsplit_once(' ') {
        Some((name, suffix))
            if matches!(
                suffix.trim_end_matches('.'),
                "JR" | "SR" | "II" | "III" | "IV" | "V"
            ) =>
        {
            name.trim_end_matches(',')
        }
        _ => &name,
    };
    name == speaker
        || name
            .strip_suffix(speaker)
            .is_some_and(|prefix| prefix.ends_with(' '))
}

fn opening_state(speaker: &str, body: &str) -> Option<&'static str> {
    let (title, rest) = body.trim_start().split_once(char::is_whitespace)?;
    if !matches!(title, "Mr." | "Mrs." | "Ms." | "Miss") {
        return None;
    }
    let (opening, _) = rest.split_once('.')?;
    let (name, state) = opening.split_once(" of ")?;
    if normalize(name) != speaker {
        return None;
    }
    match normalize(state).as_str() {
        "ALABAMA" => Some("AL"),
        "ALASKA" => Some("AK"),
        "AMERICAN SAMOA" => Some("AS"),
        "ARIZONA" => Some("AZ"),
        "ARKANSAS" => Some("AR"),
        "CALIFORNIA" => Some("CA"),
        "COLORADO" => Some("CO"),
        "CONNECTICUT" => Some("CT"),
        "DELAWARE" => Some("DE"),
        "DISTRICT OF COLUMBIA" | "THE DISTRICT OF COLUMBIA" => Some("DC"),
        "FLORIDA" => Some("FL"),
        "GEORGIA" => Some("GA"),
        "GUAM" => Some("GU"),
        "HAWAII" => Some("HI"),
        "IDAHO" => Some("ID"),
        "ILLINOIS" => Some("IL"),
        "INDIANA" => Some("IN"),
        "IOWA" => Some("IA"),
        "KANSAS" => Some("KS"),
        "KENTUCKY" => Some("KY"),
        "LOUISIANA" => Some("LA"),
        "MAINE" => Some("ME"),
        "MARYLAND" => Some("MD"),
        "MASSACHUSETTS" => Some("MA"),
        "MICHIGAN" => Some("MI"),
        "MINNESOTA" => Some("MN"),
        "MISSISSIPPI" => Some("MS"),
        "MISSOURI" => Some("MO"),
        "MONTANA" => Some("MT"),
        "NEBRASKA" => Some("NE"),
        "NEVADA" => Some("NV"),
        "NEW HAMPSHIRE" => Some("NH"),
        "NEW JERSEY" => Some("NJ"),
        "NEW MEXICO" => Some("NM"),
        "NEW YORK" => Some("NY"),
        "NORTH CAROLINA" => Some("NC"),
        "NORTH DAKOTA" => Some("ND"),
        "NORTHERN MARIANA ISLANDS" | "THE NORTHERN MARIANA ISLANDS" => Some("MP"),
        "OHIO" => Some("OH"),
        "OKLAHOMA" => Some("OK"),
        "OREGON" => Some("OR"),
        "PENNSYLVANIA" => Some("PA"),
        "PUERTO RICO" => Some("PR"),
        "RHODE ISLAND" => Some("RI"),
        "SOUTH CAROLINA" => Some("SC"),
        "SOUTH DAKOTA" => Some("SD"),
        "TENNESSEE" => Some("TN"),
        "TEXAS" => Some("TX"),
        "UTAH" => Some("UT"),
        "VERMONT" => Some("VT"),
        "VIRGIN ISLANDS" | "THE VIRGIN ISLANDS" => Some("VI"),
        "VIRGINIA" => Some("VA"),
        "WASHINGTON" => Some("WA"),
        "WEST VIRGINIA" => Some("WV"),
        "WISCONSIN" => Some("WI"),
        "WYOMING" => Some("WY"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_complete_speaker_words_and_handles_name_suffixes() {
        assert!(matches_speaker("Jefferson Van Drew", "VAN DREW"));
        assert!(matches_speaker("Sanford D. Bishop, Jr.", "BISHOP"));
        assert!(matches_speaker("Brian O’Neill", "O'NEILL"));
        assert!(matches_speaker("Vicente González", "GONZALEZ"));
        assert!(matches_speaker("Mike D. Rogers", "ROGERS"));
        assert!(matches_speaker("Harold Rogers", "ROGERS"));
        assert!(!matches_speaker("Harold Rogers", "MIKE ROGERS"));
        assert!(!matches_speaker("Bishop A. Example", "BISHOP"));
        assert!(!matches_speaker("Jonathan Mansfield", "FIELD"));
    }

    #[test]
    fn only_uses_state_qualifiers_in_the_matching_opening() {
        assert_eq!(
            opening_state("BISHOP", "  Mr. BISHOP of North Carolina. I rise."),
            Some("NC")
        );
        assert_eq!(
            opening_state("VAN DREW", "Mr. VAN DREW of New Jersey. I rise."),
            Some("NJ")
        );
        assert_eq!(
            opening_state("LEE", "Ms. LEE. I thank Ms. LEE of Florida."),
            None
        );
        assert_eq!(opening_state("LEE", "Mr. BISHOP of Georgia. I rise."), None);
    }
}

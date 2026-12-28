use std::collections::BTreeSet;

use anyhow::{Context, Result, ensure};
use regex::Regex;

use super::fetch;

/// Return the roll numbers published in the House Clerk's session index.
pub async fn numbers(client: &reqwest::Client, year: i32) -> Result<Vec<i32>> {
    let congress = (year - 1789) / 2 + 1;
    let session = if year % 2 == 1 { "1st" } else { "2nd" };
    let (links, pagination) = patterns(year)?;
    let mut rolls = BTreeSet::new();
    let mut expected_total = None;

    for page in 1.. {
        let url = format!(
            "https://clerk.house.gov/Votes/MemberVotes?Page={page}&CongressNum={congress}&Session={session}"
        );
        let body = fetch::get(client, &url).await?;
        let html = std::str::from_utf8(&body).with_context(|| format!("decode {url}"))?;
        let (first, last, total, page_rolls) =
            parse_page(html, &links, &pagination).with_context(|| format!("parse {url}"))?;

        ensure!(
            first == rolls.len() + 1 && total == *expected_total.get_or_insert(total),
            "House Clerk pagination changed while reading {url}"
        );
        rolls.extend(page_rolls);
        ensure!(
            rolls.len() == last,
            "duplicate roll numbers across House Clerk index pages at {url}"
        );

        if last == total {
            break;
        }
    }

    Ok(rolls.into_iter().collect())
}

fn patterns(year: i32) -> Result<(Regex, Regex)> {
    let links = Regex::new(&format!(r#"href="/Votes/{year}([0-9]+)[?"]"#))?;
    let pagination =
        Regex::new(r#"class="pagination_info">([0-9]+) - ([0-9]+) of ([0-9]+) Results?\b"#)?;
    Ok((links, pagination))
}

fn parse_page(
    html: &str,
    links: &Regex,
    pagination: &Regex,
) -> Result<(usize, usize, usize, BTreeSet<i32>)> {
    let bounds = pagination
        .captures(html)
        .context("missing House Clerk pagination")?;
    let first = bounds[1].parse::<usize>()?;
    let last = bounds[2].parse::<usize>()?;
    let total = bounds[3].parse::<usize>()?;
    ensure!(
        first > 0 && first <= last && last <= total,
        "invalid House Clerk pagination bounds"
    );

    let rolls = links
        .captures_iter(html)
        .map(|link| link[1].parse::<i32>())
        .collect::<Result<BTreeSet<_>, _>>()?;
    ensure!(
        !rolls.contains(&0) && rolls.len() == last - first + 1,
        "unexpected number of House Clerk vote links"
    );

    Ok((first, last, total, rolls))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_roll_accepts_singular_and_plural_pagination() -> Result<()> {
        let (links, pagination) = patterns(2027)?;
        for label in ["Result", "Results"] {
            let page = format!(
                r#"<div class="pagination_info">1 - 1 of 1 {label}</div><a href="/Votes/20271">Vote</a>"#
            );
            let (_, _, total, rolls) = parse_page(&page, &links, &pagination)?;
            assert_eq!(total, 1);
            assert_eq!(rolls, BTreeSet::from([1]));
        }
        Ok(())
    }

    #[test]
    fn extracts_unique_rolls_in_numeric_order() -> Result<()> {
        let (links, pagination) = patterns(2025)?;
        let html = r#"
            <div class="pagination_info">11 - 12 of 12 Results</div>
            <a href="/Votes/202510?Page=3">View Details</a>
            <a href="/Votes/20252">Vote Details</a>
            <a href="/Votes/20252">View Details</a>
            <a href="/Votes/20252?Page=2">2</a>
            <a href="/Votes/202497">Prior year</a>
        "#;

        let (first, last, total, rolls) = parse_page(html, &links, &pagination)?;
        assert_eq!((first, last, total), (11, 12, 12));
        assert_eq!(rolls.into_iter().collect::<Vec<_>>(), vec![2, 10]);
        assert!(parse_page("<html>Unavailable</html>", &links, &pagination).is_err());
        assert!(parse_page(&html.replace("11 - 12", "10 - 12"), &links, &pagination).is_err());
        Ok(())
    }
}

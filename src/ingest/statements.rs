use super::{
    fetch,
    floor::{self, Turn},
    office, store,
};
use crate::evidence::Evidence;
use anyhow::{Context, Result, ensure};
use sqlx::{PgPool, Postgres, Transaction, types::Json};

const DATE: &str = "2024-04-12";
const PAGE: &str = "H2328";
// An unchanged opening fragment alone cannot rule out a later correction.
fn verify_block(bytes: &[u8], tag: &str, expected: &str) -> Result<()> {
    use sha2::{Digest, Sha256};
    let html = std::str::from_utf8(bytes)?;
    let (_, body) = html
        .split_once(&format!("<{tag}>"))
        .context("missing source block")?;
    let (body, _) = body
        .split_once(&format!("</{tag}>"))
        .context("incomplete source block")?;
    let text = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let digest = format!("{:x}", Sha256::digest(text));
    ensure!(
        digest == expected,
        "{tag} source changed ({digest}). Review before updating its digest."
    );
    Ok(())
}

fn record_url(date: &str, page: &str) -> String {
    format!("https://www.govinfo.gov/content/pkg/CREC-{date}/html/CREC-{date}-pt1-Pg{page}.htm")
}

async fn capture(
    tx: &mut Transaction<'_, Postgres>,
    key: &str,
    url: &str,
    bytes: &[u8],
) -> Result<(i64, bool)> {
    if let Some(id) = store::capture(tx, key, url, bytes).await? {
        return Ok((id, true));
    }
    let id = sqlx::query_scalar("SELECT version_id FROM sources WHERE source_key=$1")
        .bind(key)
        .fetch_one(&mut **tx)
        .await?;
    Ok((id, false))
}

async fn save_turns(
    tx: &mut Transaction<'_, Postgres>,
    url: &str,
    bytes: &[u8],
    turns: &[Turn],
) -> Result<i64> {
    ensure!(!turns.is_empty(), "no recognizable speaker turns in {url}");
    let (id, new) = capture(tx, url, url, bytes).await?;
    if new {
        sqlx::query(
            "INSERT INTO floor_turns(version_id,ordinal,page,speaker,body)
          SELECT $1, n, item->>'page', item->>'speaker', item->>'text'
          FROM jsonb_array_elements($2) WITH ORDINALITY AS turns(item,n)",
        )
        .bind(id)
        .bind(Json(turns))
        .execute(&mut **tx)
        .await?;
    }
    Ok(id)
}

pub async fn collect(pool: &PgPool, date: &str, page: &str) -> Result<()> {
    let url = record_url(date, page);
    let bytes = fetch::get(&fetch::client()?, &url).await?;
    let turns = floor::parse(&bytes, date, page)?;
    let mut tx = pool.begin().await?;
    let id = save_turns(&mut tx, &url, &bytes, &turns).await?;
    tx.commit().await?;
    crate::review::automate(pool, Some(id)).await?;
    println!(
        "Source version {id}: {} candidate turns for review",
        turns.len()
    );
    Ok(())
}

fn match_turn(item: &Evidence, turns: &[Turn]) -> Result<i32> {
    let (source, fragment) = item
        .url
        .split_once("#:~:text=")
        .context("missing exact passage")?;
    ensure!(
        source == record_url(DATE, PAGE) && item.date == DATE,
        "unexpected floor source or date"
    );
    let anchor = percent_encoding::percent_decode_str(fragment).decode_utf8()?;
    ensure!(anchor.len() >= 25, "insufficient anchor");
    let mut matches = turns
        .iter()
        .enumerate()
        .filter(|(_, turn)| turn.text.starts_with(anchor.as_ref()));
    let (index, turn) = matches.next().context("source passage missing")?;
    ensure!(matches.next().is_none(), "ambiguous passage");
    let surname = item
        .speaker
        .split_whitespace()
        .next_back()
        .context("missing speaker")?;
    ensure!(
        turn.speaker.eq_ignore_ascii_case(surname),
        "speaker mismatch"
    );
    let page = item
        .locator
        .split_whitespace()
        .next_back()
        .unwrap_or("")
        .split('–')
        .next();
    ensure!(page == Some(turn.page.as_str()), "opening page mismatch");
    Ok(i32::try_from(index + 1)?)
}

pub async fn publish(pool: &PgPool) -> Result<()> {
    let items = crate::Case::load().map_err(anyhow::Error::msg)?.evidence;
    let client = fetch::client()?;
    let url = record_url(DATE, PAGE);
    let office_url = items
        .iter()
        .find(|e| e.kind == "Office release")
        .context("missing office records")?
        .url
        .as_str();
    ensure!(
        office_url.starts_with("https://jayapal.house.gov/"),
        "invalid release host"
    );
    let bytes = fetch::get(&client, &url)
        .await
        .context("fetch Congressional Record")?;
    let turns = floor::parse(&bytes, DATE, PAGE)?;
    let release = fetch::get(&client, office_url)
        .await
        .context("fetch office release")?;
    verify_block(
        &bytes,
        "pre",
        "a1394da2d9eaabc35dcf99818064fe31ddab5d821e095786559ed33b7e5b9dc2",
    )?;
    verify_block(
        &release,
        "article",
        "6a34b862d61d0e82d0f42ca5acd3fbede19d90ecba4b109d434d9ea079f24dae",
    )?;
    let mut ordinals = Vec::new();
    for item in &items {
        ordinals.push(if item.kind == "Floor remarks" {
            Some(match_turn(item, &turns).with_context(|| item.event_id.clone())?)
        } else {
            office::verify(&release, item).with_context(|| item.event_id.clone())?;
            None
        });
    }

    let mut tx = pool.begin().await?;
    let floor_id = save_turns(&mut tx, &url, &bytes, &turns).await?;
    let (office_id, _) = capture(&mut tx, office_url, office_url, &release).await?;
    let manifest = serde_json::to_vec(&(floor_id, office_id, &items, &ordinals))?;
    let (id, new) = capture(
        &mut tx,
        "section-702-statements",
        "embedded:section-702",
        &manifest,
    )
    .await?;
    if new {
        for (item, ordinal) in items.iter().zip(ordinals) {
            let source = if ordinal.is_some() {
                floor_id
            } else {
                office_id
            };
            sqlx::query(
                "INSERT INTO statement_records(publication_id,event_id,source_version,turn_ordinal,
                event_date,kind,member_id,speaker,summary,locator,url)
                VALUES ($1,$2,$3,$4,$5::date,$6,$7,$8,$9,$10,$11)",
            )
            .bind(id)
            .bind(&item.event_id)
            .bind(source)
            .bind(ordinal)
            .bind(&item.date)
            .bind(&item.kind)
            .bind(&item.member_id)
            .bind(&item.speaker)
            .bind(&item.summary)
            .bind(&item.locator)
            .bind(&item.url)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    crate::review::automate(pool, Some(floor_id)).await?;
    println!(
        "Publication {id}: {} selected statements, {} floor candidates",
        items.len(),
        turns.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn content_change_requires_review() {
        let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        verify_block(b"<pre> abc </pre>", "pre", digest).unwrap();
        assert!(verify_block(b"<pre> abc changed </pre>", "pre", digest).is_err());
    }
    #[test]
    fn publication_requires_unique_source_page_and_speaker() {
        let item = crate::Case::load()
            .unwrap()
            .evidence
            .into_iter()
            .find(|e| e.kind == "Floor remarks")
            .unwrap();
        let turn = || Turn {
            page: "H2334".into(),
            speaker: "JAYAPAL".into(),
            text: "Ms. JAYAPAL. Mr. Chair, we have a critical opportunity today to stand up".into(),
        };
        assert_eq!(match_turn(&item, &[turn()]).unwrap(), 1);
        assert!(match_turn(&item, &[turn(), turn()]).is_err());
        assert!(
            match_turn(
                &item,
                &[Turn {
                    page: "H2335".into(),
                    ..turn()
                }]
            )
            .is_err()
        );
        assert!(
            match_turn(
                &item,
                &[Turn {
                    speaker: "OTHER".into(),
                    ..turn()
                }]
            )
            .is_err()
        );
    }
}

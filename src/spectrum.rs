// Chamber-wide PCA. Each column represents a distinct bill.
pub(crate) mod amendments;
mod attribution;
mod custom_cache;
mod diagnostics;
mod historical;
mod historical_kinds;
mod historical_party;
mod historical_record;
mod kinds;
mod voteview;
pub(crate) use historical::{import, realign};
mod topic_export;
mod topics;
mod trends;
mod validation;
mod wide;
use anyhow::{Result, ensure};
use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};
use tokio::sync::OnceCell;
pub(crate) use trends::trends;

#[derive(Default)]
pub(crate) struct Period {
    pub(crate) data: OnceCell<Data>,

    validation: [OnceCell<Value>; 2],

    projection: OnceCell<Projection>,
    stability: OnceCell<[Option<f64>; 2]>,
    participation: OnceCell<Participation>,
}

struct Participation {
    rolls: usize,
    votes: HashMap<String, usize>,
}

impl Participation {
    async fn modern(pool: &PgPool, congress: i32, chamber: Chamber) -> Result<Self> {
        // Vacated roll numbers have no casts. Keep the denominator chamber-wide,
        // even for members who served only part of the Congress.
        let rows: Vec<(Option<String>, i64)> = sqlx::query_as(
            "WITH selected AS (
                SELECT version_id FROM rolls WHERE congress=$1 AND chamber=$2
                  AND EXISTS (SELECT 1 FROM cast_records c WHERE c.version_id=rolls.version_id)
             )
             SELECT NULL::text, count(*) FROM selected
             UNION ALL
             SELECT m.bioguide, count(*)
             FROM selected JOIN cast_records c USING(version_id)
             JOIN members m ON c.source_id=CASE WHEN $2='house' THEN m.bioguide ELSE m.lis END
             WHERE lower(btrim(c.choice)) <> 'not voting' GROUP BY m.bioguide",
        )
        .bind(congress)
        .bind(chamber.as_str())
        .fetch_all(pool)
        .await?;
        let mut totals = Self {
            rolls: 0,
            votes: HashMap::new(),
        };
        for (id, n) in rows {
            if let Some(id) = id {
                totals.votes.insert(id, n as usize);
            } else {
                totals.rolls = n as usize;
            }
        }
        Ok(totals)
    }

    fn attach(&self, value: &mut Value) {
        value["congress_rolls"] = json!(self.rolls);
        if let Some(members) = value["members"].as_array_mut() {
            for member in members {
                let votes = member["id"]
                    .as_str()
                    .and_then(|id| self.votes.get(id))
                    .copied()
                    .unwrap_or(0);
                member["congress_votes"] = json!(votes);
            }
        }
    }
}
type Cache = Arc<[Period; (LAST - FIRST + 1) as usize]>;
pub(crate) type App = (PgPool, [Cache; 2]);

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Chamber {
    #[default]
    House,
    Senate,
}
impl Chamber {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::House => "house",
            Self::Senate => "senate",
        }
    }
}

#[derive(serde::Deserialize)]
pub(crate) struct ChamberQuery {
    #[serde(default)]
    pub chamber: Chamber,
}
pub(crate) const FIRST: i32 = 107;
pub(crate) use crate::ingest::LAST_CONGRESS as LAST;

pub fn routes(pool: PgPool) -> Router {
    let router = Router::new()
        .route(
            "/archive/spectrum",
            get(|| async { crate::page(include_str!("spectrum.html"), true) }),
        )
        .route(
            "/archive/spectrum/trends",
            get(|| async { crate::page(include_str!("spectrum/trends.html"), true) }),
        )
        .route(
            "/archive/spectrum/trends.json",
            get(|| async {
                Json(
                    serde_json::from_str::<Value>(include_str!("../data/house-trends.json"))
                        .expect("validated analysis snapshot"),
                )
            }),
        )
        .route(
            "/archive/spectrum.json",
            get(snapshot).layer(axum::Extension(Arc::new(custom_cache::CustomCache::<
                CustomFit,
            >::default()))),
        )
        .route(
            "/archive/historical",
            get(|| async { crate::page(include_str!("spectrum/historical.html"), true) }),
        )
        .route("/archive/spectrum/topics.json", get(topics::catalog))
        .route("/archive/historical.json", get(historical_record::record))
        .route(
            "/archive/spectrum/history.json",
            get(history).layer(axum::Extension(HistoryCache::default())),
        )
        .route(
            "/archive/spectrum/validation",
            get(|| async { crate::page(include_str!("spectrum/validation.html"), true) }),
        )
        .route("/archive/spectrum/validation.json", get(validation_report))
        .merge(crate::neighbors::routes());
    let router = if std::env::var("SPECTRUM_EXPORT").as_deref() == Ok("1") {
        router
            .route(
                "/archive/spectrum/topic-data.json",
                get(topic_export::export),
            )
            .route(
                "/archive/historical/period.json",
                get(historical_record::period_records),
            )
    } else {
        router
    };
    router.with_state((pool, Default::default()))
}

#[derive(serde::Deserialize)]
struct Selection {
    topic: Option<String>,
    types: Option<String>,
    congress: Option<i32>,
    #[serde(default)]
    chamber: Chamber,
    #[serde(default)]
    mode: Mode,
}

fn failure(e: anyhow::Error) -> StatusCode {
    eprintln!("Spectrum: {e:#}");
    StatusCode::INTERNAL_SERVER_ERROR
}

const ANCHOR: i32 = 118;
type Matrix = [[f64; 2]; 2];
const IDENTITY: Matrix = [[1., 0.], [0., 1.]];

#[derive(Clone, Copy, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Raw,
    #[default]
    Sign,
    Aligned,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy)]
struct Orientation {
    mode: Mode,
    reference: Option<i32>,
    shared: usize,
    fit: Option<f64>,
    matrix: Matrix,
    flipped: [bool; 2],
}

impl Orientation {
    fn identity(mode: Mode) -> Self {
        Self {
            mode,
            reference: None,
            shared: 0,
            fit: None,
            matrix: IDENTITY,
            flipped: [false; 2],
        }
    }

    fn next(&self, reference: i32, previous: &Projection, current: &Projection) -> Self {
        let pairs: Vec<_> = current
            .indices
            .iter()
            .filter_map(|(id, &index)| {
                let point = current.point(index)?;
                let other = previous.point(*previous.indices.get(id)?)?;
                Some((point, self.matrix.map(|row| dot(&row, &other))))
            })
            .collect();
        let mut next = Self {
            reference: Some(reference),
            shared: pairs.len(),
            ..Self::identity(self.mode)
        };
        if let Some((matrix, fit)) = crate::alignment::align(&pairs, self.mode == Mode::Aligned) {
            next.fit = Some(fit);
            next.matrix = matrix;
            if self.mode == Mode::Sign {
                next.flipped = [matrix[0][0] < 0., matrix[1][1] < 0.];
            }
        }
        next
    }
}

// A fixed anchor makes the displayed orientation independent of navigation order.
// Retain raw scores and loadings so every view uses exactly the same fit.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Projection {
    indices: BTreeMap<String, usize>,
    components: Vec<Component>,
    columns: Vec<Vec<f64>>,
}

impl Projection {
    fn point(&self, index: usize) -> Option<[f64; 2]> {
        Some([
            self.components.first()?.scores[index],
            self.components.get(1)?.scores[index],
        ])
    }
}

async fn projection<'a>(
    pool: &PgPool,
    cache: &'a Cache,
    congress: i32,
    chamber: Chamber,
) -> Result<&'a Projection> {
    let index = (congress - FIRST) as usize;
    let period = &cache[index];
    period
        .projection
        .get_or_try_init(|| async {
            period
                .data
                .get_or_try_init(|| eligible(pool, congress, chamber))
                .await?;
            let dataset = cache.clone();
            tokio::task::spawn_blocking(move || calculate(dataset[index].data.get().unwrap()))
                .await?
        })
        .await
}

async fn view(
    pool: &PgPool,
    cache: &Cache,
    congress: i32,
    mode: Mode,
    chamber: Chamber,
) -> Result<Value> {
    let mut orientation = Orientation::identity(mode);
    let raw = projection(pool, cache, congress, chamber).await?;
    if raw.components.is_empty() {
        let data = cache[(congress - FIRST) as usize].data.get().unwrap();
        let mut response = unplotted(data, congress);
        response["alignment"] = json!(orientation);
        return Ok(response);
    }
    if mode != Mode::Raw && congress != ANCHOR {
        let step = (congress - ANCHOR).signum();
        let mut reference = ANCHOR;
        let mut previous = projection(pool, cache, reference, chamber).await?;
        while reference != congress {
            let current = projection(pool, cache, reference + step, chamber).await?;
            orientation = orientation.next(reference, previous, current);
            previous = current;
            reference += step;
        }
    }
    let index = (congress - FIRST) as usize;
    let period = &cache[index];
    let stability = period
        .stability
        .get_or_try_init(|| async {
            let dataset = cache.clone();
            tokio::task::spawn_blocking(move || {
                let period = &dataset[index];
                split_stability(
                    &period.data.get().unwrap().bills,
                    &period.projection.get().unwrap().columns,
                )
            })
            .await
        })
        .await?;
    Ok(render(
        period.data.get().unwrap(),
        raw,
        congress,
        orientation,
        *stability,
        chamber,
    ))
}

// Early rolls can be counted before there is enough variation to draw a map.
fn unplotted(data: &Data, congress: i32) -> Value {
    json!({"congress": congress, "axes": [], "members": [],
           "rolls": data.bills.len(), "available": data.available})
}

// Keep enough to reorient scores and loadings without retaining the vote matrix.
struct CustomFit {
    raw: Projection,
    data: Data,
    stability: [Option<f64>; 2],
    response: Value,
}

impl CustomFit {
    fn build(mut data: Data, congress: i32, chamber: Chamber) -> Result<Self> {
        let mut raw = calculate(&data)?;
        let mut stability = [None; 2];
        let mut response = if raw.components.is_empty() {
            unplotted(&data, congress)
        } else {
            stability = split_stability(&data.bills, &raw.columns);
            render(
                &data,
                &raw,
                congress,
                Orientation::identity(Mode::Raw),
                stability,
                chamber,
            )
        };
        response["chamber"] = json!(chamber);
        raw.columns = vec![];
        data.extra.clear();
        for person in data.people.values_mut() {
            person.choices = HashMap::new();
        }
        Ok(Self {
            raw,
            data,
            stability,
            response,
        })
    }

    fn oriented(&self, orientation: Orientation, congress: i32, chamber: Chamber) -> Value {
        let mut value = self.response.clone();
        if orientation.matrix != IDENTITY || orientation.mode == Mode::Aligned {
            let result = transform(&self.raw.components, orientation.matrix);
            value["axes"] = Value::Array(axis_details(
                &self.data,
                &result,
                congress,
                &orientation,
                self.stability,
                chamber,
            ));
            for field in ["members", "vice_presidents"] {
                for point in value[field].as_array_mut().unwrap() {
                    if let (Some(x), Some(y)) = (point["x"].as_f64(), point["y"].as_f64()) {
                        let [u, v] = orientation.matrix.map(|row| dot(&row, &[x, y]));
                        point["x"] = json!(u);
                        point["y"] = json!(v);
                    }
                }
            }
        }
        value["alignment"] = json!(orientation);
        value
    }
}

async fn custom_view(
    pool: &PgPool,
    cache: &custom_cache::CustomCache<CustomFit>,
    key: custom_cache::Key,
    congress: i32,
    chamber: Chamber,
    mode: Mode,
) -> Result<Value> {
    let load = |period: i32| {
        let key = key.at(period);
        cache.get(key.clone(), async move {
            if period < FIRST {
                let source = historical::load(pool, period, chamber).await?;
                return tokio::task::spawn_blocking(move || {
                    historical::build(&source, period, chamber, &key.types())
                })
                .await?;
            }
            let data = load_data(pool, period, chamber, &key.types(), &key.topic).await?;
            tokio::task::spawn_blocking(move || {
                let mut fit = CustomFit::build(data, period, chamber)?;
                if key.topic.active() {
                    fit.response["included"] = key.topic.included(&fit.data.bills, period, chamber);
                }
                Ok(fit)
            })
            .await?
        })
    };
    let target = load(congress).await?;
    if target.raw.components.is_empty() || mode == Mode::Raw {
        return Ok(target.response.clone());
    }
    if congress < FIRST {
        let orientation = historical::orientation(
            pool,
            congress,
            chamber,
            mode,
            key.types().len() == KINDS.len(),
            &target.raw,
        )
        .await?;
        return Ok(target.oriented(orientation, congress, chamber));
    }
    let mut orientation = Orientation::identity(mode);
    let step = (congress - ANCHOR).signum();
    if step != 0 {
        let mut reference = ANCHOR;
        let mut previous = load(reference).await?;
        while reference != congress {
            let next = reference + step;
            let current = if next == congress {
                Arc::clone(&target)
            } else {
                load(next).await?
            };
            orientation = orientation.next(reference, &previous.raw, &current.raw);
            previous = current;
            reference = next;
        }
    }
    Ok(target.oriented(orientation, congress, chamber))
}

async fn snapshot(
    State((pool, caches)): State<App>,
    axum::Extension(custom): axum::Extension<Arc<custom_cache::CustomCache<CustomFit>>>,
    axum::extract::Query(selection): axum::extract::Query<Selection>,
) -> Result<Json<Value>, StatusCode> {
    let congress = selection.congress.unwrap_or(ANCHOR);
    if !(1..=LAST).contains(&congress) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut key = custom_cache::Key::new(selection.chamber, congress, selection.types.as_deref())
        .ok_or(StatusCode::BAD_REQUEST)?;
    key.topic = topics::Filter::parse(selection.topic.as_deref())?;
    if congress < FIRST && key.topic.active() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let types = key.types();
    let cache = &caches[selection.chamber as usize];
    let mut value = if congress < FIRST || key.topic.active() || types != ["passage"] {
        custom_view(
            &pool,
            &custom,
            key,
            congress,
            selection.chamber,
            selection.mode,
        )
        .await
    } else {
        view(&pool, cache, congress, selection.mode, selection.chamber).await
    }
    .map_err(failure)?;
    if congress >= FIRST {
        cache[(congress - FIRST) as usize]
            .participation
            .get_or_try_init(|| Participation::modern(&pool, congress, selection.chamber))
            .await
            .map_err(failure)?
            .attach(&mut value);
    }
    value["chamber"] = json!(selection.chamber);
    Ok(Json(value))
}

#[derive(Clone, Copy, Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum ValidationTypes {
    All,
    #[default]
    Passage,
}

#[derive(serde::Deserialize)]
struct ValidationQuery {
    congress: Option<i32>,
    #[serde(default)]
    chamber: Chamber,
    #[serde(default)]
    types: ValidationTypes,
}

async fn validation_report(
    State((pool, caches)): State<App>,
    axum::extract::Query(ValidationQuery {
        congress,
        chamber,
        types,
    }): axum::extract::Query<ValidationQuery>,
) -> Result<Json<Value>, StatusCode> {
    let cache = &caches[chamber as usize];
    let mut periods = vec![];
    for congress in modern_range(congress)? {
        let index = (congress - FIRST) as usize;
        let period = &cache[index];
        let result = period.validation[types as usize]
            .get_or_try_init(|| async {
                // Only retain the report for the larger all-types sample.
                let all = match types {
                    ValidationTypes::All => Some(
                        load_data(&pool, congress, chamber, &KINDS, &Default::default()).await?,
                    ),
                    ValidationTypes::Passage => {
                        period
                            .data
                            .get_or_try_init(|| eligible(&pool, congress, chamber))
                            .await?;
                        None
                    }
                };
                let dataset = cache.clone();
                tokio::task::spawn_blocking(move || {
                    let data = all
                        .as_ref()
                        .unwrap_or_else(|| dataset[index].data.get().unwrap());
                    let mut row = validation::evaluate(data)?;
                    row["congress"] = json!(congress);
                    row["members"] = json!(data.people.len());
                    row["eligible_bills"] = json!(data.bills.len());
                    Ok::<_, anyhow::Error>(row)
                })
                .await?
            })
            .await
            .map_err(failure)?;
        periods.push(result.clone());
    }
    Ok(Json(
        json!({"chamber":chamber,"types":types,"periods":periods}),
    ))
}

// A full timeline includes every member across all Congresses. Retain fewer
// timelines than individual spectrum snapshots.
type HistoryCache = Arc<custom_cache::CustomCache<Vec<Value>, 6>>;

#[derive(serde::Deserialize)]
struct HistoryQuery {
    congress: Option<i32>,
    topic: Option<String>,
    types: Option<String>,
    #[serde(default)]
    chamber: Chamber,
    // Omit for the full export. An empty ID requests only chamber totals.
    member: Option<String>,
}

fn modern_range(congress: Option<i32>) -> Result<std::ops::RangeInclusive<i32>, StatusCode> {
    match congress {
        None => Ok(FIRST..=LAST),
        Some(congress) if (FIRST..=LAST).contains(&congress) => Ok(congress..=congress),
        Some(_) => Err(StatusCode::BAD_REQUEST),
    }
}

fn history_row(value: &Value, member: Option<&str>) -> Value {
    let Some(id) = member else {
        return value.clone();
    };
    let mut row = serde_json::Map::new();
    for (key, v) in value.as_object().unwrap() {
        if key != "members" {
            row.insert(key.clone(), v.clone());
        }
    }
    let selected = value["members"].as_array().and_then(|members| {
        if id.is_empty() {
            return None;
        }
        members.iter().find(|m| m["id"] == id).cloned()
    });
    row.insert(
        "members".into(),
        Value::Array(selected.into_iter().collect()),
    );
    Value::Object(row)
}

async fn history(
    State((pool, caches)): State<App>,
    axum::Extension(archive): axum::Extension<HistoryCache>,
    axum::extract::Query(selection): axum::extract::Query<HistoryQuery>,
) -> Result<Json<Value>, StatusCode> {
    let chamber = selection.chamber;
    // Member selection and axis orientation do not change these metrics.
    let modern_periods = modern_range(selection.congress)?;
    let mut key = custom_cache::Key::new(
        chamber,
        selection.congress.unwrap_or(0),
        selection.types.as_deref(),
    )
    .ok_or(StatusCode::BAD_REQUEST)?;
    key.topic = topics::Filter::parse(selection.topic.as_deref())?;
    let cache = &caches[chamber as usize];
    let periods = archive
        .get(key.clone(), async {
            let types = key.types();
            let modern = async {
                let mut rows = Vec::new();
                for congress in modern_periods {
                    let index = (congress - FIRST) as usize;
                    let dataset = cache.clone();
                    let custom = if !key.topic.active() && types == ["passage"] {
                        dataset[index]
                            .data
                            .get_or_try_init(|| eligible(&pool, congress, chamber))
                            .await?;
                        None
                    } else {
                        Some(load_data(&pool, congress, chamber, &types, &key.topic).await?)
                    };
                    let value = tokio::task::spawn_blocking(move || {
                        let data = custom
                            .as_ref()
                            .unwrap_or_else(|| dataset[index].data.get().unwrap());
                        let mut result = crate::history::metrics(data);
                        result["congress"] = json!(congress);
                        result
                    })
                    .await?;
                    rows.push(value);
                }
                Ok::<_, anyhow::Error>(rows)
            };
            if selection.congress.is_some() || key.topic.active() {
                return modern.await;
            }
            let (mut early, recent) =
                tokio::try_join!(historical::history(&pool, chamber, &types), modern)?;
            early.extend(recent);
            Ok(early)
        })
        .await
        .map_err(failure)?;
    Ok(Json(Value::Array(
        periods
            .iter()
            .map(|row| history_row(row, selection.member.as_deref()))
            .collect(),
    )))
}

#[derive(serde::Serialize)]
pub(crate) struct VoteDetails {
    #[serde(skip)]
    bill_id: Option<String>,
    parent: Option<String>,
    author: Option<String>,
    result: String,
    ayes: Option<i64>,
    noes: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    member_tie: Option<i64>,
    source: Option<&'static str>,
}

#[derive(sqlx::FromRow)]
pub(crate) struct Bill {
    #[sqlx(skip)]
    pub(crate) details: Option<VoteDetails>,
    pub(crate) id: String,
    pub(crate) version_id: i64,
    pub(crate) title: String,
    pub(crate) area: Option<String>,
    pub(crate) subjects: Vec<String>,
    pub(crate) measure: String,
    pub(crate) number: i32,
    pub(crate) year: i32,
}
pub(crate) struct Data {
    pub(crate) extra: BTreeMap<String, Person>,
    pub(crate) available: BTreeMap<String, usize>,
    pub(crate) original: (usize, usize),
    pub(crate) bills: Vec<Bill>,
    pub(crate) people: BTreeMap<String, Person>,
}
pub(crate) struct Person {
    pub(crate) name: String,
    pub(crate) party: String,
    pub(crate) state: String,
    pub(crate) choices: HashMap<i64, Choice>,
}

pub(crate) async fn eligible(pool: &PgPool, congress: i32, chamber: Chamber) -> Result<Data> {
    load_data(pool, congress, chamber, &["passage"], &Default::default()).await
}
const KINDS: [&str; 7] = [
    "passage",
    "amendment",
    "resolution",
    "procedure",
    "nomination",
    "veto",
    "other",
];

#[derive(sqlx::FromRow)]
struct AdditionalRoll {
    area: Option<String>,
    subjects: Vec<String>,
    bill_id: Option<String>,
    parent: Option<String>,
    header: Option<Vec<u8>>,
    result: String,
    member_ayes: Option<i64>,
    member_noes: Option<i64>,
    version_id: i64,
    question: String,
    description: Option<String>,
    measure: Option<String>,
    amendment: Option<String>,
    number: i32,
    session: i32,
}

impl AdditionalRoll {
    fn vote_details(
        &self,
        parent: Option<String>,
        vp: Option<&crate::tiebreakers::TieBreaker>,
    ) -> Result<VoteDetails> {
        let (ayes, noes) = match vp {
            Some(vp) => {
                let (yes, no) = vp.final_tally(
                    self.member_ayes.unwrap_or_default(),
                    self.member_noes.unwrap_or_default(),
                )?;
                (Some(yes), Some(no))
            }
            None => (self.member_ayes, self.member_noes),
        };
        Ok(VoteDetails {
            bill_id: self.bill_id.clone(),
            parent,
            author: None,
            result: self.result.clone(),
            ayes,
            noes,
            member_tie: vp.and(self.member_ayes),
            source: None,
        })
    }
}

async fn load_bills(
    pool: &PgPool,
    congress: i32,
    chamber: Chamber,
    types: &[&str],
    topic: &topics::Filter,
    include_metadata: bool,
) -> Result<(Vec<(Bill, &'static str)>, BTreeMap<String, usize>)> {
    let mut bills=sqlx::query_as::<_,Bill>("SELECT DISTINCT ON (k.bill_id) k.bill_id AS id,r.version_id,
        coalesce(b.title,r.description,r.measure) AS title,b.area,coalesce(b.subjects,ARRAY[]::text[]) AS subjects,r.measure,r.number,2000+2*(r.congress-107)+r.session AS year
        FROM rolls r JOIN roll_bills k USING(version_id) LEFT JOIN bill_records b ON b.id=k.bill_id
        WHERE r.congress=$1 AND chamber=$2 AND k.bill_id ~ '^[0-9]+-(hr|s)-[0-9]+$'
        AND (($2='senate' AND lower(trim(question)) LIKE 'on passage of the bill %') OR
             ($2='house' AND lower(trim(question)) IN ('on passage','on motion to suspend the rules and pass','on motion to suspend the rules and pass, as amended','suspend rules and pass, as amended','on motion to suspend the rules and pass, amended','on motion to supend the rules and pass, as amended')))
        ORDER BY k.bill_id, r.session DESC,r.number DESC").bind(congress).bind(chamber.as_str()).fetch_all(pool).await?;
    bills.retain(|b| topic.matches(b.area.as_deref(), &b.subjects));
    let mut available: BTreeMap<String, usize> =
        KINDS.into_iter().map(|key| (key.to_string(), 0)).collect();
    available.insert("passage".into(), bills.len());
    if !types.contains(&"passage") {
        bills.clear();
    }
    let rolls = sqlx::query_as::<_, AdditionalRoll>(
        "SELECT r.version_id, question, description, measure, amendment, number, session, result,
                k.bill_id, b.title AS parent, b.area, CASE WHEN $4 THEN coalesce(b.subjects, ARRAY[]::text[]) ELSE ARRAY[]::text[] END AS subjects, substring(v.payload from 1 for 4096) AS header,
                totals.member_ayes, totals.member_noes
         FROM rolls r
         LEFT JOIN roll_bills k ON k.version_id=r.version_id
         LEFT JOIN bill_records b ON b.id=k.bill_id
         LEFT JOIN source_versions v ON v.id=r.version_id AND r.amendment IS NOT NULL AND $3
         LEFT JOIN LATERAL (
             SELECT member_ayes, member_noes FROM roll_tallies WHERE version_id=r.version_id
         ) totals ON true
         WHERE congress=$1 AND chamber=$2 ORDER BY session,number",
    )
    .bind(congress)
    .bind(chamber.as_str())
    .bind(chamber == Chamber::House && types.contains(&"amendment"))
    .bind(include_metadata)
    .fetch_all(pool)
    .await?;
    let passages: HashMap<_, _> = bills
        .iter()
        .enumerate()
        .map(|(i, b)| (b.version_id, i))
        .collect();
    let mut additional = Vec::new();
    for row in rolls {
        let vp = match chamber {
            Chamber::Senate => crate::tiebreakers::lookup(congress, row.session, row.number),
            Chamber::House => None,
        };
        if let Some(&i) = passages.get(&row.version_id) {
            let bill = &mut bills[i];
            let mut details = row.vote_details(None, vp)?;
            details.author = attribution::sponsor(&bill.id);
            if chamber == Chamber::House
                && bill.id == "119-s-1383"
                && bill.year == 2026
                && bill.number == 69
            {
                bill.title = "SAVE America Act (House amendment to S. 1383)".into();
                details.author = details
                    .author
                    .map(|s| s.replace("Bill sponsor", "Original bill sponsor"));
            }
            bill.details = Some(details);
        }
        let kind = kinds::classify(
            &row.question,
            row.measure.as_deref(),
            row.amendment.as_deref(),
        );
        // Final passage retains the original single decision per linked bill.
        if kind == "passage" || !topic.matches(row.area.as_deref(), &row.subjects) {
            continue;
        }
        *available.entry(kind.into()).or_default() += 1;
        if !types.contains(&kind) {
            continue;
        }
        let year = 2000 + 2 * (congress - FIRST) + row.session;
        let house_amendment = chamber == Chamber::House
            && kind == "amendment"
            && row.question.starts_with("On Agreeing to the Amendment");
        let (title, details) = if house_amendment {
            amendments::details(&row, year)
        } else {
            let parent = row
                .description
                .as_ref()
                .filter(|d| !d.trim().is_empty() && *d != &row.question)
                .or(row.parent.as_ref())
                .cloned();
            let mut details = row.vote_details(parent, vp)?;
            details.author = attribution::floor(chamber, year, row.number).or_else(|| {
                if kind == "resolution" {
                    row.bill_id.as_deref().and_then(attribution::resolution)
                } else {
                    None
                }
            });
            let mut title = row.question;
            if chamber == Chamber::House && (year, row.number) == (2026, 68) {
                title = "Send the SAVE America Act to the Committee on House Administration".into();
                details.parent = Some("Motion to commit the House-amended bill".into());
                details.source = Some(
                    "https://www.govinfo.gov/content/pkg/CREC-2026-02-11/pdf/CREC-2026-02-11-house.pdf#page=29",
                );
            }
            (title, details)
        };
        let measure = if house_amendment {
            row.measure
        } else {
            row.amendment.or(row.measure)
        };
        additional.push((
            Bill {
                details: Some(details),
                id: format!(
                    "roll-{}-{congress}-{}-{}",
                    chamber.as_str(),
                    row.session,
                    row.number
                ),
                version_id: row.version_id,
                title,
                area: if include_metadata { row.area } else { None },
                subjects: row.subjects,
                measure: measure.unwrap_or_else(|| format!("Roll {}", row.number)),
                number: row.number,
                year,
            },
            kind,
        ));
    }
    Ok((
        bills
            .into_iter()
            .map(|bill| (bill, "passage"))
            .chain(additional)
            .collect(),
        available,
    ))
}

type CastRow = (i64, String, String, String, String, String);

async fn load_casts(pool: &PgPool, ids: Vec<i64>, chamber: Chamber) -> Result<Vec<CastRow>> {
    Ok(sqlx::query_as(
        "SELECT c.version_id,m.bioguide,m.name,c.state,c.party,c.choice
        FROM cast_records c JOIN members m ON (CASE WHEN $2='house' THEN m.bioguide ELSE m.lis END)=c.source_id JOIN roll_records r ON r.version_id=c.version_id
        WHERE c.version_id=ANY($1) ORDER BY r.session,r.number")
        .bind(ids).bind(chamber.as_str()).fetch_all(pool).await?)
}

async fn load_data(
    pool: &PgPool,
    congress: i32,
    chamber: Chamber,
    types: &[&str],
    topic: &topics::Filter,
) -> Result<Data> {
    let (bills, available) =
        load_bills(pool, congress, chamber, types, topic, topic.active()).await?;
    let bills: Vec<_> = bills.into_iter().map(|(bill, _)| bill).collect();
    let rows = load_casts(pool, bills.iter().map(|b| b.version_id).collect(), chamber).await?;
    let mut people = BTreeMap::new();
    for (v, id, name, state, party, choice) in rows {
        let member = people.entry(id).or_insert_with(|| Person {
            name,
            party: party.clone(),
            state,
            choices: HashMap::new(),
        });
        member.party.clone_from(&party);
        let yes = match choice.as_str() {
            "Yea" | "Aye" => true,
            "Nay" | "No" => false,
            _ => continue,
        };
        let baseline = match party.as_str() {
            "D" => Some(false),
            "R" => Some(true),
            _ => None,
        };
        member.choices.insert(v, (baseline, yes));
    }
    let mut data = filtered(bills, people, available);
    let Data { people, extra, .. } = &mut data;
    // Include roster members with no usable votes, including those who
    // served briefly and never appear in the selected roll calls.
    let roster = load_roster(pool, congress, chamber).await?;
    // Historical cast files can contain non-voting placeholders for vacant seats.
    // Require a term or an actual recorded vote before adding a member to the roster.
    extra.retain(|_, person| !person.choices.is_empty());
    for (id, name, state, party) in roster {
        if people.contains_key(&id) {
            continue;
        }
        extra.entry(id).or_insert_with(|| Person {
            name,
            state,
            party,
            choices: HashMap::new(),
        });
    }
    Ok(data)
}

type RosterRow = (String, String, String, String);

async fn load_roster(pool: &PgPool, congress: i32, chamber: Chamber) -> Result<Vec<RosterRow>> {
    let start = 2001 + 2 * (congress - FIRST);
    let roster: Vec<RosterRow> = sqlx::query_as(
        "SELECT DISTINCT ON (t.bioguide) t.bioguide,m.name,t.state,t.party
         FROM member_terms t JOIN members m USING(version_id,bioguide)
         WHERE t.chamber=$1 AND t.start_date<make_date($2+2,1,3) AND t.end_date>make_date($2,1,3)
         ORDER BY t.bioguide,t.start_date DESC",
    )
    .bind(chamber.as_str())
    .bind(start)
    .fetch_all(pool)
    .await?;
    Ok(roster
        .into_iter()
        .map(|(id, name, state, party)| {
            let party = match party.as_str() {
                "Democrat" | "Democratic" => "D".into(),
                "Republican" => "R".into(),
                "Independent" => "I".into(),
                _ => party,
            };
            (id, name, state, party)
        })
        .collect())
}

fn filtered(
    mut bills: Vec<Bill>,
    mut people: BTreeMap<String, Person>,
    available: BTreeMap<String, usize>,
) -> Data {
    let original = (bills.len(), people.len());
    // Decide which rolls are informative using everyone who cast a binary vote.
    bills.retain(|b| {
        let (mut yes, mut no) = (0usize, 0usize);
        for p in people.values() {
            if let Some((_, choice)) = p.choices.get(&b.version_id) {
                if *choice { yes += 1 } else { no += 1 }
            }
        }
        yes + no > 0 && yes.min(no) * 20 >= yes + no
    });
    // The roster stays searchable even when no position can be estimated.
    let extra = people
        .extract_if(.., |_, p| {
            !bills.iter().any(|b| p.choices.contains_key(&b.version_id))
        })
        .collect();
    Data {
        extra,
        available,
        bills,
        people,
        original,
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn subtract(v: &mut [f64], u: &[f64], scale: f64) {
    for (x, y) in v.iter_mut().zip(u) {
        *x -= scale * y;
    }
}
#[derive(Debug)]
struct InsufficientVariation;

impl std::fmt::Display for InsufficientVariation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("insufficient independent variation")
    }
}

fn norm(v: &mut [f64]) -> Result<f64> {
    let n = dot(v, v).sqrt();
    ensure!(n > 1e-10, InsufficientVariation);
    for x in v {
        *x /= n;
    }
    Ok(n)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Component {
    weights: Vec<f64>,
    scores: Vec<f64>,
    variance: f64,
}

// Orthogonal power iteration on X'X, then project X onto each unit vector.
fn fit(columns: &[&[f64]]) -> Result<Vec<Component>> {
    fit_n(columns, 2)
}

fn fit_n(columns: &[&[f64]], count: usize) -> Result<Vec<Component>> {
    if columns.len() > 350 {
        return wide::fit(columns, count);
    }
    let n = columns.len();
    ensure!(n >= count, "not enough columns");
    let mut gram = vec![vec![0.; n]; n];
    let mut trace = 0.;
    for i in 0..n {
        for j in 0..=i {
            let d = dot(columns[i], columns[j]);
            gram[i][j] = d;
            gram[j][i] = d;
        }
        trace += gram[i][i];
    }
    let mut components: Vec<Component> = Vec::new();
    for k in 0..count {
        let mut v: Vec<_> = (0..n)
            .map(|i| ((1 + i * 17 + k * 31) as f64).sin())
            .collect();
        norm(&mut v)?;
        let mut converged = false;
        for _ in 0..1500 {
            let mut next: Vec<_> = gram.iter().map(|row| dot(row, &v)).collect();
            for c in &components {
                let projection = dot(&next, &c.weights);
                subtract(&mut next, &c.weights, projection);
            }
            norm(&mut next)?;
            let alignment = dot(&next, &v).abs();
            v = next;
            if alignment > 1. - 1e-12 {
                converged = true;
                break;
            }
        }
        ensure!(converged, "PCA failed to converge");
        if *v.iter().max_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap() < 0. {
            for w in &mut v {
                *w = -*w;
            }
        }
        let mut scores = vec![0.; columns[0].len()];
        for (col, w) in columns.iter().zip(&v) {
            subtract(&mut scores, col, -w);
        }
        let variance = dot(&scores, &scores) / trace;
        components.push(Component {
            weights: v,
            scores,
            variance,
        });
    }
    Ok(components)
}

// Point-biserial correlation between a subject tag and the bill weights.
fn subject_correlations(bills: &[Bill], weights: &[f64]) -> Vec<Value> {
    let mut totals: BTreeMap<&str, (usize, f64)> = BTreeMap::new();
    let n = weights.len() as f64;
    let mean = weights.iter().sum::<f64>() / n;
    let ss = weights.iter().map(|w| (w - mean).powi(2)).sum::<f64>();
    if ss <= 1e-12 {
        return vec![];
    }
    for (b, w) in bills.iter().zip(weights) {
        for tag in b.subjects.iter().collect::<std::collections::BTreeSet<_>>() {
            let row = totals.entry(tag).or_default();
            row.0 += 1;
            row.1 += w - mean;
        }
    }
    let mut ranked: Vec<_> = totals
        .into_iter()
        .filter(|(_, (k, _))| *k >= 5 && *k + 5 <= weights.len())
        .map(|(tag, (k, sum))| {
            let count = k as f64;
            (tag, k, sum / (ss * count * (1. - count / n)).sqrt())
        })
        .collect();
    ranked.sort_by(|a, b| b.2.abs().total_cmp(&a.2.abs()));
    ranked
        .into_iter()
        .take(5)
        .map(|(tag, k, r)| json!({"name":tag,"count":k,"r":r}))
        .collect()
}

// D/R labels are annotations only. They never enter the PCA matrix.
type Choice = (Option<bool>, bool);
fn column(choices: &[Option<Choice>]) -> Vec<f64> {
    let (yes, n) = choices
        .iter()
        .flatten()
        .fold((0usize, 0usize), |(sum, n), &(_, v)| {
            (sum + usize::from(v), n + 1)
        });
    let rate = yes as f64 / n.max(1) as f64;
    choices
        .iter()
        .map(|c| c.map_or(0., |(_, v)| f64::from(v) - rate))
        .collect()
}
pub(crate) fn vote_columns(data: &Data) -> Vec<Vec<f64>> {
    data.bills
        .iter()
        .map(|bill| {
            let choices: Vec<_> = data
                .people
                .values()
                .map(|p| p.choices.get(&bill.version_id).copied())
                .collect();
            column(&choices)
        })
        .collect()
}

fn calculate(data: &Data) -> Result<Projection> {
    let Data { bills, people, .. } = data;
    if bills.len() < 6 || people.len() < 6 {
        return Ok(Projection::default());
    }
    let columns = vote_columns(data);
    let refs: Vec<_> = columns.iter().map(Vec::as_slice).collect();
    let result = match fit(&refs) {
        // Six opening votes can all split the chamber in exactly the same way.
        Err(error) if error.is::<InsufficientVariation>() => return Ok(Projection::default()),
        result => result?,
    };
    let indices = people
        .keys()
        .enumerate()
        .map(|(i, id)| (id.clone(), i))
        .collect();
    Ok(Projection {
        indices,
        components: result,
        columns,
    })
}

fn split_stability(bills: &[Bill], columns: &[Vec<f64>]) -> [Option<f64>; 2] {
    let refs: Vec<_> = columns.iter().map(Vec::as_slice).collect();
    let mut stability = [vec![], vec![]];
    for round in 0..7 {
        let mut order: Vec<_> = (0..bills.len()).collect();
        order.sort_by_cached_key(|&i| Sha256::digest(format!("{round}:{}", bills[i].id)));
        let halves: Vec<Vec<_>> = (0..2)
            .map(|half| {
                order
                    .iter()
                    .skip(half)
                    .step_by(2)
                    .map(|&i| refs[i])
                    .collect()
            })
            .collect();
        if let (Ok(a), Ok(b)) = (fit(&halves[0]), fit(&halves[1])) {
            for i in 0..2 {
                let (x, y) = (&a[i].scores, &b[i].scores);
                stability[i].push((dot(x, y).abs() / (dot(x, x) * dot(y, y)).sqrt()).min(1.));
            }
        }
    }
    stability.map(|mut values| {
        values.sort_by(f64::total_cmp);
        values.get(values.len() / 2).copied()
    })
}

fn transform(raw: &[Component], matrix: Matrix) -> [Component; 2] {
    // X times the transformed loading equals the displayed member score.
    let first = &raw[0];
    let trace = dot(&first.scores, &first.scores) / first.variance;
    matrix.map(|[a, b]| {
        let combine = |x: &[f64], y: &[f64]| {
            x.iter()
                .zip(y)
                .map(|(u, v)| a * u + b * v)
                .collect::<Vec<_>>()
        };
        let scores = combine(&raw[0].scores, &raw[1].scores);
        let weights = combine(&raw[0].weights, &raw[1].weights);
        let variance = dot(&scores, &scores) / trace;
        Component {
            scores,
            weights,
            variance,
        }
    })
}

impl Bill {
    fn session(&self, congress: i32) -> i32 {
        self.year - 2000 - 2 * (congress - FIRST)
    }
    fn roll_url(&self, congress: i32, chamber: Chamber) -> String {
        if congress < FIRST {
            return historical::roll_url(congress, chamber, self.number);
        }
        match chamber {
            Chamber::House => format!(
                "https://clerk.house.gov/evs/{}/roll{:03}.xml",
                self.year, self.number
            ),
            Chamber::Senate => format!(
                "https://www.senate.gov/legislative/LIS/roll_call_votes/vote{congress}{}/vote_{congress}_{}_{:05}.xml",
                self.session(congress),
                self.session(congress),
                self.number
            ),
        }
    }
    fn tie_breaker(
        &self,
        congress: i32,
        chamber: Chamber,
    ) -> Option<&'static crate::tiebreakers::TieBreaker> {
        match chamber {
            Chamber::Senate if congress < FIRST => {
                crate::tiebreakers::historical(congress, self.number)
            }
            Chamber::Senate => {
                crate::tiebreakers::lookup(congress, self.session(congress), self.number)
            }
            Chamber::House => None,
        }
    }
}

fn axis_details(
    data: &Data,
    result: &[Component; 2],
    congress: i32,
    orientation: &Orientation,
    stability: [Option<f64>; 2],
    chamber: Chamber,
) -> Vec<Value> {
    let Data { bills, people, .. } = data;
    let tagged_sample = bills.iter().all(|b| !b.id.starts_with("roll-"));
    let axes:Vec<_>=result.iter().enumerate().map(|(i,c)|{
        let median=if orientation.mode==Mode::Aligned {None} else {stability[i]};
        let pole=|sign:f64|{
            let mut idx:Vec<_>=(0..bills.len()).filter(|&j|sign*c.weights[j]>0.).collect();
            idx.sort_by(|&a,&b|c.weights[b].abs().total_cmp(&c.weights[a].abs()));
            idx.into_iter().take(4).map(|j|{
                let b=&bills[j];
                json!({"id":(!b.id.starts_with("roll-")).then_some(&b.id),"measure":b.measure,"title":b.title,"area":b.area,"weight":c.weights[j],
                "details":b.details,"year":b.year,"number":b.number,
                "vp":b.tie_breaker(congress,chamber).map(|vp|vp.label()),"url":b.roll_url(congress,chamber)})
            }).collect::<Vec<_>>()
        };
        let total=dot(&c.scores,&c.scores);
        let mut shares=BTreeMap::new();
        for (person,score) in people.values().zip(&c.scores) {
            *shares.entry(person.party.as_str()).or_insert(0.)+=score*score/total;
        }
        json!({"party_shares":shares,"democratic_share":shares.get("D").copied().unwrap_or_default(),"subjects":if tagged_sample {subject_correlations(bills,&c.weights)}else{vec![]},"variance":c.variance,"stability":median,"positive":pole(1.),"negative":pole(-1.)})
    }).collect();
    axes
}

fn render(
    data: &Data,
    raw: &Projection,
    congress: i32,
    orientation: Orientation,
    stability: [Option<f64>; 2],
    chamber: Chamber,
) -> Value {
    let Data {
        bills,
        people,
        original,
        ..
    } = data;
    let result = transform(&raw.components, orientation.matrix);
    let axes = axis_details(data, &result, congress, &orientation, stability, chamber);
    let rates: Vec<_> = bills
        .iter()
        .map(|bill| {
            let mut yes = 0;
            let mut n = 0;
            for p in people.values() {
                if let Some((_, v)) = p.choices.get(&bill.version_id) {
                    yes += usize::from(*v);
                    n += 1;
                }
            }
            yes as f64 / n.max(1) as f64
        })
        .collect();
    // Project only the VP's observed votes onto the fixed senator axes.
    let mut vp_votes = BTreeMap::new();
    for (j, bill) in bills.iter().enumerate() {
        if let Some(vp) = bill.tie_breaker(congress, chamber)
            && !vp.choice.is_empty()
        {
            let (position, rolls) = vp_votes
                .entry(&vp.name)
                .or_insert_with(|| ([0.; 2], Vec::new()));
            let residual = f64::from(vp.choice == "Yea") - rates[j];
            for k in 0..2 {
                position[k] += residual * result[k].weights[j];
            }
            rolls.push(json!({
                "number":bill.number,"year":bill.year,"choice":vp.choice,
                "url":bill.roll_url(congress,chamber),"measure":bill.measure,
                "details":bill.details
            }));
        }
    }
    let vice_presidents:Vec<_>=vp_votes.into_iter().map(|(name,([x,y],rolls))|{
        json!({"id":format!("vp-{name}"),"name":name,"x":x,"y":y,"votes":rolls.len(),"rolls":rolls})
    }).collect();
    let members:Vec<_>=people.iter().chain(&data.extra).zip(crate::history::comparisons(data)).enumerate().map(|(i,((id,p),c))|{
        let votes=bills.iter().filter(|b|p.choices.contains_key(&b.version_id)).count();
        let x=result[0].scores.get(i);
        let y=result[1].scores.get(i);
        json!({"id":id,"shared":c.shared,"opposed":c.opposed,"party_shared":c.party_shared,"party_opposed":c.party_opposed,"name":p.name,"party":p.party,"state":p.state,"votes":votes,"projected":false,"x":x,"y":y})
    }).collect();
    json!({"vice_presidents":vice_presidents,"available":data.available,"fitted":people.len(),"alignment":orientation,"congress":congress,"axes":axes,"members":members,"rolls":bills.len(),"excluded":original.0-bills.len(),"members_excluded":original.1-people.len()})
}

#[cfg(test)]
pub(crate) async fn check_senate_tallies(pool: &PgPool) -> Result<()> {
    let (bills, _) = load_bills(
        pool,
        119,
        Chamber::Senate,
        &KINDS,
        &Default::default(),
        true,
    )
    .await?;
    for (number, expected) in [(372, (51, 50)), (391, (51, 50)), (393, (50, 50))] {
        let bill = bills.iter().find(|(b, _)| b.number == number).unwrap();
        let details = bill.0.details.as_ref().unwrap();
        assert_eq!((details.ayes.unwrap(), details.noes.unwrap()), expected);
        assert_eq!(details.member_tie, (number != 393).then_some(50));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caches_cover_both_chambers_through_the_120th_congress() {
        let caches: [Cache; 2] = Default::default();
        for chamber in caches {
            assert_eq!(modern_range(None).unwrap().count(), chamber.len());
            for congress in modern_range(Some(120)).unwrap() {
                assert!(chamber[(congress - FIRST) as usize].data.get().is_none());
            }
        }
        assert!(modern_range(Some(LAST + 1)).is_err());
    }

    #[test]
    fn opening_votes_preserve_counts_until_two_axes_are_available() {
        let bills = (1..=6)
            .map(|number| Bill {
                id: format!("120-hr-{number}"),
                version_id: number.into(),
                year: 2027,
                number,
                title: String::new(),
                area: None,
                subjects: vec![],
                measure: String::new(),
                details: None,
            })
            .collect();
        let people = (0..6)
            .map(|id| {
                let person = Person {
                    name: id.to_string(),
                    state: String::new(),
                    party: String::new(),
                    choices: (1..=6).map(|roll| (roll, (None, id < 3))).collect(),
                };
                (id.to_string(), person)
            })
            .collect();
        let mut data = filtered(bills, people, BTreeMap::from([("passage".into(), 6)]));
        for rolls in (0..=6).rev() {
            data.bills.truncate(rolls);
            assert!(calculate(&data).unwrap().components.is_empty());
            let response = unplotted(&data, 120);
            assert_eq!(response["rolls"], rolls);
            assert_eq!(response["available"]["passage"], 6);
            assert_eq!(response["congress"], 120);
        }
    }

    #[test]
    fn validation_defaults_to_passage_and_keeps_all_separate() {
        let default: ValidationQuery = serde_json::from_str("{}").unwrap();
        let passage: ValidationQuery = serde_json::from_value(json!({"types":"passage"})).unwrap();
        let all: ValidationQuery = serde_json::from_value(json!({"types":"all"})).unwrap();
        assert!(matches!(default.types, ValidationTypes::Passage));
        assert!(matches!(all.types, ValidationTypes::All));
        assert!(matches!(passage.types, ValidationTypes::Passage));
        assert!(serde_json::from_value::<ValidationQuery>(json!({"types":"invalid"})).is_err());
    }
    #[test]
    fn chamber_model_ignores_labels_and_independents_have_a_baseline() {
        let choices = [
            Some((Some(false), true)),
            Some((Some(true), true)),
            Some((None, false)),
            None,
        ];
        let unlabeled = choices.map(|c| c.map(|(_, v)| (None, v)));
        let plain = column(&choices);
        assert_eq!(plain, column(&unlabeled));
        assert!((plain[2] + 2. / 3.).abs() < 1e-10);
    }

    #[test]
    fn rotated_weights_reproduce_scores_and_preserve_variance() {
        let columns: [&[f64]; 2] = [&[2., -2., 0., 0.], &[0., 0., 1., -1.]];
        let raw = fit(&columns).unwrap();
        let rotated = transform(&raw, [[0.6, -0.8], [0.8, 0.6]]);
        for axis in &rotated {
            for (i, score) in axis.scores.iter().enumerate() {
                let projected = columns[0][i] * axis.weights[0] + columns[1][i] * axis.weights[1];
                assert!((score - projected).abs() < 1e-10);
            }
        }
        assert!((rotated[0].variance + rotated[1].variance - 1.).abs() < 1e-10);
        assert!((rotated[0].variance - 0.416).abs() < 1e-5);
    }

    #[test]
    fn recovers_orthogonal_components_and_variance() {
        let axes = fit(&[&[2., -2., 0., 0.], &[0., 0., 1., -1.]]).unwrap();
        assert!((axes[0].variance - 0.8).abs() < 1e-8);
        assert!((axes[1].variance - 0.2).abs() < 1e-8);
        assert!(dot(&axes[0].scores, &axes[1].scores).abs() < 1e-5);
        assert!(fit(&[&[1., 1.], &[1., 1.]]).is_err());
    }
}

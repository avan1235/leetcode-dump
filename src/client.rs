use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use reqwest::cookie::Jar;
use reqwest::header::{HeaderMap, HeaderValue, ORIGIN, REFERER, USER_AGENT};
use reqwest::{Client, Url};
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use tokio::sync::Mutex;

use crate::constants::LEETCODE_BASE;

pub struct SlidingRateLimiter {
    limit: usize,
    interval: Duration,
    timestamps: Mutex<VecDeque<Instant>>,
}

impl SlidingRateLimiter {
    pub fn from_rate_str(rate: &str) -> Result<Self> {
        let (req_str, sec_str) = rate
            .split_once('/')
            .ok_or_else(|| anyhow!("Invalid rate limit '{rate}', expected <req>/<sec>"))?;
        let limit: usize = req_str
            .trim()
            .parse()
            .with_context(|| format!("Invalid request count in rate limit '{rate}'"))?;
        let secs: f64 = sec_str
            .trim()
            .parse()
            .with_context(|| format!("Invalid seconds window in rate limit '{rate}'"))?;
        if secs < 0.0 {
            bail!("Rate limit window cannot be negative");
        }
        Ok(Self {
            limit,
            interval: Duration::from_secs_f64(secs),
            timestamps: Mutex::new(VecDeque::new()),
        })
    }

    pub async fn acquire(&self) {
        if self.limit == 0 || self.interval.is_zero() {
            return;
        }
        loop {
            let wait_for = {
                let mut guard = self.timestamps.lock().await;
                let now = Instant::now();
                while let Some(&oldest) = guard.front() {
                    if now.duration_since(oldest) >= self.interval {
                        guard.pop_front();
                    } else {
                        break;
                    }
                }
                if guard.len() < self.limit {
                    guard.push_back(now);
                    None
                } else {
                    let oldest = *guard.front().expect("non-empty timestamps queue");
                    Some(self.interval.saturating_sub(now.duration_since(oldest)))
                }
            };

            match wait_for {
                None => return,
                Some(delay) => tokio::time::sleep(delay + Duration::from_millis(5)).await,
            }
        }
    }
}

fn de_u64_lenient<'de, D>(deserializer: D) -> std::result::Result<u64, D::Error>
where
    D: Deserializer<'de>,
{
    struct LenientU64;

    impl<'de> Visitor<'de> for LenientU64 {
        type Value = u64;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an integer or numeric string (such as '12 ms')")
        }

        fn visit_u64<E: de::Error>(self, v: u64) -> std::result::Result<u64, E> {
            Ok(v)
        }

        fn visit_i64<E: de::Error>(self, v: i64) -> std::result::Result<u64, E> {
            Ok(v.max(0) as u64)
        }

        fn visit_f64<E: de::Error>(self, v: f64) -> std::result::Result<u64, E> {
            Ok(if v.is_finite() && v > 0.0 { v as u64 } else { 0 })
        }

        fn visit_str<E: de::Error>(self, v: &str) -> std::result::Result<u64, E> {
            let trimmed = v.trim();
            let digits: String = trimmed
                .chars()
                .skip_while(|c| c.is_whitespace())
                .take_while(|c| c.is_ascii_digit())
                .collect();
            Ok(digits.parse::<u64>().unwrap_or(0))
        }

        fn visit_none<E: de::Error>(self) -> std::result::Result<u64, E> {
            Ok(0)
        }

        fn visit_unit<E: de::Error>(self) -> std::result::Result<u64, E> {
            Ok(0)
        }
    }

    deserializer.deserialize_any(LenientU64)
}

fn de_f64_lenient<'de, D>(deserializer: D) -> std::result::Result<f64, D::Error>
where
    D: Deserializer<'de>,
{
    struct LenientF64;

    impl<'de> Visitor<'de> for LenientF64 {
        type Value = f64;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a float, integer, or numeric string")
        }

        fn visit_f64<E: de::Error>(self, v: f64) -> std::result::Result<f64, E> {
            Ok(v)
        }

        fn visit_u64<E: de::Error>(self, v: u64) -> std::result::Result<f64, E> {
            Ok(v as f64)
        }

        fn visit_i64<E: de::Error>(self, v: i64) -> std::result::Result<f64, E> {
            Ok(v as f64)
        }

        fn visit_str<E: de::Error>(self, v: &str) -> std::result::Result<f64, E> {
            let cleaned: String = v
                .trim()
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
                .collect();
            Ok(cleaned.parse::<f64>().unwrap_or(0.0))
        }

        fn visit_none<E: de::Error>(self) -> std::result::Result<f64, E> {
            Ok(0.0)
        }

        fn visit_unit<E: de::Error>(self) -> std::result::Result<f64, E> {
            Ok(0.0)
        }
    }

    deserializer.deserialize_any(LenientF64)
}

#[derive(Debug, Clone, Deserialize)]
pub struct Whoami {
    #[serde(rename = "isSignedIn", default)]
    pub is_signed_in: bool,
    #[serde(rename = "isPremium", default)]
    pub is_premium: Option<bool>,
    #[serde(default)]
    pub username: String,
}

impl Whoami {
    pub fn is_premium(&self) -> bool {
        self.is_premium.unwrap_or(false)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedSubmission {
    #[serde(deserialize_with = "de_u64_lenient")]
    pub id: u64,
    pub lang: String,
    #[serde(deserialize_with = "de_u64_lenient")]
    pub runtime: u64,
    #[serde(deserialize_with = "de_u64_lenient")]
    pub timestamp: u64,
    #[serde(rename = "titleSlug")]
    pub title_slug: String,
    #[serde(default, skip_serializing)]
    pub cached: bool,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

impl CachedSubmission {
    pub fn is_accepted(&self) -> bool {
        if let Some(status) = self.extra.get("status") {
            match status {
                Value::Number(n) => return n.as_u64() == Some(10),
                Value::String(s) => return s.trim() == "10",
                _ => {}
            }
        }
        if let Some(display) = self.extra.get("statusDisplay").and_then(Value::as_str) {
            return display.eq_ignore_ascii_case("Accepted");
        }
        true
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct TopicTag {
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Problem {
    #[serde(rename = "questionFrontendId")]
    pub question_frontend_id: String,
    pub title: String,
    #[serde(rename = "titleSlug", default)]
    pub title_slug: String,
    #[serde(rename = "isPaidOnly", default)]
    pub is_paid_only: bool,
    #[serde(default)]
    pub difficulty: String,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(rename = "topicTags", default)]
    pub topic_tags: Vec<TopicTag>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SubmissionDetail {
    #[serde(deserialize_with = "de_u64_lenient")]
    pub runtime: u64,
    #[serde(
        rename = "runtimePercentile",
        alias = "runtime_percentile",
        default,
        deserialize_with = "de_f64_lenient"
    )]
    pub runtime_percentile: f64,
    #[serde(deserialize_with = "de_u64_lenient")]
    pub memory: u64,
    #[serde(
        rename = "memoryPercentile",
        alias = "memory_percentile",
        default,
        deserialize_with = "de_f64_lenient"
    )]
    pub memory_percentile: f64,
    #[serde(default)]
    pub code: String,
}

#[derive(Debug, Deserialize)]
struct GraphQlEnvelope<T> {
    data: Option<T>,
    errors: Option<Vec<GraphQlError>>,
}

#[derive(Debug, Deserialize)]
struct GraphQlError {
    message: String,
}

#[derive(Debug, Deserialize)]
struct GlobalDataPayload {
    #[serde(rename = "userStatus")]
    user_status: Option<Whoami>,
}

#[derive(Debug, Deserialize)]
struct SubmissionListPayload {
    #[serde(rename = "submissionList")]
    submission_list: Option<SubmissionListInner>,
}

#[derive(Debug, Deserialize)]
struct SubmissionListInner {
    #[serde(rename = "hasNext", default)]
    has_next: Option<bool>,
    #[serde(default)]
    submissions: Option<Vec<CachedSubmission>>,
}

#[derive(Debug, Deserialize)]
struct QuestionPayload {
    question: Option<Problem>,
}

#[derive(Debug, Deserialize)]
struct SubmissionDetailsPayload {
    #[serde(rename = "submissionDetails")]
    submission_details: Option<SubmissionDetail>,
}

pub struct LeetCodeClient {
    http: Client,
    graphql_url: String,
    base_url: String,
    csrf_token: RwLock<String>,
    limiter: SlidingRateLimiter,
}

impl LeetCodeClient {
    pub async fn init(session: &str, limit_rate: &str, base_url: Option<&str>) -> Result<Self> {
        let base = base_url.unwrap_or(LEETCODE_BASE).trim_end_matches('/');
        let parsed_base = Url::parse(base).context("Invalid LeetCode base URL")?;
        let host = parsed_base.host_str().unwrap_or("leetcode.com");

        let jar = Arc::new(Jar::default());
        if !session.is_empty() && session != "process.env.LEETCODE_SESSION" {
            jar.add_cookie_str(
                &format!("LEETCODE_SESSION={session}; Domain={host}; Path=/"),
                &parsed_base,
            );
        }

        let mut default_headers = HeaderMap::new();
        default_headers.insert(
            USER_AGENT,
            HeaderValue::from_static("Mozilla/5.0 (compatible; leetcode-dump/0.5)"),
        );
        if let Ok(referer) = HeaderValue::from_str(base) {
            default_headers.insert(REFERER, referer.clone());
            default_headers.insert(ORIGIN, referer);
        }

        let http = Client::builder()
            .cookie_provider(Arc::clone(&jar))
            .default_headers(default_headers)
            .timeout(Duration::from_secs(30))
            .build()
            .context("Failed to construct HTTP client")?;

        let graphql_url = format!("{base}/graphql");
        let limiter = SlidingRateLimiter::from_rate_str(limit_rate)?;

        let client = Self {
            http,
            graphql_url,
            base_url: base.to_string(),
            csrf_token: RwLock::new(String::new()),
            limiter,
        };

        client.bootstrap_csrf().await;
        Ok(client)
    }

    async fn bootstrap_csrf(&self) {
        if let Ok(resp) = self.http.get(&self.graphql_url).send().await {
            self.capture_csrf(&resp);
        } else if let Ok(resp) = self.http.get(&self.base_url).send().await {
            self.capture_csrf(&resp);
        }
    }

    fn capture_csrf(&self, resp: &reqwest::Response) {
        for cookie in resp.cookies() {
            if cookie.name() == "csrftoken" && !cookie.value().is_empty() {
                if let Ok(mut guard) = self.csrf_token.write() {
                    *guard = cookie.value().to_string();
                }
            }
        }
    }

    async fn graphql<T: for<'de> Deserialize<'de>>(
        &self,
        query: &str,
        variables: Value,
    ) -> Result<T> {
        self.limiter.acquire().await;

        let csrf = self
            .csrf_token
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();

        let mut req = self.http.post(&self.graphql_url).json(&json!({
            "query": query,
            "variables": variables,
        }));
        if !csrf.is_empty() {
            req = req.header("x-csrftoken", csrf);
        }

        let resp = req.send().await.context("LeetCode GraphQL request failed")?;
        self.capture_csrf(&resp);

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            bail!("LeetCode GraphQL returned HTTP {status}: {body}");
        }

        let envelope: GraphQlEnvelope<T> = resp
            .json()
            .await
            .context("Failed to decode LeetCode GraphQL response")?;

        if let Some(errors) = envelope.errors {
            if !errors.is_empty() {
                let msg = errors
                    .into_iter()
                    .map(|e| e.message)
                    .collect::<Vec<_>>()
                    .join("; ");
                bail!("LeetCode GraphQL error: {msg}");
            }
        }

        envelope
            .data
            .ok_or_else(|| anyhow!("LeetCode GraphQL response contained no data"))
    }

    pub async fn whoami(&self) -> Result<Whoami> {
        const QUERY: &str = r#"
            query globalData {
                userStatus {
                    isSignedIn
                    isPremium
                    username
                }
            }
        "#;

        let payload: GlobalDataPayload = self.graphql(QUERY, json!({})).await?;
        Ok(payload.user_status.unwrap_or(Whoami {
            is_signed_in: false,
            is_premium: Some(false),
            username: String::new(),
        }))
    }

    pub async fn submissions(
        &self,
        limit: usize,
        offset: usize,
        only_accepted: bool,
    ) -> Result<(Vec<CachedSubmission>, bool)> {
        const QUERY: &str = r#"
            query ($offset: Int!, $limit: Int!) {
                submissionList(offset: $offset, limit: $limit) {
                    hasNext
                    submissions {
                        id
                        title
                        titleSlug
                        status
                        statusDisplay
                        lang
                        langName
                        runtime
                        timestamp
                        url
                        isPending
                        memory
                        hasNotes
                    }
                }
            }
        "#;

        let payload: SubmissionListPayload = self
            .graphql(
                QUERY,
                json!({
                    "offset": offset,
                    "limit": limit,
                }),
            )
            .await?;

        let inner = payload.submission_list.unwrap_or(SubmissionListInner {
            has_next: Some(false),
            submissions: Some(Vec::new()),
        });
        let mut submissions = inner.submissions.unwrap_or_default();
        if only_accepted {
            submissions.retain(CachedSubmission::is_accepted);
        }
        Ok((submissions, inner.has_next.unwrap_or(false)))
    }

    pub async fn problem(&self, slug: &str) -> Result<Problem> {
        const QUERY: &str = r#"
            query ($titleSlug: String!) {
                question(titleSlug: $titleSlug) {
                    questionFrontendId
                    title
                    titleSlug
                    isPaidOnly
                    difficulty
                    content
                    note
                    topicTags {
                        name
                    }
                }
            }
        "#;

        let payload: QuestionPayload = self
            .graphql(QUERY, json!({ "titleSlug": slug }))
            .await?;

        payload
            .question
            .ok_or_else(|| anyhow!("Problem '{slug}' not found"))
    }

    pub async fn submission(&self, id: u64) -> Result<SubmissionDetail> {
        const QUERY: &str = r#"
            query ($submissionId: Int!) {
                submissionDetails(submissionId: $submissionId) {
                    runtime
                    runtimePercentile
                    memory
                    memoryPercentile
                    code
                }
            }
        "#;

        let payload: SubmissionDetailsPayload = self
            .graphql(QUERY, json!({ "submissionId": id }))
            .await?;

        payload
            .submission_details
            .ok_or_else(|| anyhow!("Submission details for ID {id} not found"))
    }
}

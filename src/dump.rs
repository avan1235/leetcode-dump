use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use chrono::{TimeZone, Utc};
use chrono_tz::Tz;
use indexmap::IndexMap;
use indicatif::{ProgressBar, ProgressStyle};
use minijinja::context;
use regex::Regex;
use serde::Deserialize;

use crate::client::{CachedSubmission, LeetCodeClient, Whoami};
use crate::constants::LEETCODE_SLUG_BASE;
use crate::html::html_to_markdown;
use crate::utils::{
    encode_uri, lang_to_comment, lang_to_ext, readable_memory, render_template, retry,
    sanitize_dir_component,
};

pub const DEFAULT_INDEX_TEMPLATE: &str = include_str!("../template/index.md");

#[derive(Debug, Clone)]
pub struct DumpOptions {
    pub session: String,
    pub output: PathBuf,
    pub clean: bool,
    pub limit: String,
    pub timezone: String,
    pub pure: bool,
    pub retry: usize,
    pub verbose: bool,
    pub template_path: Option<PathBuf>,
    pub base_url: Option<String>,
}

impl Default for DumpOptions {
    fn default() -> Self {
        Self {
            session: String::new(),
            output: PathBuf::from("leetcode"),
            clean: false,
            limit: "20/10".to_string(),
            timezone: "Asia/Taipei".to_string(),
            pure: false,
            retry: 3,
            verbose: true,
            template_path: None,
            base_url: None,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct DumpConfig {
    #[serde(default)]
    skip: Vec<u64>,
}

type TocRow = (String, String, String, Vec<String>);
type BestsMap = IndexMap<String, IndexMap<String, CachedSubmission>>;

pub async fn dump(opts: DumpOptions) -> Result<()> {
    let tz: Tz = opts
        .timezone
        .parse()
        .unwrap_or(chrono_tz::Asia::Taipei);

    let dir = resolve_path(&opts.output)?;

    if dir.exists() && opts.clean {
        fs::remove_dir_all(&dir)
            .with_context(|| format!("Failed to clean output directory {}", dir.display()))?;
    }
    if !dir.exists() {
        fs::create_dir_all(&dir)
            .with_context(|| format!("Failed to create output directory {}", dir.display()))?;
    }

    let template = match &opts.template_path {
        Some(tpl_path) => {
            if !tpl_path.exists() {
                bail!("Template file not found: {}", tpl_path.display());
            }
            fs::read_to_string(tpl_path)
                .with_context(|| format!("Failed to read template {}", tpl_path.display()))?
        }
        None => DEFAULT_INDEX_TEMPLATE.to_string(),
    };

    let cache_path = dir.join(".cache.json");
    let mut cache: Vec<CachedSubmission> = if cache_path.exists() {
        serde_json::from_str(
            &fs::read_to_string(&cache_path)
                .with_context(|| format!("Failed to read {}", cache_path.display()))?,
        )
        .with_context(|| format!("Invalid JSON in {}", cache_path.display()))?
    } else {
        Vec::new()
    };
    cache.sort_by_key(|a| std::cmp::Reverse(a.id));
    for item in &mut cache {
        item.cached = true;
    }

    let config_path = dir.join(".config.json");
    let config: DumpConfig = if config_path.exists() {
        serde_json::from_str(
            &fs::read_to_string(&config_path)
                .with_context(|| format!("Failed to read {}", config_path.display()))?,
        )
        .with_context(|| format!("Invalid JSON in {}", config_path.display()))?
    } else {
        DumpConfig::default()
    };

    let spinner = if opts.verbose {
        let pb = ProgressBar::new_spinner();
        pb.set_style(
            ProgressStyle::with_template("{spinner:.cyan} {msg}")
                .expect("valid indicatif spinner template"),
        );
        pb.enable_steady_tick(Duration::from_millis(80));
        pb.set_message("Scanning...");
        Some(pb)
    } else {
        None
    };

    let leetcode = LeetCodeClient::init(
        &opts.session,
        &opts.limit,
        opts.base_url.as_deref(),
    )
    .await?;

    let user = leetcode.whoami().await?;
    if !user.is_signed_in {
        if let Some(pb) = &spinner {
            pb.finish_with_message(format!(
                "✖ {}",
                console::style("No user found! Is your session expired?").red()
            ));
        }
        bail!("No user found! Is your session expired?");
    }

    if !cache.is_empty() {
        if let Some(pb) = &spinner {
            pb.println(format!(
                "ℹ Cache Found. Skip scanning submissions before ID {}",
                cache[0].id
            ));
        }
    }
    if !config.skip.is_empty() {
        if let Some(pb) = &spinner {
            pb.println(format!(
                "ℹ Config Found. Will skip {} submissions",
                config.skip.len()
            ));
        }
    }

    let bests = get_bests(
        &leetcode,
        spinner.as_ref(),
        opts.retry,
        &cache,
        &config.skip,
    )
    .await?;

    if let Some(pb) = &spinner {
        pb.println(format!("✔ Scan Done. ({} Accepted Problems)", bests.len()));
    }

    let mut table: Vec<TocRow> = Vec::new();
    let mut persisted_submissions: Vec<CachedSubmission> = Vec::new();
    let total = bests.len();

    for (idx, (slug, submissions)) in bests.into_iter().enumerate() {
        if let Some(pb) = &spinner {
            pb.set_message(format!("Dumping Submissions... ({}/{total})", idx + 1));
        }

        let problem = retry(
            || leetcode.problem(&slug),
            opts.retry,
            Duration::from_secs(5),
        )
        .await?;

        if !user.is_premium() && problem.is_paid_only {
            let msg = format!("Skipping {} because is premium only", problem.title);
            if let Some(pb) = &spinner {
                pb.println(msg);
            } else {
                println!("{msg}");
            }
            continue;
        }

        let lang_list: Vec<&str> = submissions.keys().map(String::as_str).collect();
        if let Some(pb) = &spinner {
            pb.set_message(format!(
                "Dumping Submissions... ({}/{total}) {}. {} [{}]",
                idx + 1,
                problem.question_frontend_id,
                problem.title,
                lang_list.join(", ")
            ));
        }

        let folder_name = sanitize_dir_component(&format!(
            "{}. {}",
            problem.question_frontend_id, problem.title
        ));
        let folder = dir.join(&folder_name);
        if !folder.exists() {
            fs::create_dir_all(&folder)
                .with_context(|| format!("Failed to create {}", folder.display()))?;
        }

        let tags_str = problem
            .topic_tags
            .iter()
            .map(|t| format!("`{}`", t.name))
            .collect::<Vec<_>>()
            .join(", ");

        let problem_markdown = format!(
            "# {}. {}\n\nTags: {}\n\n{}",
            problem.question_frontend_id,
            problem.title,
            tags_str,
            html_to_markdown(problem.content.as_deref().unwrap_or(""))
        );
        fs::write(folder.join("README.md"), problem_markdown)
            .with_context(|| format!("Failed to write {}/README.md", folder.display()))?;

        fs::write(
            folder.join("NOTE.md"),
            problem.note.as_deref().unwrap_or(""),
        )
        .with_context(|| format!("Failed to write {}/NOTE.md", folder.display()))?;

        let mut solution_links: Vec<String> = Vec::new();

        for (lang, meta) in submissions {
            let ext = lang_to_ext(&lang);
            let filename = format!("{slug}{ext}");
            let file_path = folder.join(&filename);

            if !meta.cached || !file_path.exists() {
                let sub_id = meta.id;
                let detail = retry(
                    || leetcode.submission(sub_id),
                    opts.retry,
                    Duration::from_secs(5),
                )
                .await?;

                let date_str = Utc
                    .timestamp_opt(meta.timestamp as i64, 0)
                    .single()
                    .unwrap_or_else(Utc::now)
                    .with_timezone(&tz)
                    .format("%-m/%-d/%Y")
                    .to_string();

                let comment = lang_to_comment(&lang);
                let info = format!(
                    "{comment} {id}. {title} ({date})\n{comment} Runtime: {runtime} ms ({runtime_pct:.2}%) Memory: {mem} ({mem_pct:.2}%) \n\n",
                    comment = comment,
                    id = problem.question_frontend_id,
                    title = problem.title,
                    date = date_str,
                    runtime = detail.runtime,
                    runtime_pct = detail.runtime_percentile,
                    mem = readable_memory(detail.memory as f64),
                    mem_pct = detail.memory_percentile,
                );

                let content = if opts.pure {
                    detail.code
                } else {
                    format!("{info}{}", detail.code)
                };
                fs::write(&file_path, content)
                    .with_context(|| format!("Failed to write {}", file_path.display()))?;
            }

            let rel_url = encode_uri(&format!("./{folder_name}/{filename}"));
            solution_links.push(format!("[{lang}]({rel_url})"));
            persisted_submissions.push(meta);
        }

        solution_links.sort();

        let title_col = format!(
            "[{}. {}](./{}) [🔗]({}{}/)",
            problem.question_frontend_id,
            problem.title,
            encode_uri(&folder_name),
            LEETCODE_SLUG_BASE,
            slug
        );
        table.push((title_col, problem.difficulty, tags_str, solution_links));

        if let Some(pb) = &spinner {
            pb.println(format!(
                "✔ Dumped {}. {}",
                problem.question_frontend_id, problem.title
            ));
        }
    }

    if let Some(pb) = &spinner {
        pb.finish_with_message("✔ All Submissions Dumped.");
    }

    let toc = create_toc(table, &user, &template, tz)?;
    fs::write(dir.join("README.md"), toc)
        .with_context(|| format!("Failed to write {}/README.md", dir.display()))?;

    persisted_submissions.sort_by_key(|a| std::cmp::Reverse(a.id));
    write_json_atomic(&cache_path, &persisted_submissions)?;

    Ok(())
}

fn create_toc(
    mut table: Vec<TocRow>,
    user: &Whoami,
    template: &str,
    tz: Tz,
) -> Result<String> {
    let card = format!(
        "[![LeetCode Stats Card](https://leetcard.jacoblin.cool/{u})](https://leetcode.com/{u}/)",
        u = user.username
    );
    let num_re = Regex::new(r"(\d+)\.").expect("valid regex");

    table.sort_by(|a, b| {
        let a_id = num_re
            .captures(&a.0)
            .and_then(|c| c[1].parse::<i64>().ok())
            .unwrap_or(0);
        let b_id = num_re
            .captures(&b.0)
            .and_then(|c| c[1].parse::<i64>().ok())
            .unwrap_or(0);
        a_id.cmp(&b_id).then_with(|| a.0.cmp(&b.0))
    });

    let table_str = table
        .into_iter()
        .map(|(title, difficulty, tags, solutions)| {
            format!(
                "| {title} | {difficulty} | {tags} | {} |",
                solutions.join(" \\| ")
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let last_update = Utc::now()
        .with_timezone(&tz)
        .format("%-m/%-d/%Y, %-I:%M:%S %p")
        .to_string();

    render_template(
        template,
        context! {
            card => card,
            username => user.username,
            table => table_str,
            last_update => last_update,
        },
    )
}

async fn get_bests(
    leetcode: &LeetCodeClient,
    spinner: Option<&ProgressBar>,
    max_retry: usize,
    cache: &[CachedSubmission],
    skip: &[u64],
) -> Result<BestsMap> {
    let mut bests: BestsMap = IndexMap::new();
    let mut seen: HashSet<u64> = HashSet::new();
    let skips: HashSet<u64> = skip.iter().copied().collect();

    for submission in cache {
        let lang_map = bests
            .entry(submission.title_slug.clone())
            .or_default();
        if !skips.contains(&submission.id) {
            lang_map.insert(submission.lang.clone(), submission.clone());
            seen.insert(submission.id);
        }
    }

    let prev_last = cache.first().map(|s| s.id).unwrap_or(0);
    let mut has_more_data = true;
    let mut offset = 0usize;

    while has_more_data {
        let current_offset = offset;
        let (submissions, current_has_more) = retry(
            || leetcode.submissions(20, current_offset, false),
            max_retry,
            Duration::from_secs(5),
        )
        .await?;
        offset += 20;
        has_more_data = current_has_more;

        for submission in &submissions {
            if submission.is_accepted()
                && !seen.contains(&submission.id)
                && !skips.contains(&submission.id)
                && submission.id > prev_last
            {
                seen.insert(submission.id);
                let best = bests
                    .entry(submission.title_slug.clone())
                    .or_default();

                let should_replace = match best.get(&submission.lang) {
                    None => true,
                    Some(prev) => {
                        submission.runtime < prev.runtime
                            || (submission.runtime == prev.runtime
                                && submission.timestamp > prev.timestamp)
                    }
                };

                if should_replace {
                    best.insert(submission.lang.clone(), submission.clone());
                }
            }
        }

        if let Some(pb) = spinner {
            pb.set_message(format!("Scanning... {} submissions fetched", seen.len()));
        }

        let reached_cached_floor = submissions
            .last()
            .map(|last| last.id <= prev_last)
            .unwrap_or(true);
        if submissions.len() < 20 || reached_cached_floor {
            break;
        }
    }

    Ok(bests)
}

fn write_json_atomic<T: serde::Serialize>(dest: &Path, value: &T) -> Result<()> {
    let parent = dest
        .parent()
        .ok_or_else(|| anyhow!("Destination path has no parent directory"))?;
    let json = serde_json::to_string(value).context("Failed to serialize cache JSON")?;
    let tmp_path = parent.join(".cache.json.tmp");
    fs::write(&tmp_path, json)
        .with_context(|| format!("Failed to write {}", tmp_path.display()))?;
    fs::rename(&tmp_path, dest)
        .with_context(|| format!("Failed to commit {}", dest.display()))?;
    Ok(())
}

fn resolve_path(p: &Path) -> Result<PathBuf> {
    if p.is_absolute() {
        Ok(p.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(p))
    }
}

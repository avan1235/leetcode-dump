use std::collections::BTreeMap;
use std::fmt::Display;
use std::future::Future;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use console::style;
use minijinja::{AutoEscape, Environment, Value};
use regex::Regex;

use crate::constants::LANGS;

#[derive(Debug, Clone)]
pub struct PackageMeta {
    pub name: &'static str,
    pub version: &'static str,
    pub description: &'static str,
}

pub fn get_package_meta() -> PackageMeta {
    PackageMeta {
        name: env!("CARGO_PKG_NAME"),
        version: env!("CARGO_PKG_VERSION"),
        description: env!("CARGO_PKG_DESCRIPTION"),
    }
}

pub fn readable_memory(mut mem: f64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut unit = 0usize;
    while mem > 1e3 && unit + 1 < UNITS.len() {
        mem /= 1e3;
        unit += 1;
    }
    format!("{mem:.2} {}", UNITS[unit])
}

pub async fn sleep(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

pub async fn retry<T, E, F, Fut>(
    mut func: F,
    max_retry: usize,
    cooldown: Duration,
) -> std::result::Result<T, E>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = std::result::Result<T, E>>,
    E: Display,
{
    let attempts = max_retry.max(1);
    let mut last_error: Option<E> = None;
    for attempt in 0..attempts {
        match func().await {
            Ok(value) => return Ok(value),
            Err(err) => {
                eprintln!("{}", style(&err).red().bright());
                last_error = Some(err);
                if attempt + 1 < attempts {
                    tokio::time::sleep(cooldown).await;
                }
            }
        }
    }
    Err(last_error.expect("at least one retry attempt runs"))
}

pub async fn cooldown<T, F, Fut>(func: F, cd_ms: u64) -> T
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = T>,
{
    let start = Instant::now();
    let result = func().await;
    let target = Duration::from_millis(cd_ms);
    let elapsed = start.elapsed();
    if elapsed < target {
        tokio::time::sleep(target - elapsed).await;
    }
    result
}

pub fn sort_object<T>(map: impl IntoIterator<Item = (String, T)>) -> BTreeMap<String, T> {
    map.into_iter().collect()
}

pub fn lang_to_ext(lang: &str) -> String {
    let lower = lang.to_ascii_lowercase();
    LANGS
        .iter()
        .find(|spec| spec.slug == lower)
        .map(|spec| spec.ext.to_string())
        .unwrap_or_else(|| format!(".{lower}"))
}

pub fn lang_to_comment(lang: &str) -> &'static str {
    let lower = lang.to_ascii_lowercase();
    LANGS
        .iter()
        .find(|spec| spec.slug == lower)
        .map(|spec| spec.comment)
        .unwrap_or("//")
}

pub fn ext_to_lang(ext: &str) -> String {
    let normalized = if ext.starts_with('.') {
        ext.to_ascii_lowercase()
    } else {
        format!(".{}", ext.to_ascii_lowercase())
    };
    for spec in LANGS {
        if spec.ext == normalized {
            return spec.slug.to_string();
        }
    }
    normalized.trim_start_matches('.').to_string()
}

/// Percent-encodes a URI preserving ECMAScript `encodeURI` unescaped characters.
pub fn encode_uri(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &byte in input.as_bytes() {
        let keep = byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b';' | b','
                    | b'/'
                    | b'?'
                    | b':'
                    | b'@'
                    | b'&'
                    | b'='
                    | b'+'
                    | b'$'
                    | b'-'
                    | b'_'
                    | b'.'
                    | b'!'
                    | b'~'
                    | b'*'
                    | b'\''
                    | b'('
                    | b')'
                    | b'#'
            );
        if keep {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub fn sanitize_dir_component(name: &str) -> String {
    name.chars()
        .map(|ch| {
            let invalid_win =
                cfg!(windows) && matches!(ch, '<' | '>' | ':' | '"' | '\\' | '|' | '?' | '*');
            if ch == '/' || ch == '\0' || invalid_win {
                '_'
            } else {
                ch
            }
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct Logger {
    pub name: String,
    pub verbose: u8,
}

impl Logger {
    pub fn new(name: &str, verbose: u8) -> Self {
        let logger = Self {
            name: name.to_string(),
            verbose,
        };
        if verbose > 0 {
            logger.log(&format!("Verbose Level: {verbose}"));
        }
        logger
    }

    pub fn log(&self, message: &str) {
        if self.verbose >= 3 {
            println!("{} {message}", style(format!("[{}]", self.name)).dim());
        }
    }

    pub fn warn(&self, message: &str) {
        if self.verbose >= 2 {
            eprintln!(
                "{} {message}",
                style(format!("[{}]", self.name)).yellow().bright()
            );
        }
    }

    pub fn error(&self, message: &str) {
        if self.verbose >= 1 {
            eprintln!(
                "{} {message}",
                style(format!("[{}]", self.name)).red().bright()
            );
        }
    }
}

/// Renders a MiniJinja template while transparently supporting legacy JS `${...}` templates.
pub fn render_template(template: &str, ctx: Value) -> Result<String> {
    let normalized = normalize_legacy_js_template(template);
    let mut env = Environment::new();
    env.set_auto_escape_callback(|_| AutoEscape::None);
    env.add_template("template.md", &normalized)
        .context("Failed to compile Markdown template")?;
    let tmpl = env
        .get_template("template.md")
        .context("Template missing after registration")?;
    tmpl.render(ctx)
        .context("Failed to render Markdown template")
}

fn normalize_legacy_js_template(tpl: &str) -> String {
    if !tpl.contains("${") || tpl.contains("{{") {
        return tpl.to_string();
    }

    let mut out = tpl
        .replace(
            r#"${username ? username + "'s" : "LeetCode" }"#,
            "{% if username %}{{ username }}'s{% else %}LeetCode{% endif %}",
        )
        .replace(
            r#"${username ? username + "'s" : "LeetCode"}"#,
            "{% if username %}{{ username }}'s{% else %}LeetCode{% endif %}",
        )
        .replace("${new Date().toLocaleString()}", "{{ last_update }}")
        .replace(
            r###"${ problem ? "## Problem\n\n" + problem : "" }"###,
            "{% if problem %}## Problem\n\n{{ problem }}{% endif %}",
        )
        .replace(
            r###"${ note ? "## Solution\n\n" + note : "" }"###,
            "{% if note %}## Solution\n\n{{ note }}{% endif %}",
        );

    let code_block_re = Regex::new(r"(?s)\$\{\s*code\s*\?.*?\}").expect("valid regex");
    out = code_block_re
        .replace_all(
            &out,
            "{% if code %}## Code\n\n{% for item in code %}### {{ item.type | upper }}\n\n```{{ item.type }}\n{{ item.solution }}\n```{% if not loop.last %}\n\n{% endif %}{% endfor %}{% endif %}",
        )
        .into_owned();

    let simple_var_re =
        Regex::new(r"\$\{\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\}").expect("valid var regex");
    simple_var_re.replace_all(&out, "{{ $1 }}").into_owned()
}

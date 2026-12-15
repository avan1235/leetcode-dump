use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};
use pulldown_cmark::{html, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use shiki::{Highlighter, HtmlOptions, LanguageBundle};

use crate::transform::transform;
use crate::utils::Logger;

static SYNTAX_LANGUAGES: LanguageBundle = shiki_langs::languages![
    c,
    cpp,
    csharp,
    dart,
    elixir,
    erlang,
    go,
    java,
    javascript,
    kotlin,
    php,
    python,
    racket,
    ruby,
    rust,
    scala,
    shellscript,
    sql,
    swift,
    typescript
];

#[derive(Debug, Clone, Deserialize)]
struct SiteConfigOverrides {
    title: Option<String>,
    base: Option<String>,
    description: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct SearchEntry {
    title: String,
    path: String,
    excerpt: String,
}

pub fn build(
    source: &Path,
    output: &Path,
    template_path: Option<&Path>,
    config_path: Option<&Path>,
    verbose: bool,
) -> Result<()> {
    let logger = Logger::new("Build", if verbose { 3 } else { 0 });
    let source = resolve_path(source)?;
    let output = resolve_path(output)?;
    logger.log(&format!("Building site to {}", output.display()));

    if !source.exists() {
        bail!("{} does not exist", source.display());
    }

    let workspace = tempfile::Builder::new()
        .prefix("site-tmp-")
        .tempdir()
        .context("Failed to create temporary build workspace")?;
    let transformed_source = workspace.path().join("source");

    transform(&source, &transformed_source, template_path, verbose)?;
    logger.log("Solutions Transformed");

    if output.exists() {
        fs::remove_dir_all(&output)
            .with_context(|| format!("Failed to clean existing output {}", output.display()))?;
    }

    let (owner, repo) = github_repo();
    let cname = std::env::var("CNAME").ok().filter(|s| !s.trim().is_empty());

    let default_title = match owner {
        Some(ref o) if !o.is_empty() => format!("{o}'s Solutions"),
        _ => "LeetCode Solutions".to_string(),
    };
    let default_base = match (&repo, &cname) {
        (Some(r), None) if !r.is_empty() => format!("/{}/", r.trim_matches('/')),
        _ => "/".to_string(),
    };

    let raw_config = safe_parse_json(config_path);
    let overrides: Option<SiteConfigOverrides> = raw_config
        .as_ref()
        .and_then(|v| serde_json::from_value(v.clone()).ok());

    let title = overrides
        .as_ref()
        .and_then(|o| o.title.clone())
        .unwrap_or(default_title);
    let mut base = overrides
        .as_ref()
        .and_then(|o| o.base.clone())
        .unwrap_or(default_base);
    if !base.starts_with('/') {
        base.insert(0, '/');
    }
    if !base.ends_with('/') {
        base.push('/');
    }
    let description = overrides
        .as_ref()
        .and_then(|o| o.description.clone())
        .unwrap_or_else(|| "Accepted LeetCode solutions archive".to_string());

    let dest_temp = workspace.path().join("site-dest-temp");
    if std::env::var("LEETCODE_DUMP_BUILDER")
        .map(|v| v.eq_ignore_ascii_case("vuepress"))
        .unwrap_or(false)
    {
        build_with_vuepress(workspace.path(), &dest_temp, &title, &base, raw_config)?;
    } else {
        build_native_static_site(&transformed_source, &dest_temp, &title, &description, &base)?;
    }

    move_dir_cross_fs(&dest_temp, &output)?;
    logger.log("Build Complete");

    if let Some(domain) = cname {
        fs::write(output.join("CNAME"), &domain)
            .with_context(|| format!("Failed to write {}/CNAME", output.display()))?;
        logger.log(&format!("CNAME file created ({domain})"));
    }

    Ok(())
}

fn build_with_vuepress(
    workspace: &Path,
    dest_temp: &Path,
    title: &str,
    base: &str,
    extra_config: Option<Value>,
) -> Result<()> {
    let vuepress_dir = workspace.join("source").join(".vuepress");
    fs::create_dir_all(&vuepress_dir)?;

    let mut cfg = json!({
        "title": title,
        "base": base,
    });
    if let (Value::Object(dst), Some(Value::Object(src))) = (&mut cfg, extra_config) {
        for (k, v) in src {
            dst.insert(k, v);
        }
    }

    fs::write(
        vuepress_dir.join("config.js"),
        format!("export default {};\n", serde_json::to_string_pretty(&cfg)?),
    )?;

    let dest_name = dest_temp
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("site-dest-temp");

    let status = Command::new("npx")
        .args(["vuepress", "build", "source", "--dest", dest_name])
        .current_dir(workspace)
        .status()
        .context("Failed to execute `npx vuepress build`")?;

    if !status.success() {
        bail!("`npx vuepress build` exited with status {status}");
    }
    Ok(())
}

fn build_native_static_site(
    transformed_source: &Path,
    dest: &Path,
    site_title: &str,
    site_description: &str,
    base: &str,
) -> Result<()> {
    fs::create_dir_all(dest.join("assets"))?;
    fs::write(dest.join("assets").join("style.css"), SITE_CSS)?;
    fs::write(dest.join("assets").join("app.js"), SITE_JS)?;
    let mut highlighter = Highlighter::builder()
        .bundle(&SYNTAX_LANGUAGES)
        .theme(&shiki_themes::GITHUB_LIGHT)
        .build()
        .context("Failed to initialize syntax highlighter")?;

    let mut slugs: Vec<String> = fs::read_dir(transformed_source)?
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_type().map(|t| t.is_dir()).unwrap_or(false)
                && !e.file_name().to_string_lossy().starts_with('.')
        })
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    slugs.sort_by(|a, b| {
        parse_leading_int(a)
            .cmp(&parse_leading_int(b))
            .then_with(|| a.cmp(b))
    });

    let mut nav_items: Vec<(String, String)> = Vec::with_capacity(slugs.len());
    let mut page_sources: Vec<(String, String, String)> = Vec::with_capacity(slugs.len());

    for slug in slugs {
        let md_raw = fs::read_to_string(transformed_source.join(&slug).join("index.md"))?;
        let (front_title, body_md) = strip_frontmatter(&md_raw);
        let page_title = front_title.unwrap_or_else(|| slug.clone());
        nav_items.push((slug.clone(), page_title.clone()));
        page_sources.push((slug, page_title, body_md));
    }

    let mut search_entries: Vec<SearchEntry> = Vec::with_capacity(page_sources.len() + 1);

    let root_md = fs::read_to_string(transformed_source.join("README.md"))?;
    let (_, root_body_md) = strip_frontmatter(&root_md);
    let root_html_body = render_markdown_with_ids(&root_body_md, &mut highlighter)?;
    let root_doc = wrap_html_shell(
        site_title,
        site_title,
        site_description,
        base,
        "",
        &nav_items,
        &root_html_body,
    );
    fs::write(dest.join("index.html"), root_doc)?;
    search_entries.push(SearchEntry {
        title: site_title.to_string(),
        path: base.to_string(),
        excerpt: plain_excerpt(&root_body_md, 180),
    });

    for (slug, page_title, body_md) in page_sources {
        let page_dir = dest.join(&slug);
        fs::create_dir_all(&page_dir)?;
        let body_html = render_markdown_with_ids(&body_md, &mut highlighter)?;
        let full_title = format!("{page_title} | {site_title}");
        let html_doc = wrap_html_shell(
            &full_title,
            site_title,
            site_description,
            base,
            &slug,
            &nav_items,
            &body_html,
        );
        fs::write(page_dir.join("index.html"), html_doc)?;
        search_entries.push(SearchEntry {
            title: page_title,
            path: format!("{base}{slug}/"),
            excerpt: plain_excerpt(&body_md, 200),
        });
    }

    fs::write(
        dest.join("assets").join("search-index.json"),
        serde_json::to_string(&search_entries)?,
    )?;

    Ok(())
}

fn strip_frontmatter(md: &str) -> (Option<String>, String) {
    let normalized = md.trim_start_matches('\u{feff}');
    if let Some(rest) = normalized.strip_prefix("---\n") {
        if let Some(end_idx) = rest.find("\n---\n") {
            let fm = &rest[..end_idx];
            let body = &rest[end_idx + 5..];
            let mut title = None;
            for line in fm.lines() {
                if let Some(val) = line.strip_prefix("title:") {
                    title = Some(val.trim().trim_matches('"').trim_matches('\'').to_string());
                }
            }
            return (title, body.to_string());
        }
    }
    (None, md.to_string())
}

fn render_markdown_with_ids(md: &str, highlighter: &mut Highlighter) -> Result<String> {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);

    let parser = Parser::new_ext(md, opts);
    let mut events = Vec::new();
    let mut code_block: Option<(String, String)> = None;
    for event in parser {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(language))) => {
                code_block = Some((language.to_string(), String::new()));
            }
            Event::Start(Tag::CodeBlock(CodeBlockKind::Indented)) => {
                code_block = Some(("text".to_string(), String::new()));
            }
            Event::Text(text) if code_block.is_some() => {
                if let Some((_, code)) = &mut code_block {
                    code.push_str(&text);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((language, code)) = code_block.take() {
                    let language = syntax_language(&language);
                    let code = normalize_code_indentation(&code);
                    let mut html_options = HtmlOptions::default();
                    html_options
                        .code_classes
                        .push(format!("language-{language}"));
                    let highlighted = highlighter
                        .code_to_html_with_options(&code, language, &html_options)
                        .with_context(|| format!("Failed to highlight {language} code block"))?;
                    events.push(Event::Html(highlighted.into()));
                } else {
                    events.push(event);
                }
            }
            event => events.push(event),
        }
    }

    let mut html_out = String::new();
    html::push_html(&mut html_out, events.into_iter());

    let heading_re = Regex::new(r"<h([1-6])>(.*?)</h[1-6]>").expect("valid heading regex");
    let tag_strip_re = Regex::new(r"<[^>]+>").expect("valid tag strip regex");

    Ok(heading_re
        .replace_all(&html_out, |caps: &regex::Captures<'_>| {
            let level = &caps[1];
            let inner = &caps[2];
            let text_only = tag_strip_re.replace_all(inner, "");
            let anchor_id = slugify_anchor(&text_only);
            format!("<h{level} id=\"{anchor_id}\">{inner}</h{level}>")
        })
        .into_owned())
}

fn normalize_code_indentation(code: &str) -> String {
    code.split_inclusive('\n')
        .map(|line| {
            let content = line.strip_suffix('\n').unwrap_or(line);
            let indentation = content.bytes().take_while(|byte| *byte == b' ').count();
            let newline = if line.ends_with('\n') { "\n" } else { "" };
            format!(
                "{}{}{}{}",
                "  ".repeat(indentation / 4),
                " ".repeat(indentation % 4),
                &content[indentation..],
                newline
            )
        })
        .collect::<Vec<_>>()
        .concat()
}

fn syntax_language(language: &str) -> &'static str {
    match language
        .trim()
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "c" => "c",
        "cpp" | "c++" => "cpp",
        "cs" | "csharp" => "csharp",
        "dart" => "dart",
        "elixir" | "ex" => "elixir",
        "erlang" | "erl" => "erlang",
        "go" | "golang" => "go",
        "java" => "java",
        "javascript" | "js" => "javascript",
        "kotlin" | "kt" => "kotlin",
        "php" => "php",
        "py" | "py3" | "python" | "python3" | "pythondata" => "python",
        "racket" | "rkt" => "racket",
        "ruby" | "rb" => "ruby",
        "rust" | "rs" => "rust",
        "scala" => "scala",
        "bash" | "sh" | "shellscript" => "shellscript",
        "mysql" | "mssql" | "oraclesql" | "postgresql" | "sql" => "sql",
        "swift" => "swift",
        "ts" | "typescript" => "typescript",
        _ => "text",
    }
}

fn slugify_anchor(text: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in text.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if (ch.is_whitespace() || ch == '-' || ch == '_') && !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

fn plain_excerpt(md: &str, max_chars: usize) -> String {
    let collapsed = md
        .lines()
        .filter(|l| !l.trim_start().starts_with("```"))
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    collapsed.chars().take(max_chars).collect()
}

fn wrap_html_shell(
    page_title: &str,
    site_title: &str,
    site_description: &str,
    base: &str,
    active_slug: &str,
    nav_items: &[(String, String)],
    content_html: &str,
) -> String {
    let sidebar_links = nav_items
        .iter()
        .map(|(slug, label)| {
            let active_cls = if slug == active_slug {
                " class=\"active\""
            } else {
                ""
            };
            format!(
                "<li><a href=\"{base}{slug}/\"{active_cls}>{}</a></li>",
                escape_html(label)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <title>{page_title}</title>
  <meta name="description" content="{site_description}">
  <link rel="stylesheet" href="{base}assets/style.css">
</head>
<body data-base="{base}">
  <header class="navbar">
    <a class="brand" href="{base}">{site_title}</a>
    <div class="nav-actions">
      <input id="search-input" type="search" placeholder="Search problems..." autocomplete="off">
      <div id="search-results" class="search-results" hidden></div>
    </div>
  </header>
  <div class="layout">
    <aside class="sidebar">
      <ul>
        {sidebar_links}
      </ul>
    </aside>
    <main class="content">
      {content_html}
    </main>
  </div>
  <script src="{base}assets/app.js" defer></script>
</body>
</html>
"#,
        page_title = escape_html(page_title),
        site_title = escape_html(site_title),
        site_description = escape_html(site_description),
        base = escape_html(base),
        sidebar_links = sidebar_links,
        content_html = content_html,
    )
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn move_dir_cross_fs(src: &Path, dst: &Path) -> Result<()> {
    if fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    copy_dir_recursive(src, dst)?;
    fs::remove_dir_all(src)?;
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let target = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn safe_parse_json(path: Option<&Path>) -> Option<Value> {
    let p = path?;
    let content = fs::read_to_string(p).ok()?;
    serde_json::from_str(&content).ok()
}

fn github_repo() -> (Option<String>, Option<String>) {
    let Ok(val) = std::env::var("GITHUB_REPOSITORY") else {
        return (None, None);
    };
    let mut parts = val.split('/');
    let owner = parts.next().filter(|s| !s.is_empty()).map(str::to_string);
    let repo = parts.next().filter(|s| !s.is_empty()).map(str::to_string);
    (owner, repo)
}

fn parse_leading_int(s: &str) -> i64 {
    let digits: String = s
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse::<i64>().unwrap_or(i64::MAX)
}

fn resolve_path(p: &Path) -> Result<PathBuf> {
    if p.is_absolute() {
        Ok(p.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(p))
    }
}

const SITE_CSS: &str = r#":root {
  --bg: #ffffff;
  --fg: #1f2937;
  --muted: #6b7280;
  --border: #e5e7eb;
  --accent: #3eaf7c;
  --code-bg: #1e293b;
  --code-fg: #f8fafc;
}
@media (prefers-color-scheme: dark) {
  :root {
    --bg: #0f172a;
    --fg: #e2e8f0;
    --muted: #94a3b8;
    --border: #1e293b;
    --accent: #4ade80;
    --code-bg: #020617;
    --code-fg: #f1f5f9;
  }
}
* { box-sizing: border-box; }
body {
  margin: 0;
  font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
  background: var(--bg);
  color: var(--fg);
  line-height: 1.65;
}
a { color: var(--accent); text-decoration: none; }
a:hover { text-decoration: underline; }
.navbar {
  position: sticky;
  top: 0;
  z-index: 10;
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 0.75rem 1.5rem;
  background: var(--bg);
  border-bottom: 1px solid var(--border);
}
.brand { font-weight: 700; font-size: 1.15rem; color: var(--fg); }
.nav-actions { position: relative; width: 260px; }
#search-input {
  width: 100%;
  padding: 0.4rem 0.75rem;
  border: 1px solid var(--border);
  border-radius: 9999px;
  background: var(--bg);
  color: var(--fg);
}
.search-results {
  position: absolute;
  right: 0;
  top: 2.4rem;
  width: 340px;
  max-height: 380px;
  overflow-y: auto;
  background: var(--bg);
  border: 1px solid var(--border);
  border-radius: 0.5rem;
  box-shadow: 0 10px 25px rgba(0, 0, 0, 0.15);
}
.search-results a {
  display: block;
  padding: 0.6rem 0.85rem;
  border-bottom: 1px solid var(--border);
}
.layout { display: flex; min-height: calc(100vh - 56px); }
.sidebar {
  width: 270px;
  flex-shrink: 0;
  border-right: 1px solid var(--border);
  padding: 1rem;
  overflow-y: auto;
}
.sidebar ul { list-style: none; padding: 0; margin: 0; }
.sidebar li { margin-bottom: 0.35rem; font-size: 0.92rem; }
.sidebar a.active { font-weight: 700; }
.content { flex: 1; max-width: 920px; padding: 2rem 2.5rem; overflow-x: auto; }
@media (max-width: 820px) {
  .sidebar { display: none; }
  .content { padding: 1.25rem; }
}
pre {
  background: var(--code-bg);
  color: var(--code-fg);
  padding: 1rem 1.25rem;
  border-radius: 0.5rem;
  overflow-x: auto;
}
code {
  font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
  font-size: 0.9em;
}
:not(pre) > code {
  padding: 0.15rem 0.35rem;
  border-radius: 0.25rem;
  border: 1px solid var(--border);
}
table { width: 100%; border-collapse: collapse; margin: 1.25rem 0; }
th, td { border: 1px solid var(--border); padding: 0.55rem 0.75rem; text-align: left; }
img { max-width: 100%; }
"#;

const SITE_JS: &str = r#"(() => {
  const input = document.getElementById("search-input");
  const box = document.getElementById("search-results");
  if (!input || !box) return;
  const base = document.body.dataset.base || "/";
  let index = null;

  async function ensureIndex() {
    if (index) return index;
    const res = await fetch(`${base}assets/search-index.json`);
    index = await res.json();
    return index;
  }

  input.addEventListener("input", async () => {
    const q = input.value.trim().toLowerCase();
    if (!q) {
      box.hidden = true;
      box.innerHTML = "";
      return;
    }
    const items = await ensureIndex();
    const matches = items
      .filter((it) => it.title.toLowerCase().includes(q) || it.excerpt.toLowerCase().includes(q))
      .slice(0, 12);
    if (matches.length === 0) {
      box.innerHTML = `<div style="padding:0.75rem;opacity:0.7">No matching problems</div>`;
    } else {
      box.innerHTML = matches
        .map((m) => `<a href="${m.path}"><strong>${m.title}</strong></a>`)
        .join("");
    }
    box.hidden = false;
  });

  document.addEventListener("click", (e) => {
    if (!box.contains(e.target) && e.target !== input) box.hidden = true;
  });
})();
"#;

#[cfg(test)]
mod tests {
    use super::{normalize_code_indentation, syntax_language};

    #[test]
    fn converts_four_space_indentation_to_two_spaces() {
        assert_eq!(
            normalize_code_indentation("fn main() {\n    if true {\n        run();\n    }\n}\n"),
            "fn main() {\n  if true {\n    run();\n  }\n}\n"
        );
    }

    #[test]
    fn maps_leetcode_extensions_and_falls_back_to_plain_text() {
        assert_eq!(syntax_language("rs"), "rust");
        assert_eq!(syntax_language("py3"), "python");
        assert_eq!(syntax_language("mysql"), "sql");
        assert_eq!(syntax_language("cangjie"), "text");
        assert_eq!(syntax_language("unknown"), "text");
    }
}
